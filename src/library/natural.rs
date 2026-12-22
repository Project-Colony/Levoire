//! Comparing names the way people do: 10 after 9, and accents aside.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// `text` in lowercase and without accents, to compare or search. Both sides
/// of a comparison go through here, so a name written "é" matches one written
/// "e" and a separate accent, as macOS does.
pub fn fold(text: &str) -> String {
    text.nfkd()
        .filter(|character| !is_combining_mark(*character))
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Chunk {
    /// A number without its leading zeros. The length comes first, so numbers
    /// of any size compare by value.
    Number(usize, String),
    Text(String),
}

/// What a name is sorted by. The name itself settles a tie, so "1" and "01"
/// always come out in the same order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    parts: Vec<Vec<Chunk>>,
    name: String,
}

/// The key of a plain name.
pub fn key(name: &str) -> Key {
    Key {
        parts: vec![chunks(name)],
        name: name.to_string(),
    }
}

/// The key of a path inside an archive: folders are compared one by one, so
/// that "2/9.jpg" comes before "10/1.jpg".
pub fn path_key(path: &str) -> Key {
    let file = path.rfind(['/', '\\']).map_or(0, |separator| separator + 1);
    // The extension is left out, or "9.5.jpg" would come before "9.jpg".
    let end = path[file..].rfind('.').map_or(path.len(), |dot| file + dot);
    Key {
        parts: path[..end].split(['/', '\\']).map(chunks).collect(),
        name: path.to_string(),
    }
}

fn chunks(name: &str) -> Vec<Chunk> {
    let folded = fold(name);
    let mut chunks = Vec::new();
    let mut rest = folded.as_str();
    while let Some(first) = rest.chars().next() {
        let digits = first.is_ascii_digit();
        let end = rest
            .find(|character: char| character.is_ascii_digit() != digits)
            .unwrap_or(rest.len());
        let (chunk, after) = rest.split_at(end);
        chunks.push(if digits {
            let number = chunk.trim_start_matches('0');
            Chunk::Number(number.len(), number.to_string())
        } else {
            Chunk::Text(chunk.to_string())
        });
        rest = after;
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted<const N: usize>(key: fn(&str) -> Key, names: [&str; N]) -> [&str; N] {
        let mut reversed = names;
        reversed.reverse();
        reversed.sort_by_cached_key(|name| key(name));
        reversed
    }

    #[test]
    fn numbers_compare_by_value() {
        for names in [
            ["Ch 2", "Ch 9", "Ch 9.5", "Ch 10"],
            ["Ch 9", "Ch 9 - Fin", "Ch 010", "Ch 11"],
            [
                "1",
                "2",
                "99999999999999999999999",
                "100000000000000000000000",
            ],
            ["제2화", "제9화", "제10화", "제100화"],
            ["a", "É 1", "e 2", "f"],
        ] {
            assert_eq!(sorted(key, names), names);
        }
    }

    #[test]
    fn an_equal_number_still_has_one_order() {
        assert_eq!(sorted(key, ["01", "1"]), ["01", "1"]);
    }

    #[test]
    fn pages_follow_their_folders() {
        let names = ["2/9.jpg", "2/9.5.jpg", "2/10.png", "10/1.jpg", "10\\2.jpg"];
        assert_eq!(sorted(path_key, names), names);
        let names = ["Vol. 2/1.jpg", "Vol. 10/1.jpg", "Vol. 10/no extension"];
        assert_eq!(sorted(path_key, names), names);
    }

    #[test]
    fn accents_and_case_do_not_matter_to_a_search() {
        assert_eq!(fold("ÉLÈVE"), "eleve");
        assert_eq!(fold("e\u{301}"), fold("é"));
        assert_eq!(fold("１２"), "12");
        assert!(fold("나 혼자만 레벨업").contains(&fold("레벨")));
    }
}
