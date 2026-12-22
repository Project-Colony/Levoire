//! The number written on a spine, found in the file names of a series.

use super::natural::fold;

/// The place of a book in its series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    pub kind: Kind,
    /// As it is written, without leading zeros: "12", "9.5", "12b".
    pub value: String,
    /// The volume of a chapter, when it is known. The chapters of some series
    /// start again at 1 in each.
    pub volume: Option<String>,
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
    word_start: usize,
}

impl Found<'_> {
    /// Whether the word before the number is one of those that say what it
    /// counts.
    fn word_is_mark(&self) -> bool {
        CHAPTER_WORDS.contains(&self.word) || VOLUME_WORDS.contains(&self.word)
    }

    /// Whether a word next to the number says what it counts.
    fn is_marked(&self, (words, suffixes): Marks) -> bool {
        // A single letter alone can be anything: "Plan C 3".
        let is_word = self.touches || self.word.chars().count() > 1;
        (is_word && words.contains(&self.word))
            || suffixes
                .iter()
                .any(|suffix| self.after.starts_with(&fold(suffix)))
    }
}

/// The words before a number, and those after it.
type Marks = (&'static [&'static str], &'static [&'static str]);
const CHAPTER: Marks = (CHAPTER_WORDS, CHAPTER_SUFFIXES);
const VOLUME: Marks = (VOLUME_WORDS, VOLUME_SUFFIXES);

/// Finds the number of each book of a series from their names, given without
/// the extension.
pub fn numbers(names: &[&str]) -> Vec<Option<Number>> {
    let folded: Vec<String> = names.iter().map(|name| fold(name)).collect();
    let shared = shared_start(&folded);

    folded
        .iter()
        .map(|name| {
            let found = find_numbers(name);
            let marked = |marks| found.iter().find(|number| number.is_marked(marks));
            let volume = marked(VOLUME);
            let (kind, number) = if let Some(number) = marked(CHAPTER) {
                (Kind::Chapter, number)
            } else if let Some(number) = volume {
                (Kind::Volume, number)
            } else if names.len() > 1 {
                // Without a word, the number of a book is the one that changes
                // from one name to the next. A lone book has no such number.
                let number = found.iter().find(|number| number.start >= shared)?;
                (Kind::Unknown, number)
            } else {
                return None;
            };
            Some(Number {
                kind,
                value: tidy(number.value),
                volume: volume
                    .filter(|_| kind == Kind::Chapter)
                    .map(|volume| tidy(volume.value)),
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

/// What the name of a book says of the ones it goes with.
#[derive(Debug, PartialEq, Eq)]
pub struct Family {
    /// The words before its number, folded. Empty when the name is hardly more
    /// than a number.
    pub key: String,
    /// The same as they are written.
    pub words: String,
    pub is_numbered: bool,
}

/// Books in one folder can have nothing to do with each other. Those with the
/// same words before their number are a series.
pub fn family(name: &str) -> Family {
    let name = without_team(name);
    let folded = fold(name);
    let found = find_numbers(&folded);
    let marked = found
        .iter()
        .find(|number| number.is_marked(CHAPTER) || number.is_marked(VOLUME));
    let end = match (marked, found.first()) {
        // A mark after the number is not in front of it.
        (Some(number), _) if number.word_is_mark() => Some(number.word_start),
        (Some(number), _) => Some(number.start),
        (None, Some(number)) => {
            // "01" and "01 - Title" are numbers, "2001 Nights" is a title.
            let is_title = trimmed(&folded[..number.start]).is_empty()
                && number.after.starts_with(char::is_alphanumeric);
            (!is_title).then_some(number.start)
        }
        (None, None) => None,
    };
    let before = end.map_or(folded.as_str(), |end| &folded[..end]);
    // Folding changes how many bytes a letter takes.
    let written = name
        .char_indices()
        .map(|(start, letter)| &name[..start + letter.len_utf8()])
        .find(|start| fold(start).len() >= before.len())
        .unwrap_or(name);
    Family {
        key: trimmed(before).to_string(),
        words: if before.is_empty() {
            String::new()
        } else {
            trimmed(written).to_string()
        },
        is_numbered: end.is_some(),
    }
}

/// The name after "[Team]", with which many files start.
fn without_team(name: &str) -> &str {
    let after = name
        .trim_start()
        .strip_prefix('[')
        .and_then(|name| name.split_once(']'))
        .map(|(_, after)| after.trim_start());
    after.filter(|after| !after.is_empty()).unwrap_or(name)
}

/// Without what separates a title from its number.
fn trimmed(words: &str) -> &str {
    words.trim_matches([' ', '-', '_', '.', ',', '#', ':', '(', '[', '\u{b0}'])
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
            word_start: from + word_start,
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
                    volume: None,
                    declared: false,
                })
            })
            .collect();
        let mut found = numbers(names);
        for number in found.iter_mut().flatten() {
            number.volume = None;
        }
        assert_eq!(found, expected, "{names:?}");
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
    fn a_chapter_knows_its_volume() {
        let volumes = |names: &[&str]| -> Vec<_> {
            let numbers = numbers(names).into_iter().flatten();
            numbers.map(|number| number.volume).collect()
        };
        let three = Some("3".to_string());
        assert_eq!(volumes(&["Vol.03 Ch.012", "Ch 13"]), [three, None]);
        assert_eq!(volumes(&["Tome 3"]), [None], "its number, not its volume");
    }

    #[test]
    fn the_words_before_the_number_name_the_series() {
        let words = |name| {
            let family = family(name);
            assert_eq!(family.key, fold(&family.words), "{name}");
            family.is_numbered.then_some(family.words)
        };
        for (name, series) in [
            ("Naruto 12", "Naruto"),
            ("Les Élèves - Tome 3", "Les Élèves"),
            ("[Équipe] Les Élèves v03 [2019]", "Les Élèves"),
            ("Area 51 T1", "Area 51"),
            ("Blade 2099 01", "Blade"),
            ("나 혼자만 레벨업 제12화", "나 혼자만 레벨업 제"),
            ("Yotsuba! #04", "Yotsuba!"),
            ("012", ""),
            ("01 - Le départ", ""),
            ("Ch 7 - La fuite", ""),
        ] {
            assert_eq!(words(name).as_deref(), Some(series), "{name}");
        }
        for alone in ["Akira", "2001 Nights", "[Équipe]", "Été"] {
            assert_eq!(words(alone), None, "{alone}");
        }
        assert_eq!(family("Été").words, "Été");
        assert_eq!(family("AKIRA").key, family("Akira 2").key);
    }

    #[test]
    fn a_book_without_a_number_has_none() {
        assert_eq!(numbers(&["Akira", "Blame"]), [None, None]);
        assert_eq!(numbers(&["Blade Runner 2049"]), [None], "a lone book");
        assert!(numbers(&[]).is_empty());
    }
}
