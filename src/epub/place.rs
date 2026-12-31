//! A place in the text that is found again in another version of the book: with
//! its words, and not with a number of page that the size of the letters changes.

use super::{Block, Chapter, Kind, Novel, Spot};
use crate::reader::Position;
use std::ops::Range;

/// How many letters are kept with a place.
const AROUND: usize = 40;
/// Fewer than this say nothing: "Chapitre" is in every chapter.
const ENOUGH: usize = 12;
/// The most that is kept of a sentence.
const SENTENCE: usize = 280;

/// A chapter in one piece, with where each of its blocks starts.
struct Whole {
    text: String,
    starts: Vec<usize>,
}

impl Whole {
    fn of(chapter: &Chapter) -> Self {
        let mut whole = Self {
            text: String::new(),
            starts: Vec::with_capacity(chapter.blocks.len()),
        };
        for block in &chapter.blocks {
            whole.starts.push(whole.text.len());
            whole.text.push_str(&block.text);
            whole.text.push('\n');
        }
        whole
    }

    fn place(&self, block: usize, at: usize) -> usize {
        let start = self.starts.get(block).copied();
        start.map_or(self.text.len(), |start| (start + at).min(self.text.len()))
    }

    /// The block with this part of the text, and the place in it.
    fn block_at(&self, place: usize) -> (usize, usize) {
        let block = self.starts.partition_point(|start| *start <= place);
        let block = block.max(1) - 1;
        let start = self.starts.get(block).copied().unwrap_or(0);
        (block, place - start)
    }

    /// The place with these words that is the nearest to another one.
    fn nearest(&self, words: &str, to: usize) -> Option<usize> {
        let places = self.text.match_indices(words).map(|(place, _)| place);
        places.min_by_key(|place| place.abs_diff(to))
    }
}

impl Novel {
    /// The letters that follow a place, to find it again.
    pub fn around(&self, spot: Spot) -> String {
        let blocks = &self.chapters[spot.chapter].blocks;
        let mut around = String::new();
        let mut at = spot.at;
        for block in blocks.iter().skip(spot.block) {
            let left = AROUND - around.chars().count();
            let start = block.text.floor_char_boundary(at);
            around.extend(block.text[start..].chars().take(left));
            if around.chars().count() == AROUND {
                break;
            }
            around.push('\n');
            at = 0;
        }
        around
    }

    /// Where a saved place is now, with the letters that followed it: at the same
    /// place, or else the nearest one in the chapter with these letters, then in
    /// the book. When they are nowhere, the same share of the book. The second is
    /// whether they were found.
    pub fn find_around(&self, was: Position, around: &str, share: f64) -> (Spot, bool) {
        let known = self.chapters.get(was.page).map(Whole::of);
        let mut expected = 0;
        if let Some(whole) = &known {
            let spot = self.spot_at(was);
            expected = whole.place(spot.block, spot.at);
            if !around.is_empty() && whole.text[expected..].starts_with(around) {
                return (spot, true);
            }
        }

        // The other edition can have a word corrected among these.
        let letters: Vec<char> = around.chars().collect();
        let half = letters.len() / 2;
        let parts = [(0, letters.len()), (0, half), (half, letters.len())];
        for (from, to) in parts {
            let part: String = letters[from..to].iter().collect();
            if part.trim().chars().count() < ENOUGH {
                continue;
            }
            let before: usize = letters[..from].iter().map(|letter| letter.len_utf8()).sum();
            let found = |whole: &Whole, chapter: usize, to: usize| {
                let place = whole.nearest(&part, to)?;
                // Back to the start of the letters, when they are as many as before.
                let place = whole.text.floor_char_boundary(place.saturating_sub(before));
                let (block, at) = whole.block_at(place);
                Some(Spot { chapter, block, at })
            };
            let here = known.as_ref();
            let here = here.and_then(|whole| found(whole, was.page, expected));
            let elsewhere = || {
                let mut others: Vec<usize> = (0..self.chapters.len()).collect();
                others.retain(|other| *other != was.page);
                others.sort_by_key(|other| other.abs_diff(was.page));
                let mut others = others.into_iter();
                others.find_map(|other| found(&Whole::of(&self.chapters[other]), other, 0))
            };
            if let Some(spot) = here.or_else(elsewhere) {
                return (spot, true);
            }
        }
        (self.at_share(share), false)
    }

