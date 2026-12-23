//! The table of contents and the links of a PDF, and the places they go to.

use super::{Area, Entry, Link, To};
use hayro::hayro_interpret::TransformExt;
use hayro::hayro_interpret::hayro_syntax::Pdf;
use hayro::hayro_interpret::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Number, Object, ObjectIdentifier, Rect, String as Bytes,
};
use hayro::hayro_interpret::hayro_syntax::page::Page;
use hayro::kurbo::Point;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

/// The most lines, and how far each can be inside of the others.
const MOST_ENTRIES: usize = 5_000;
const DEEPEST: u8 = 15;
/// The most letters of a line.
const LONGEST_NAME: usize = 200;
/// The most links in a page.
const MOST_LINKS: usize = 2_000;
const LONGEST_ADDRESS: usize = 2_000;
/// The most names of places, and the most parts of the tree that has them.
const MOST_NAMES: usize = 100_000;

/// Where a link goes.
#[derive(Debug, Clone, Copy)]
struct Place {
    page: usize,
    offset: f64,
}

pub struct Contents<'a> {
    pages: &'a [Page<'a>],
    catalog: Dict<'a>,
    /// The number of each page, by the object that it is.
    numbers: HashMap<ObjectIdentifier, usize>,
    /// The places that have a name. They are only read when a link uses one.
    named: OnceCell<HashMap<Vec<u8>, Object<'a>>>,
}

impl<'a> Contents<'a> {
    pub fn new(pdf: &'a Pdf) -> Self {
        let pages = pdf.pages();
        let numbers = pages.iter().enumerate();
        let numbers = numbers.filter_map(|(number, page)| Some((page.raw().obj_id()?, number)));
        Self {
            pages,
            catalog: pdf.xref().get(pdf.xref().root_id()).unwrap_or_default(),
            numbers: numbers.collect(),
            named: OnceCell::new(),
        }
    }

    /// The table of contents, in the order it is read.
    pub fn entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        let first = |of: &Dict<'a>| of.get::<Dict<'a>>("First");
        let outlines = self.catalog.get::<Dict<'a>>("Outlines");
        let mut left: Vec<(u8, Dict<'a>)> = Vec::new();
        left.extend(outlines.and_then(|outlines| Some((0, first(&outlines)?))));
        while let Some((level, entry)) = left.pop() {
            // One that comes back would go on for ever.
            let is_new = entry.obj_id().is_none_or(|id| seen.insert(id));
            if !is_new || entries.len() + left.len() >= MOST_ENTRIES {
                continue;
            }
            left.extend(entry.get::<Dict<'a>>("Next").map(|next| (level, next)));
            let below = first(&entry).filter(|_| level < DEEPEST);
            left.extend(below.map(|below| (level + 1, below)));

            let name = entry.get::<Bytes<'_>>("Title");
            let name = name
                .map(|name| line_of(name.as_bytes()))
                .unwrap_or_default();
            if let Some(place) = self.place_of(&entry).filter(|_| !name.is_empty()) {
                entries.push(Entry {
                    level,
                    name,
                    page: place.page,
                    offset: place.offset,
                });
            }
        }
        entries
    }

    pub fn links(&self, page: &Page<'a>) -> Vec<Link> {
        let (width, height) = page.render_dimensions();
        let onto_page = page.initial_transform(true).to_kurbo();
        let area = |rect: Rect| -> Option<Area> {
            let on_page = onto_page
                .transform_rect_bbox(hayro::kurbo::Rect::new(rect.x0, rect.y0, rect.x1, rect.y1));
            let across = |x: f64| (x as f32 / width).clamp(0.0, 1.0);
            let down = |y: f64| (y as f32 / height).clamp(0.0, 1.0);
            let area = [
                across(on_page.x0),
                down(on_page.y0),
                across(on_page.x1),
                down(on_page.y1),
            ];
            (area[0] < area[2] && area[1] < area[3]).then_some(area)
        };
        let notes = page.raw().get::<Array<'a>>("Annots");
        let notes = notes
            .iter()
            .flat_map(|notes| notes.filter_iter::<Dict<'a>>());
        notes
            .filter(|note| {
                let kind = note.get::<Name<'_>>("Subtype");
                kind.is_some_and(|kind| kind.as_ref() == b"Link")
            })
            .filter_map(|note| {
                Some(Link {
                    area: area(note.get::<Rect>("Rect")?)?,
                    to: self.goal_of(&note)?,
                })
            })
            .take(MOST_LINKS)
            .collect()
    }

    fn goal_of(&self, link: &Dict<'a>) -> Option<To> {
        if let Some(place) = self.place_of(link) {
            let down = (place.offset * 1000.0).round() as u16;
            return Some(To::Page(place.page, down));
        }
        let action = link.get::<Dict<'a>>("A")?;
        let address = action.get::<Bytes<'_>>("URI")?;
        let address = words_of(address.as_bytes());
        let address = address.trim();
        // It is shown before anybody follows it. The other kinds start programs.
        let is_known = ["http://", "https://", "mailto:"].iter().any(|start| {
            let shown = address.get(..start.len());
            shown.is_some_and(|shown| shown.eq_ignore_ascii_case(start))
        });
        let is_sound = address.len() <= LONGEST_ADDRESS && !address.contains(char::is_control);
        (is_known && is_sound).then(|| To::Address(address.to_string()))
    }

    /// Where a link or a line of the contents goes in this file.
    fn place_of(&self, link: &Dict<'a>) -> Option<Place> {
        let goal = link.get::<Object<'a>>("Dest").or_else(|| {
            let action = link.get::<Dict<'a>>("A")?;
            let kind = action.get::<Name<'_>>("S")?;
            (kind.as_ref() == b"GoTo").then(|| action.get::<Object<'a>>("D"))?
        })?;
        self.place(&goal)
    }

    fn place(&self, goal: &Object<'a>) -> Option<Place> {
        match goal {
            Object::Array(place) => self.place_in(place),
            Object::Name(name) => self.named(name.as_ref()),
            Object::String(name) => self.named(name.as_bytes()),
            _ => None,
        }
    }

    fn named(&self, name: &[u8]) -> Option<Place> {
        match self.named.get_or_init(|| self.names()).get(name)? {
            Object::Array(place) => self.place_in(place),
            Object::Dict(place) => self.place_in(&place.get::<Array<'a>>("D")?),
            _ => None,
        }
    }

    /// All the places that have a name: in a dictionary for the old files, and in
    /// a tree for the others.
    fn names(&self) -> HashMap<Vec<u8>, Object<'a>> {
        let mut names = HashMap::new();
        if let Some(old) = self.catalog.get::<Dict<'a>>("Dests") {
            for key in old.keys().take(MOST_NAMES) {
                if let Some(place) = old.get::<Object<'a>>(key.as_ref()) {
                    names.insert(key.as_ref().to_vec(), place);
                }
            }
        }
        let tree = self.catalog.get::<Dict<'a>>("Names");
        let mut left: Vec<Dict<'a>> = Vec::new();
        left.extend(tree.and_then(|tree| tree.get::<Dict<'a>>("Dests")));
        let mut seen = HashSet::new();
        while let Some(part) = left.pop() {
            let is_new = part.obj_id().is_none_or(|id| seen.insert(id));
            if !is_new || seen.len() + left.len() > MOST_NAMES {
                continue;
            }
            if let Some(pairs) = part.get::<Array<'a>>("Names") {
                let mut pairs = pairs.flex_iter();
                while let Some(name) = pairs.next::<Bytes<'a>>()
                    && let Some(place) = pairs.next::<Object<'a>>()
                    && names.len() < MOST_NAMES
                {
                    names.insert(name.as_bytes().to_vec(), place);
                }
            }
            if let Some(below) = part.get::<Array<'a>>("Kids") {
                left.extend(below.filter_iter::<Dict<'a>>());
            }
        }
        names
    }

