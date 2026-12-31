//! Finding words in a PDF, page by page: the pages near the reader come first,
//! and each place is given as soon as it is found.

use super::{Area, Pdf, Text};
use crate::epub::folded;
use iced::futures::Stream;
use iced::futures::channel::mpsc;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Nobody goes through more places than these.
pub const MOST_FOUND: usize = 2_000;
/// The words of the pages are kept for the next letter typed, up to this.
const KEPT: usize = 64 << 20;
/// How often what was found is told.
const TOLD: Duration = Duration::from_millis(60);

/// A place with the words: one part for each line they are on.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub page: usize,
    pub areas: Vec<Area>,
}

/// What was found since the last time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Search {
    pub found: Vec<Found>,
    /// How many pages of these have no words: they are pictures.
    pub without_words: usize,
    pub is_over: bool,
}

/// The words of an open file.
#[derive(Debug)]
pub struct Words {
    pdf: Pdf,
    kept: Mutex<Kept>,
}

#[derive(Debug, Default)]
struct Kept {
    pages: HashMap<usize, Arc<Text>>,
    bytes: usize,
}

impl Words {
    pub fn new(pdf: Pdf) -> Self {
        Self {
            pdf,
            kept: Mutex::default(),
        }
    }

    fn of(&self, page: usize) -> Arc<Text> {
        let kept = || self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(text) = kept().pages.get(&page) {
            return text.clone();
        }
        if self.pdf.is_fragile() {
            return Arc::default();
        }
        let text = self.pdf.words(page).unwrap_or_else(|error| {
            tracing::info!("the words of page {} are not read: {error:?}", page + 1);
            Text::default()
        });
        let text = Arc::new(text);
        let mut kept = kept();
        let bytes = text.text.len() + text.places.len() * 8;
        if kept.bytes + bytes <= KEPT {
            kept.bytes += bytes;
            kept.pages.insert(page, text.clone());
        }
        text
    }

    /// Searches from this page to the last one, then from the first. It ends when
    /// the stream is dropped.
    pub fn search(
        self: Arc<Self>,
        query: &str,
        first: usize,
    ) -> impl Stream<Item = Search> + use<> {
        let (sender, receiver) = mpsc::unbounded();
        let query = Query::new(query);
        thread::spawn(move || {
            let count = self.pdf.page_count();
            let mut left = MOST_FOUND;
            let mut told = Instant::now();
            let mut search = Search::default();
            for page in (first..count).chain(0..first.min(count)) {
                if sender.is_closed() {
                    return;
                }
                let text = self.of(page);
                let has_words = text
                    .text
                    .chars()
                    .any(|letter| !letter.is_whitespace() && letter != '\u{fffd}');
                search.without_words += usize::from(!has_words);
                let found = query.places_in(&text).into_iter().take(left);
                let before = search.found.len();
                search.found.extend(found.map(|letters| Found {
                    page,
                    areas: areas(&text, letters),
                }));
                left -= search.found.len() - before;
                if left == 0 {
                    break;
                }
                if told.elapsed() > TOLD {
                    told = Instant::now();
                    let _ = sender.unbounded_send(std::mem::take(&mut search));
                }
            }
            search.is_over = true;
            let _ = sender.unbounded_send(search);
        });
        receiver
    }
}

struct Query {
    words: String,
    /// A word cut at the end of a line is one word, unless its hyphen is typed.
    keeps_hyphens: bool,
}

impl Query {
    fn new(typed: &str) -> Self {
        let words: Vec<&str> = typed.split_whitespace().collect();
        let words = folded(&words.join(" ")).0;
        Self {
            keeps_hyphens: words.contains('-'),
            words,
        }
    }

    /// The letters that match, by their number in the page.
    fn places_in(&self, text: &Text) -> Vec<Range<usize>> {
        if self.words.is_empty() {
            return Vec::new();
        }
        let (joined, origins) = joined(&text.text, self.keeps_hyphens);
        let (folded, places) = folded(&joined);
        let found = folded.match_indices(&self.words);
        found
            .map(|(start, words)| {
                let end = start + words.len();
                let last = places[end - 1];
                origins[places[start]]..origins[last] + 1
            })
            .collect()
    }
}

