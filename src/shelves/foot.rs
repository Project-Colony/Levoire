//! What stands under the last shelf: what the colours of the spines mean, how
//! to add books, and the files that are not on the shelves.

use crate::i18n::t;
use crate::library::{Book, Library, Presence};
use crate::wording;
use colony_ui::Typography;
use iced::{Point, Rectangle, Size};

const WORDS: u16 = 12;
/// The most lines a message takes.
const LINES: usize = 4;
const BETWEEN_ITEMS: f32 = 18.0;
/// The small spines of the legend, for a text of the usual size.
const SAMPLE: Size = Size::new(8.0, 14.0);
const AFTER_SAMPLE: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Words,
    /// The words come after a small spine that shows what they mean.
    Sample(Sample),
    AddFolder,
    OpenFile,
}

/// How a spine can look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sample {
    Read,
    Unread,
    New,
    /// With a bookmark.
    Marked,
    Gone,
    /// The place of a number that is absent.
    Absent,
    Damaged,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub kind: Kind,
    pub words: String,
    /// With the small spine, when there is one.
    pub bounds: Rectangle,
}

impl Item {
    pub fn is_link(&self) -> bool {
        matches!(self.kind, Kind::AddFolder | Kind::OpenFile)
    }
}

/// The small spine of the legend at a size of the text, with the space after it.
pub fn sample(typo: &Typography) -> (Size, f32) {
    (SAMPLE * typo.scale, AFTER_SAMPLE * typo.scale)
}

pub fn text_size(typo: &Typography) -> f32 {
    typo.sz(WORDS)
}

/// Places the words from `top` down, and gives where they end.
pub fn foot(
    library: &Library,
    typo: &Typography,
    left: f32,
    right: f32,
    top: f32,
) -> (Vec<Item>, f32) {
    let size = text_size(typo);
    let height = (size * 1.45).ceil();
    let room = (right - left).max(40.0);
    let mut items = Vec::new();
    let mut y = top;

    // What is not on the shelves needs no explanation.
    let is_there = |is_so: fn(&Book) -> bool| {
        let mut books = library.series.iter().flat_map(|series| &series.books);
        books.any(is_so)
    };
    let is_gone = |book: &Book| book.presence == Presence::Missing;
    let samples = [
        (true, Sample::Read, "legend_read"),
        (true, Sample::Unread, "legend_unread"),
        (is_there(|book| book.is_new), Sample::New, "legend_new"),
        (
            is_there(|book| book.is_marked),
            Sample::Marked,
            "legend_marked",
        ),
        (is_there(is_gone), Sample::Gone, "legend_gone"),
        (
            library.series.iter().any(|series| !series.gaps.is_empty()),
            Sample::Absent,
            "legend_absent",
        ),
        (
            is_there(Book::is_damaged),
            Sample::Damaged,
            "legend_damaged",
        ),
    ];
    let samples = samples.into_iter().filter(|(is_there, ..)| *is_there);

    let mut x = left;
    for (kind, words) in [(Kind::Words, t("legend"))]
        .into_iter()
        .chain(samples.map(|(_, sample, words)| (Kind::Sample(sample), t(words))))
        .chain([
            (Kind::AddFolder, t("foot_add_folder")),
            (Kind::OpenFile, t("action_pick_file")),
        ])
    {
        let mut width = wording::width(words, size, typo.regular);
        if let Kind::Sample(_) = kind {
            let (spine, after) = sample(typo);
            width += spine.width + after;
        }
        // The links are apart from the legend.
        if kind == Kind::AddFolder && x > left {
            x += BETWEEN_ITEMS;
        }
        if x > left && x + width > right {
            x = left;
            y += height;
        }
        items.push(Item {
            kind,
            words: words.to_string(),
            bounds: Rectangle::new(Point::new(x, y), Size::new(width, height)),
        });
        x += width + BETWEEN_ITEMS;
    }
    y += height;

    let examining =
        (library.to_examine > 0).then(|| wording::counted("examining", library.to_examine));
    let notes = examining
        .into_iter()
        .chain(wording::troubles(library))
        .chain(wording::other_formats(library));
    for note in notes {
        y += 4.0;
        for words in wording::lines(&note, size, typo.regular, room, LINES) {
            items.push(Item {
                kind: Kind::Words,
                words,
                bounds: Rectangle::new(Point::new(left, y), Size::new(room, height)),
            });
            y += height;
        }
    }
    (items, y)
}