    /// The sentence that a place is in, by its block and its part of it.
    pub fn sentence_of(&self, spot: Spot) -> Option<(usize, Range<usize>)> {
        let blocks = &self.chapters[spot.chapter].blocks;
        // A picture or a title is told by what follows it.
        let blocks = || {
            let blocks = blocks.iter().enumerate().skip(spot.block);
            blocks.filter(|(_, block)| !block.text.is_empty())
        };
        let is_title = |block: &Block| matches!(block.kind, Kind::Heading(_));
        let told = blocks().find(|(_, block)| !is_title(block));
        let (index, block) = told.or_else(|| blocks().next())?;
        let at = if index == spot.block { spot.at } else { 0 };
        let range = sentence(&block.text, at);
        let words = &block.text[range.clone()];
        let start = range.start + words.len() - words.trim_start().len();
        Some((index, start..range.end))
    }

    /// The words of this sentence.
    pub fn sentence_at(&self, spot: Spot) -> String {
        let Some((block, range)) = self.sentence_of(spot) else {
            return String::new();
        };
        let text = &self.chapters[spot.chapter].blocks[block].text;
        let words: Vec<&str> = text[range].split_whitespace().collect();
        let words = words.join(" ");
        if words.chars().count() <= SENTENCE {
            return words;
        }
        let cut: String = words.chars().take(SENTENCE).collect();
        format!("{}…", cut.trim_end())
    }
}

/// The sentence around a place of a paragraph: from after the last sign that
/// ends one to the next.
fn sentence(text: &str, at: usize) -> Range<usize> {
    let mut start = 0;
    let mut letters = text.char_indices().peekable();
    while let Some((_, letter)) = letters.next() {
        let is_end = matches!(letter, '.' | '!' | '?' | '…' | '。' | '！' | '？' | '\n');
        if !is_end {
            continue;
        }
        // What closes the sentence goes with it.
        while letters
            .next_if(|(_, next)| {
                matches!(
                    next,
                    '.' | '!' | '?' | '…' | '"' | '”' | '’' | ')' | '」' | '』'
                )
            })
            .is_some()
        {}
        // The quotes of French have a space before them.
        let mut rest = letters.clone();
        if rest.next_if(|(_, next)| next.is_whitespace()).is_some()
            && rest.next_if(|(_, next)| *next == '»').is_some()
        {
            letters = rest;
        }
        let end = letters.peek().map_or(text.len(), |(end, _)| *end);
        let is_apart = text[end..]
            .chars()
            .next()
            .is_none_or(|next| next.is_whitespace() || matches!(letter, '。' | '！' | '？' | '\n'));
        // "p. 12": a sentence starts with a capital.
        let next = text[end..].trim_start().chars().next();
        let is_new = next.is_none_or(|next| !next.is_lowercase() && !next.is_numeric());
        let word = text[start..end]
            .split_whitespace()
            .next_back()
            .unwrap_or_default();
        let is_initial = letter == '.' && next.is_some() && is_short(word);
        if !is_apart || !is_new || is_initial {
            continue;
        }
        if end > at {
            return start..end;
        }
        start = end;
    }
    start..text.len()
}

