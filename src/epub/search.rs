//! Finding words in a novel, whatever their accents and capitals.

use super::{Novel, Spot};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Nobody goes through more than these.
pub const MOST: usize = 2_000;

/// A place with the words, up to `end` in the same block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match {
    pub spot: Spot,
    pub end: usize,
    /// The share of the book before it.
    pub share: f64,
}

impl Novel {
    /// The places with these words, in the order of the book. It stops after
    /// [`MOST`], or once `is_wanted` says no.
    pub fn search(&self, query: &str, is_wanted: &dyn Fn() -> bool) -> Vec<Match> {
        let query = folded(query.trim()).0;
        let mut found = Vec::new();
        if query.is_empty() {
            return found;
        }
        for (chapter, content) in self.chapters.iter().enumerate() {
            if !is_wanted() {
                return found;
            }
            for (block, content) in content.blocks.iter().enumerate() {
                let (text, places) = folded(&content.text);
                for (start, words) in text.match_indices(&query) {
                    if found.len() == MOST {
                        return found;
                    }
                    let spot = Spot {
                        chapter,
                        block,
                        at: places[start],
                    };
                    found.push(Match {
                        spot,
                        end: places[start + words.len()],
                        share: self.share(spot),
                    });
                }
            }
        }
        found
    }
}

/// The text to compare, and for each of its bytes the place of its letter in
/// `text`. The last one is the end.
pub fn folded(text: &str) -> (String, Vec<usize>) {
    let mut result = String::with_capacity(text.len());
    let mut places = Vec::with_capacity(text.len() + 1);
    for (place, letter) in text.char_indices() {
        let start = result.len();
        match letter {
            _ if letter.is_ascii() => result.push(letter.to_ascii_lowercase()),
            // What a keyboard types for these.
            '\u{2018}' | '\u{2019}' => result.push('\''),
            '“' | '”' | '«' | '»' => result.push('"'),
            'œ' | 'Œ' => result.push_str("oe"),
            'æ' | 'Æ' => result.push_str("ae"),
            _ => {
                let parts = std::iter::once(letter).nfkd();
                let parts = parts.filter(|part| !is_combining_mark(*part));
                result.extend(parts.flat_map(char::to_lowercase));
            }
        }
        places.resize(result.len().max(start), place);
    }
    places.push(text.len());
    (result, places)
}

#[cfg(test)]
mod tests {
    use super::super::tests::novel;
    use super::*;

    fn found(chapters: &[&str], query: &str) -> Vec<String> {
        let book = novel(chapters);
        let found = book.search(query, &|| true).into_iter();
        found
            .map(|found| {
                let spot = found.spot;
                let text = &book.chapters[spot.chapter].blocks[spot.block].text;
                format!(
                    "{}.{} {}",
                    spot.chapter,
                    spot.block,
                    &text[spot.at..found.end]
                )
            })
            .collect()
    }

    #[test]
    fn words_are_found_whatever_their_accents() {
        let book = [
            "<p>L’Élève a lu.</p>",
            "<p>un</p><p>des élèves, un cœur\u{a0}!</p>",
        ];
        assert_eq!(found(&book, "eleve"), ["0.0 Élève", "1.1 élève"]);
        assert_eq!(found(&book, " L'ÉLÈVE "), ["0.0 L’Élève"]);
        assert_eq!(found(&book, "coeur !"), ["1.1 cœur\u{a0}!"]);
        // The accent is a letter of its own.
        assert_eq!(
            found(&["<p>e\u{301}te\u{301}!</p>"], "été"),
            ["0.0 e\u{301}te\u{301}"]
        );
        assert!(found(&book, "  ").is_empty() && found(&book, "chat").is_empty());
    }

    #[test]
    fn a_letter_that_is_everywhere_does_not_fill_the_memory() {
        let book = novel(&[&format!("<p>{}</p>", "a ".repeat(5_000))]);
        assert_eq!(book.search("a", &|| true).len(), MOST);
        assert!(book.search("a", &|| false).is_empty());
    }
}