/// The lines of a page as one, and the number of the letter that each byte comes
/// from.
fn joined(text: &str, keeps_hyphens: bool) -> (String, Vec<usize>) {
    let letters: Vec<char> = text.chars().collect();
    let mut joined = String::with_capacity(text.len());
    let mut origins = Vec::with_capacity(text.len() + 1);
    let mut number = 0;
    while let Some(&letter) = letters.get(number) {
        let is_hyphen = matches!(letter, '-' | '\u{ad}' | '\u{2010}');
        let goes_on = |next: &char| next.is_lowercase();
        let is_cut = is_hyphen
            && letters.get(number + 1) == Some(&'\n')
            && letters.get(number + 2).is_some_and(goes_on)
            && number > 0
            && letters[number - 1].is_alphabetic();
        let written = match letter {
            _ if is_cut && !keeps_hyphens => None,
            _ if is_hyphen => Some('-'),
            '\n' => Some(' '),
            letter => Some(letter),
        };
        if let Some(written) = written {
            joined.push(written);
            origins.resize(joined.len(), number);
        }
        number += if is_cut { 2 } else { 1 };
    }
    origins.push(letters.len());
    (joined, origins)
}

/// The parts of the page that these letters take, one for each line.
fn areas(text: &Text, letters: Range<usize>) -> Vec<Area> {
    let mut areas: Vec<Area> = Vec::new();
    let mut is_new = true;
    let places = text.text.chars().zip(&text.places);
    for (letter, place) in places.skip(letters.start).take(letters.len()) {
        if letter == '\n' {
            is_new = true;
            continue;
        }
        if *place == [0; 4] {
            continue;
        }
        let [left, top, right, bottom] = place.map(|side| f32::from(side) / 65_535.0);
        match areas.last_mut().filter(|_| !is_new) {
            Some(area) => {
                *area = [
                    area[0].min(left),
                    area[1].min(top),
                    area[2].max(right),
                    area[3].max(bottom),
                ];
            }
            None => areas.push([left, top, right, bottom]),
        }
        is_new = false;
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> Text {
        let place = |(number, letter): (usize, char)| {
            let left = number as u16 * 100;
            if letter.is_whitespace() {
                [0; 4]
            } else {
                [left, 10, left + 100, 30]
            }
        };
        Text {
            places: text.chars().enumerate().map(place).collect(),
            text: text.into(),
        }
    }

    fn found(text: &str, query: &str) -> Vec<String> {
        let page = page(text);
        let letters: Vec<char> = text.chars().collect();
        let places = Query::new(query).places_in(&page).into_iter();
        places
            .map(|range| letters[range].iter().collect())
            .collect()
    }

    #[test]
    fn words_are_found_over_the_ends_of_the_lines() {
        let text = "Le cha-\npitre premier\nest l’œuvre.\nDemi-\nheure ﬁne";
        assert_eq!(found(text, "chapitre"), ["cha-\npitre"]);
        assert_eq!(found(text, "PREMIER  est"), ["premier\nest"]);
        assert_eq!(found(text, "l'oeuvre"), ["l’œuvre"]);
        assert_eq!(found(text, "demi-heure"), ["Demi-\nheure"]);
        assert_eq!(found(text, "fine"), ["ﬁne"]);
        assert!(found(text, " ").is_empty() && found(text, "absent").is_empty());
        assert_eq!(found("a - b", "a - b"), ["a - b"]);
        assert!(found("", "a").is_empty());
    }

    #[test]
    fn each_line_has_its_own_part_of_the_page() {
        let text = page("ab cd\nef");
        let parts = areas(&text, 3..8);
        assert_eq!(parts.len(), 2);
        assert!((parts[0][0] * 65_535.0 - 300.0).abs() < 0.1);
        assert!((parts[0][2] * 65_535.0 - 500.0).abs() < 0.1);
        assert!((parts[1][0] * 65_535.0 - 600.0).abs() < 0.1);
        assert!(areas(&text, 2..3).is_empty());
    }
}