    /// `[page /XYZ left top zoom]` and the like.
    fn place_in(&self, place: &Array<'a>) -> Option<Place> {
        let mut parts = place.raw_iter();
        let page = match parts.next()? {
            MaybeRef::Ref(page) => *self.numbers.get(&page.into())?,
            // Some programs count the pages instead.
            MaybeRef::NotRef(Object::Number(page)) => usize::try_from(page.as_i64()).ok()?,
            MaybeRef::NotRef(_) => return None,
        };
        let shown = self.pages.get(page)?;
        let mut parts = place.flex_iter();
        let _ = parts.next::<Object<'a>>();
        let kind = parts.next::<Name<'a>>();
        let numbers: Vec<Option<f64>> = std::iter::from_fn(|| parts.next::<Object<'a>>())
            .take(4)
            .map(|part| part.into_number().map(|number: Number| number.as_f64()))
            .collect();
        let number = |rank: usize| numbers.get(rank).copied().flatten();
        let (left, top) = match kind.as_ref().map(|kind| kind.as_ref()) {
            Some(b"XYZ") => (number(0), number(1)),
            Some(b"FitH" | b"FitBH") => (None, number(0)),
            Some(b"FitR") => (number(0), number(3)),
            _ => (None, None),
        };
        let offset = top.map_or(0.0, |top| {
            let left = left.unwrap_or(shown.crop_box().x0);
            let on_page = shown.initial_transform(true).to_kurbo() * Point::new(left, top);
            on_page.y / f64::from(shown.render_dimensions().1)
        });
        let offset = if offset.is_finite() {
            offset.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(Place { page, offset })
    }
}

/// The words of a string of the file, on one line and not too long.
fn line_of(bytes: &[u8]) -> String {
    let words = words_of(bytes);
    let words: Vec<&str> = words
        .split(|letter: char| letter.is_whitespace() || letter.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ").chars().take(LONGEST_NAME).collect()
}

/// UTF-16 or UTF-8 when it says so. Otherwise an encoding of its own, which is
/// that of Windows for nearly all the letters.
fn words_of(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair));
        String::from_utf16_lossy(&units.collect::<Vec<_>>())
    };
    match bytes {
        [0xfe, 0xff, words @ ..] => wide(words, u16::from_be_bytes),
        [0xff, 0xfe, words @ ..] => wide(words, u16::from_le_bytes),
        [0xef, 0xbb, 0xbf, words @ ..] => String::from_utf8_lossy(words).into_owned(),
        _ => bytes.iter().map(|byte| letter_of(*byte)).collect(),
    }
}

/// PDFDocEncoding.
fn letter_of(byte: u8) -> char {
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '\u{2014}', '\u{2013}', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”',
        '‘', '’', '‚', '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{fffd}',
        '€',
    ];
    match byte {
        0x18..=0x1f => LOW[usize::from(byte - 0x18)],
        0x80..=0xa0 => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strings_of_a_file_are_read_in_their_encoding() {
        assert_eq!(line_of(b"Pr\xe9face \x90fin\x8d"), "Préface ’fin“");
        assert_eq!(line_of(b"\xfe\xff\0\xc9\0t\0\xe9"), "Été");
        assert_eq!(line_of(b"\xff\xfeA\0"), "A");
        assert_eq!(line_of("\u{feff}Œuvre".as_bytes()), "Œuvre");
        assert_eq!(line_of(b" Two\r\n\tlines\0 "), "Two lines");
        assert_eq!(line_of(&[b'a'; 900]).len(), LONGEST_NAME);
        assert_eq!(line_of(b"\xfe\xff\0"), "", "cut in a letter");
    }
}
