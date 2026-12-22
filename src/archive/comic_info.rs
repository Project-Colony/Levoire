//! `ComicInfo.xml`, the description that comic tools put inside a CBZ.

use crate::reader::Direction;
use serde::Deserialize;

/// The parts of the file that Levoire uses. Everything is optional: a file
/// that cannot be read counts as absent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComicInfo {
    pub title: Option<String>,
    pub number: Option<String>,
    pub volume: Option<String>,
    /// Only when the file says it: many leave the field out.
    pub direction: Option<Direction>,
    /// The page marked as the front cover, counted from 0.
    pub cover: Option<usize>,
    /// The parts of a volume: the page each starts at, and its name.
    pub parts: Vec<(usize, String)>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
struct Xml {
    title: Option<String>,
    number: Option<String>,
    volume: Option<String>,
    manga: Option<String>,
    pages: Pages,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Pages {
    #[serde(rename = "Page")]
    page: Vec<Page>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Page {
    #[serde(rename = "@Image")]
    image: Option<String>,
    #[serde(rename = "@Type")]
    kind: Option<String>,
    #[serde(rename = "@Bookmark")]
    bookmark: Option<String>,
}

impl Page {
    fn number(&self) -> Option<usize> {
        self.image.as_deref()?.trim().parse().ok()
    }
}

pub fn parse(bytes: &[u8]) -> ComicInfo {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let xml: Xml = quick_xml::de::from_str(text).unwrap_or_else(|error| {
        tracing::info!("ComicInfo.xml ignored: {error}");
        Xml::default()
    });

    let direction = match xml.manga.as_deref().map(str::trim) {
        Some("YesAndRightToLeft") => Some(Direction::RightToLeft),
        Some("Yes" | "No") => Some(Direction::LeftToRight),
        _ => None,
    };
    let cover = xml
        .pages
        .page
        .iter()
        .find(|page| page.kind.as_deref() == Some("FrontCover"))
        .and_then(Page::number);
    let parts = xml
        .pages
        .page
        .iter()
        .filter_map(|page| Some((page.number()?, filled(page.bookmark.clone())?)))
        .collect();

    ComicInfo {
        title: filled(xml.title),
        number: filled(xml.number),
        volume: filled(xml.volume),
        direction,
        cover,
        parts,
    }
}

/// Tools write an empty element, or -1 for a number, when they know nothing.
/// A long value is cut: these are labels, not text to read.
fn filled(value: Option<String>) -> Option<String> {
    let value: String = value?.trim().chars().take(300).collect();
    (!value.is_empty() && value != "-1").then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_useful_fields_are_read() {
        let info = parse(
            "\u{feff}<?xml version=\"1.0\"?>
            <ComicInfo xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">
              <Title>Le roi &amp; l’élève</Title><Series>Série A</Series>
              <Number> 12.5 </Number><Volume>-1</Volume><Web/>
              <Manga>YesAndRightToLeft</Manga>
              <Pages><Page Image=\"0\" Bookmark=\"Ch. 1\"/><Page Image=\"2\" Type=\"FrontCover\"/></Pages>
            </ComicInfo>"
                .as_bytes(),
        );

        assert_eq!(
            info,
            ComicInfo {
                title: Some("Le roi & l’élève".into()),
                number: Some("12.5".into()),
                volume: None,
                direction: Some(Direction::RightToLeft),
                cover: Some(2),
                parts: vec![(0, "Ch. 1".into())],
            }
        );
    }

    #[test]
    fn a_broken_or_hostile_file_counts_as_absent() {
        for text in [
            "",
            "not xml",
            "<ComicInfo><Title>cut",
            "<!DOCTYPE a [<!ENTITY b \"bb\"><!ENTITY c \"&b;&b;\">]><ComicInfo><Title>&c;</Title></ComicInfo>",
        ] {
            assert_eq!(parse(text.as_bytes()), ComicInfo::default(), "{text}");
        }
        assert_eq!(parse(&[0xff, 0xfe, 0x3c, 0x00]), ComicInfo::default());
    }

    #[test]
    fn a_direction_is_only_what_the_file_says() {
        let manga = |value: &str| {
            parse(format!("<ComicInfo><Manga>{value}</Manga></ComicInfo>").as_bytes()).direction
        };
        assert_eq!(manga("No"), Some(Direction::LeftToRight));
        assert_eq!(manga("Unknown"), None);
        assert_eq!(parse(b"<ComicInfo/>").direction, None);
    }
}