/// "M.", "J.", "Mrs.": a point that does not end a sentence.
fn is_short(word: &str) -> bool {
    const TITLES: [&str; 6] = ["MM.", "Mr.", "Mrs.", "Ms.", "Dr.", "St."];
    let mut letters = word.chars();
    let is_initial = letters.next().is_some_and(char::is_uppercase) && letters.as_str() == ".";
    is_initial || TITLES.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::super::tests::novel;
    use super::*;

    const FIRST: &str = "Le vent soufflait sur la lande depuis trois jours. Personne ne sortait.";
    const SECOND: &str = "Au matin du quatrième, un homme frappa à la porte de l’auberge.";

    fn paragraph(text: &str) -> String {
        format!("<p>{text}</p>")
    }

    fn at(chapter: usize, block: usize, at: usize) -> Spot {
        Spot { chapter, block, at }
    }

    #[test]
    fn a_place_is_kept_with_the_letters_that_follow_it() {
        let book = novel(&[&(paragraph(FIRST) + &paragraph(SECOND))]);
        assert_eq!(
            book.around(at(0, 0, 3)),
            "vent soufflait sur la lande depuis trois"
        );
        let spot = at(0, 0, FIRST.len() - 8);
        let around = book.around(spot);
        assert_eq!(around, "sortait.\nAu matin du quatrième, un homme");
        assert_eq!(
            book.find_around(book.position(spot), &around, 0.0),
            (spot, true)
        );
        assert_eq!(book.around(at(0, 1, SECOND.len())), "\n");
    }

    #[test]
    fn a_place_is_found_in_another_edition() {
        let book = novel(&[
            &paragraph("Avant."),
            &(paragraph(FIRST) + &paragraph(SECOND)),
        ]);
        let spot = at(1, 1, "Au matin du ".len());
        let (was, around) = (book.position(spot), book.around(spot));
        let find = |chapters: &[&str], share| novel(chapters).find_around(was, &around, share);

        // A paragraph more.
        let longer = paragraph("Préface.") + &paragraph(FIRST) + &paragraph(SECOND);
        assert_eq!(
            find(&["<p>Avant.</p>", &longer], 0.0),
            (at(1, 2, spot.at), true)
        );
        // The chapters are cut elsewhere.
        assert_eq!(find(&[&longer], 0.0), (at(0, 2, spot.at), true));
        // A word was corrected, near the start or near the end.
        let corrected = SECOND.replace("frappa", "cogna");
        assert_eq!(
            find(&["<p>x</p>", &paragraph(&corrected)], 0.0),
            (at(1, 0, spot.at), true)
        );
        let corrected = SECOND.replace("quatrième", "4e");
        let about = find(&["<p>x</p>", &paragraph(&corrected)], 0.0);
        assert!(
            about.1 && about.0.block == 0 && about.0.at.abs_diff(spot.at) < 12,
            "{about:?}"
        );
        // Nothing of it is left.
        let lost = find(&["<p>abcdefghij</p>", "<p>klmnopqrst</p>"], 0.75);
        assert_eq!(lost, (at(1, 0, 5), false));
    }

    #[test]
    fn words_that_come_back_are_found_where_they_were() {
        let refrain = paragraph("Et la mer revenait toujours au même endroit, sans se lasser.");
        let others = paragraph("Entre les deux, il se passe quelque chose.");
        let body = format!("{refrain}{others}{refrain}{others}{refrain}");
        let book = novel(&[&body]);
        let spot = at(0, 2, 0);
        let (was, around) = (book.position(spot), book.around(spot));
        let edited = novel(&[&format!("<p>x</p>{body}")]);
        assert_eq!(edited.find_around(was, &around, 0.0), (at(0, 3, 0), true));
    }

    #[test]
    fn a_sentence_is_whole() {
        let text = "M. Durand entra. « Qui est là ? » dit-elle. Il ne répondit pas… Rien.";
        let told = |at: &str| {
            let at = text.find(at).unwrap();
            text[sentence(text, at)].trim().to_string()
        };
        assert_eq!(told("entra"), "M. Durand entra.");
        assert_eq!(
            &"Il en a 2. Elle non."[sentence("Il en a 2. Elle non.", 0)],
            "Il en a 2."
        );
        assert_eq!(sentence("Mrs. Dalloway sortit.", 0).end, 21);
        assert_eq!(told("dit-elle"), "« Qui est là ? » dit-elle.");
        assert_eq!(told("répondit"), "Il ne répondit pas…");
        assert_eq!(told("Rien"), "Rien.");
        assert_eq!(&"あ。い。"[sentence("あ。い。", 6)], "い。");
        assert_eq!(sentence("", 0), 0..0);
    }

    #[test]
    fn a_picture_is_told_by_what_follows_it() {
        let book = novel(&["<img src='a.png'/><h1>Un</h1><p>Une carte. Le nord est en haut.</p>"]);
        assert_eq!(book.sentence_at(at(0, 0, 0)), "Une carte.");
        assert_eq!(book.sentence_at(at(0, 1, 0)), "Une carte.");
        assert_eq!(novel(&["<h1>Un</h1>"]).sentence_at(at(0, 0, 0)), "Un");
        let long = novel(&[&paragraph(&"mot ".repeat(200))]);
        assert!(long.sentence_at(at(0, 0, 0)).ends_with("mot…"));
    }
}
