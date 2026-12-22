//! The number written on a spine, found in the file names of a series.

use super::natural::fold;

/// The place of a book in its series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    pub kind: Kind,
    /// As it is written, without leading zeros: "12", "9.5", "12b".
    pub value: String,
    /// Whether the file says it itself, instead of only its name.
    pub declared: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Volume,
    Chapter,
    /// The name does not say which.
    Unknown,
}

const CHAPTER_WORDS: &[&str] = &["c", "ch", "chap", "chapter", "chapitre", "ep", "episode"];
const VOLUME_WORDS: &[&str] = &["v", "vol", "volume", "t", "tome", "book", "livre"];
/// Korean, Japanese and Chinese put the word after the number. They are
/// folded like the names, which takes Korean syllables apart.
const CHAPTER_SUFFIXES: &[&str] = &["화", "話", "话", "章"];
const VOLUME_SUFFIXES: &[&str] = &["권", "巻", "卷"];

/// A number in a name, with the word just before it.
struct Found<'a> {
    word: &'a str,
    /// Whether nothing separates them: "v3", but not "v 3".
    touches: bool,
    value: &'a str,
    after: &'a str,
    start: usize,
}

/// Finds the number of each book of a series from their names, given without
/// the extension.
pub fn numbers(names: &[&str]) -> Vec<Option<Number>> {
    let folded: Vec<String> = names.iter().map(|name| fold(name)).collect();
    let shared = shared_start(&folded);

    folded
        .iter()
        .map(|name| {
            let found = find_numbers(name);
            let marked = |words: &[&str], suffixes: &[&str], kind| {
                found
                    .iter()
                    .find(|number| {
                        // A single letter alone can be anything: "Plan C 3".
                        let is_word = number.touches || number.word.chars().count() > 1;
                        (is_word && words.contains(&number.word))
                            || suffixes
                                .iter()
                                .any(|suffix| number.after.starts_with(&fold(suffix)))
                    })
                    .map(|number| (kind, number))
            };
            marked(CHAPTER_WORDS, CHAPTER_SUFFIXES, Kind::Chapter)
                .or_else(|| marked(VOLUME_WORDS, VOLUME_SUFFIXES, Kind::Volume))
                // Without a word, the number of a book is the one that changes
                // from one name to the next. A lone book has no such number.
                .or_else(|| {
                    let number = found.iter().find(|number| number.start >= shared)?;
                    (names.len() > 1).then_some((Kind::Unknown, number))
                })
                .map(|(kind, number)| Number {
                    kind,
                    value: tidy(number.value),
                    declared: false,
                })
        })
        .collect()
}

/// A number as a person writes it.
pub fn tidy(value: &str) -> String {
    let value = value.trim_start_matches('0');
    if value.is_empty() || value.starts_with('.') {
        format!("0{value}")
    } else {
        value.to_string()
    }
}

/// How many bytes all the names have in common at their start, without
/// stopping in the middle of a number.
fn shared_start(names: &[String]) -> usize {
    let Some((first, others)) = names.split_first() else {
        return 0;
    };
    let shared = others.iter().fold(first.as_str(), |shared, name| {
        let end = shared
            .char_indices()
            .zip(name.chars())
            .find(|((_, left), right)| left != right)
            .map_or(shared.len().min(name.len()), |((index, _), _)| index);
        &shared[..end]
    });
    shared
        .trim_end_matches(|character: char| character.is_ascii_digit() || character == '.')
        .len()
}

fn find_numbers(name: &str) -> Vec<Found<'_>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = name[from..].find(|character: char| character.is_ascii_digit()) {
        let start = from + offset;
        let digits = |text: &str| {
            text.find(|character: char| !character.is_ascii_digit())
                .unwrap_or(text.len())
        };
        let mut end = start + digits(&name[start..]);
        // A point counts only between digits: "9.5", but not "9. Fin".
        if let Some(decimals) = name[end..].strip_prefix('.')
            && digits(decimals) > 0
        {
            end += 1 + digits(decimals);
        }
        // "12b", but not "3rd".
        let mut rest = name[end..].chars();
        if rest
            .next()
            .is_some_and(|letter| letter.is_ascii_alphabetic())
            && !rest.next().is_some_and(char::is_alphanumeric)
        {
            end += 1;
        }

        let before = name[from..start].trim_end_matches([' ', '.', '_', '-', '#', '\u{b0}']);
        let word_start = before
            .rfind(|character: char| !character.is_alphabetic())
            .map_or(0, |index| {
                index + before[index..].chars().next().map_or(0, char::len_utf8)
            });
        found.push(Found {
            word: &before[word_start..],
            touches: from + before.len() == start,
            value: &name[start..end],
            after: name[end..].trim_start(),
            start,
        });
        from = end;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(names: &[&str], kind: Kind, values: &[&str]) {
        let expected: Vec<_> = values
            .iter()
            .map(|value| {
                Some(Number {
                    kind,
                    value: value.to_string(),
                    declared: false,
                })
            })
            .collect();
        assert_eq!(numbers(names), expected, "{names:?}");
    }

    #[test]
    fn a_word_tells_the_number_and_what_it_counts() {
        check(
            &[
                "Vol.03 Ch.012",
                "Vol 3 - Chapitre 12.5",
                "Chapter 0 - The 3 Wizards",
            ],
            Kind::Chapter,
            &["12", "12.5", "0"],
        );
        check(
            &["Série A - Tome 3", "Série A v04 (2019)"],
            Kind::Volume,
            &["3", "4"],
        );
        check(&["나 혼자만 레벨업 제12화"], Kind::Chapter, &["12"]);
        check(&["葬送のフリーレン 第3巻"], Kind::Volume, &["3"]);
    }

    #[test]
    fn otherwise_it_is_the_number_that_changes() {
        check(&["86 - 012", "86 - 013"], Kind::Unknown, &["12", "13"]);
        check(
            &["Album 1", "Album 10", "Album 1.5"],
            Kind::Unknown,
            &["1", "10", "1.5"],
        );
        check(&["Tome 12b", "Tome 12"], Kind::Volume, &["12b", "12"]);
        check(
            &["Plan C 3", "Plan C 4 - The 3rd Man"],
            Kind::Unknown,
            &["3", "4"],
        );
        check(&["001", "002"], Kind::Unknown, &["1", "2"]);
    }

    #[test]
    fn a_book_without_a_number_has_none() {
        assert_eq!(numbers(&["Akira", "Blame"]), [None, None]);
        assert_eq!(numbers(&["Blade Runner 2049"]), [None], "a lone book");
        assert!(numbers(&[]).is_empty());
    }
}
