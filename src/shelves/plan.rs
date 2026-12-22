//! Where every book stands on the shelves, for a given size of the window.
//!
//! The proportions are those of the approved drawing, made for a window 782
//! wide and 560 high. A larger one gets larger books, up to a point.

use super::Shelf;
use super::draw::is_upright;
use crate::i18n::t;
use crate::library::natural::fold;
use crate::library::{Book, BookId, Library, Series};
use crate::wording;
use colony_ui::Typography;
use iced::widget::canvas;
use iced::{Point, Rectangle, Size};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The size the proportions are made for.
const DRAWING: Size = Size::new(782.0, 560.0);
const SMALLEST: f32 = 0.8;
const LARGEST: f32 = 1.5;

/// The board, from the edges of the window.
pub const BOARD_MARGIN: f32 = 28.0;
pub const BOARD: f32 = 12.0;
pub const BOARD_SHADOW: f32 = 7.0;
/// The books, from the ends of the board.
const FIRST_BOOK: f32 = 16.0;
const LAST_BOOK: f32 = 8.0;

const BETWEEN_COVERS: f32 = 20.0;
const BETWEEN_SPINES: f32 = 2.0;
const BETWEEN_RUNS: f32 = 32.0;
const SPINE: f32 = 20.0;
const FIRST_COVER: Size = Size::new(112.0, 160.0);
const COVER: Size = Size::new(98.0, 140.0);
/// How far a ribbon goes above its cover.
pub const RIBBON_ABOVE: f32 = 6.0;
/// The highest spine, with some air above it.
const RUN_HEIGHT: f32 = 145.0;
const LABEL: f32 = 13.0;
const LABEL_ABOVE: f32 = 9.0;
const BETWEEN_SHELVES: f32 = 27.0;
/// The place of the book being read in its run: what comes next shows too.
const PLACE_IN_RUN: f32 = 0.75;
/// A run with one or two books still has room for its name.
const NARROWEST_RUN: f32 = 190.0;

pub struct Room<'a> {
    pub size: Size,
    /// The height of what is above the first shelf.
    pub header: f32,
    pub typo: Typography,
    /// Only this series, on as many shelves as it needs.
    pub opened: Option<&'a Path>,
    /// The first book that shows in the runs that were moved.
    pub starts: &'a HashMap<Shelf, usize>,
    /// The books that have to show in their run.
    pub shown: &'a [(Shelf, BookId)],
}

#[derive(Debug, Default)]
pub struct Plan {
    /// How much larger than the drawing the books are.
    pub unit: f32,
    pub rows: Vec<Row>,
    /// Where the words under the last shelf start.
    pub foot: f32,
    pub height: f32,
}

#[derive(Debug)]
pub struct Row {
    pub label_top: f32,
    /// The top of the board.
    pub base: f32,
    pub runs: Vec<Run>,
    /// The words on the spines, which take time to draw.
    pub words: canvas::Cache,
}

/// Books next to each other under one name.
#[derive(Debug)]
pub struct Run {
    pub shelf: Shelf,
    /// Empty when the shelf goes on with the run of the one above.
    pub label: String,
    pub x: f32,
    pub width: f32,
    pub books: Vec<Standing>,
    /// All the books of the run, and which of them show.
    pub all: Vec<BookId>,
    pub visible: Range<usize>,
    /// The rest is on other shelves.
    pub goes_on: bool,
}

/// A book on its shelf.
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub id: BookId,
    pub bounds: Rectangle,
    /// Its cover faces the reader. Otherwise, its spine does.
    pub facing: bool,
    /// What is written on it.
    pub words: String,
}

struct Candidate<'a> {
    shelf: Shelf,
    label: String,
    label_width: f32,
    books: Vec<&'a Book>,
    widths: Vec<f32>,
    numbered: bool,
    /// The index of the book to show first of all.
    place: usize,
}

impl Candidate<'_> {
    fn natural_width(&self, unit: f32) -> f32 {
        span(&self.widths, BETWEEN_SPINES * unit)
    }
}

fn span(widths: &[f32], gap: f32) -> f32 {
    widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32
}

impl Plan {
    pub fn new(library: &Library, room: &Room<'_>) -> Self {
        let scale = (room.size.width / DRAWING.width).min(room.size.height / DRAWING.height);
        let builder = Builder {
            library,
            room,
            unit: scale.clamp(SMALLEST, LARGEST),
        };
        builder.plan()
    }

    pub fn find(&self, shelf: &Shelf, id: BookId) -> Option<(&Row, &Run, &Standing)> {
        self.rows.iter().find_map(|row| {
            let run = row.runs.iter().find(|run| {
                run.shelf == *shelf && run.books.iter().any(|standing| standing.id == id)
            })?;
            let standing = run.books.iter().find(|standing| standing.id == id)?;
            Some((row, run, standing))
        })
    }

    /// The run with all the books of a shelf, even those that do not show.
    pub fn run(&self, shelf: &Shelf) -> Option<&Run> {
        self.rows
            .iter()
            .flat_map(|row| &row.runs)
            .find(|run| run.shelf == *shelf)
    }

    /// The book on the nearest shelf above or below, straight up or down.
    pub fn across(&self, shelf: &Shelf, id: BookId, down: bool) -> Option<(Shelf, BookId)> {
        let row = self.rows.iter().position(|row| {
            row.runs.iter().any(|run| {
                run.shelf == *shelf && run.books.iter().any(|standing| standing.id == id)
            })
        })?;
        let x = self.find(shelf, id)?.2.bounds.center_x();
        let mut rows: Box<dyn Iterator<Item = &Row>> = if down {
            Box::new(self.rows[row + 1..].iter())
        } else {
            Box::new(self.rows[..row].iter().rev())
        };
        rows.find_map(|row| {
            row.runs
                .iter()
                .flat_map(|run| run.books.iter().map(move |standing| (run, standing)))
                .min_by(|(_, left), (_, right)| {
                    let distance = |standing: &Standing| (standing.bounds.center_x() - x).abs();
                    distance(left).total_cmp(&distance(right))
                })
                .map(|(run, standing)| (run.shelf.clone(), standing.id))
        })
    }
}

struct Builder<'a> {
    library: &'a Library,
    room: &'a Room<'a>,
    unit: f32,
}

impl Builder<'_> {
    /// Where the books can stand.
    fn sides(&self) -> (f32, f32) {
        let left = BOARD_MARGIN + FIRST_BOOK * self.unit;
        let right = self.room.size.width - BOARD_MARGIN - LAST_BOOK * self.unit;
        (left, right.max(left + 1.0))
    }

    fn label_height(&self) -> f32 {
        self.room.typo.sz(LABEL as u16) * 1.3
    }

    fn plan(&self) -> Plan {
        let mut plan = Plan {
            unit: self.unit,
            ..Plan::default()
        };
        let mut top = self.room.header;

        if let Some(folder) = self.room.opened {
            let series = self.library.series.iter();
            if let Some(series) = series.clone().find(|series| series.folder == folder) {
                top = self.whole_series(series, &mut plan.rows, top);
            }
        } else {
            let reading = self.library.reading();
            if !reading.is_empty() {
                let height = (FIRST_COVER.height + RIBBON_ABOVE) * self.unit;
                let row = self.row(top, height + LABEL_ABOVE);
                top = self.below(row.base);
                plan.rows.push(Row {
                    runs: self.reading_run(&reading, row.base),
                    ..row
                });
            }
            top = self.runs(&mut plan.rows, top);
        }

        plan.foot = top;
        plan.height = top + self.label_height() * 3.0 + BETWEEN_SHELVES;
        plan
    }

    /// An empty shelf. `books` is the space for its books.
    fn row(&self, top: f32, books: f32) -> Row {
        Row {
            label_top: top,
            base: (top + self.label_height() + books).round(),
            runs: Vec::new(),
            words: canvas::Cache::new(),
        }
    }

    fn below(&self, base: f32) -> f32 {
        base + BOARD + BOARD_SHADOW + BETWEEN_SHELVES * self.unit
    }

    /// The books being read: the last ones face the reader, and the others show
    /// their spine.
    fn reading_run(&self, reading: &[&Book], base: f32) -> Vec<Run> {
        let (left, right) = self.sides();
        let room = right - left;
        let unit = self.unit;
        let covers_width = |count: usize| {
            let others = count.saturating_sub(1) as f32;
            (FIRST_COVER.width + others * (COVER.width + BETWEEN_COVERS)) * unit
        };
        let fitting = (1..=reading.len())
            .take_while(|count| covers_width(*count) <= room)
            .last()
            .unwrap_or(1);
        // The mock-up has three for this width. Each cover more needs room for
        // itself and leaves some to the spines.
        let facing = if fitting == reading.len() {
            fitting
        } else {
            let more = ((room - 700.0 * unit) / (220.0 * unit)).max(0.0) as usize;
            (3 + more).min(6).min(fitting)
        };

        let mut x = left;
        let mut books = Vec::new();
        for (index, book) in reading[..facing].iter().enumerate() {
            let size = if index == 0 { FIRST_COVER } else { COVER } * unit;
            books.push(Standing {
                id: book.id,
                bounds: Rectangle::new(Point::new(x.round(), base - size.height), size),
                facing: true,
                words: self.cover_words(book, size.width),
            });
            x += size.width + BETWEEN_COVERS * unit;
        }
        x += (BETWEEN_RUNS - BETWEEN_COVERS) * unit;

        for book in &reading[facing..] {
            let width = self.spine_width(book, true);
            if x + width > right {
                break;
            }
            let height = (122.0 + variation(book, 1, 12.0)) * unit;
            let series = self.library.find(book.id).map(|(series, _)| series);
            let name = wording::full_name(series, book);
            books.push(self.spine(book, Some(&name), x, base, Size::new(width, height)));
            x += width + BETWEEN_SPINES * unit;
        }
        let all: Vec<BookId> = reading.iter().map(|book| book.id).collect();
        vec![Run {
            shelf: Shelf::Reading,
            label: self.fitted_label(t("shelf_reading"), room),
            x: left,
            width: x - left,
            visible: 0..books.len(),
            books,
            all,
            goes_on: false,
        }]
    }

    /// The series, then the books that are alone in their folder.
    fn runs(&self, rows: &mut Vec<Row>, mut top: f32) -> f32 {
        let gap = BETWEEN_RUNS * self.unit;
        let (left, right) = self.sides();
        let room = right - left;
        let mut waiting: Vec<(Candidate<'_>, f32)> = Vec::new();
        let mut used = 0.0;

        let mut finish = |waiting: &mut Vec<(Candidate<'_>, f32)>, top: f32| {
            let row = self.row(top, RUN_HEIGHT * self.unit);
            let below = self.below(row.base);
            let runs = self.share_out(std::mem::take(waiting), row.base);
            rows.push(Row { runs, ..row });
            below
        };
        for candidate in self.candidates() {
            let half = if room < 420.0 {
                room
            } else {
                (room - gap) / 2.0
            };
            let named = (candidate.label_width + 4.0).min(NARROWEST_RUN * self.unit);
            let wish = candidate
                .natural_width(self.unit)
                .min(half)
                .max(named)
                .min(room);
            if !waiting.is_empty() && used + gap + wish > room + 0.5 {
                top = finish(&mut waiting, top);
                used = 0.0;
            }
            used += wish + if waiting.is_empty() { 0.0 } else { gap };
            waiting.push((candidate, wish));
        }
        if !waiting.is_empty() {
            top = finish(&mut waiting, top);
        }
        top
    }

    fn candidates(&self) -> Vec<Candidate<'_>> {
        let (alone, series): (Vec<&Series>, Vec<&Series>) = self
            .library
            .series
            .iter()
            .partition(|series| series.is_alone());

        let mut candidates: Vec<Candidate<'_>> = series
            .into_iter()
            .map(|series| {
                let label = format!("{}, {}", series.name, wording::count(series));
                let shelf = Shelf::Series(series.folder.clone());
                self.candidate(shelf, label, series.books.iter().collect(), true)
            })
            .collect();
        if !alone.is_empty() {
            let books = alone.iter().flat_map(|series| &series.books).collect();
            let label = t("shelf_alone").to_string();
            candidates.push(self.candidate(Shelf::Alone, label, books, false));
        }
        candidates
    }

    fn candidate<'a>(
        &self,
        shelf: Shelf,
        label: String,
        books: Vec<&'a Book>,
        numbered: bool,
    ) -> Candidate<'a> {
        Candidate {
            // An estimate is enough here: the label is cut to its place later.
            label_width: label.chars().count() as f32 * self.room.typo.sz(LABEL as u16) * 0.62,
            label,
            widths: books
                .iter()
                .map(|book| self.spine_width(book, !numbered))
                .collect(),
            // Books that have nothing to do with each other start at the first.
            place: if numbered { place(&books) } else { 0 },
            shelf,
            books,
            numbered,
        }
    }

    /// Gives the space left on a shelf to the runs that do not fit whole.
    fn share_out(&self, candidates: Vec<(Candidate<'_>, f32)>, base: f32) -> Vec<Run> {
        let gap = BETWEEN_RUNS * self.unit;
        let (left, right) = self.sides();
        let used: f32 = candidates.iter().map(|(_, wish)| wish + gap).sum::<f32>() - gap;
        let mut spare = (right - left - used).max(0.0);
        let mut x = left;
        candidates
            .into_iter()
            .map(|(candidate, wish)| {
                let more = (candidate.natural_width(self.unit) - wish).clamp(0.0, spare);
                spare -= more;
                let run = self.run(&candidate, x, wish + more, base);
                x += wish + more + gap;
                run
            })
            .collect()
    }

    fn run(&self, candidate: &Candidate<'_>, x: f32, room: f32, base: f32) -> Run {
        let gap = BETWEEN_SPINES * self.unit;
        let start = self.room.starts.get(&candidate.shelf).copied();
        let start =
            start.unwrap_or_else(|| start_around(&candidate.widths, candidate.place, gap, room));
        let mut visible = window(&candidate.widths, start, gap, room);
        let shown = self.room.shown.iter().find_map(|(shelf, id)| {
            (*shelf == candidate.shelf)
                .then(|| candidate.books.iter().position(|book| book.id == *id))?
        });
        if let Some(shown) = shown {
            if shown < visible.start {
                visible = window(&candidate.widths, shown, gap, room);
            }
            while shown >= visible.end {
                visible = window(&candidate.widths, visible.start + 1, gap, room);
            }
        }

        let height = 116.0 * self.unit;
        let mut at = x;
        let books = visible
            .clone()
            .map(|index| {
                let book = candidate.books[index];
                let height = if candidate.numbered {
                    height
                } else {
                    (94.0 + variation(book, 1, 29.0)) * self.unit
                };
                let size = Size::new(candidate.widths[index], height);
                let name = (!candidate.numbered).then_some(book.title.as_str());
                let standing = self.spine(book, name, at, base, size);
                at += size.width + gap;
                standing
            })
            .collect();
        Run {
            shelf: candidate.shelf.clone(),
            label: self.fitted_label(&candidate.label, room + FIRST_BOOK * self.unit),
            x,
            width: at - gap - x,
            books,
            all: candidate.books.iter().map(|book| book.id).collect(),
            visible,
            goes_on: false,
        }
    }

    /// All the books of a series, on as many shelves as needed.
    fn whole_series(&self, series: &Series, rows: &mut Vec<Row>, mut top: f32) -> f32 {
        let (left, right) = self.sides();
        let gap = BETWEEN_SPINES * self.unit;
        let books: Vec<&Book> = series.books.iter().collect();
        let read = books.iter().filter(|book| book.progress.finished).count();
        let label = crate::i18n::t_with(
            "shelf_series",
            &[
                ("series", &series.name),
                ("count", &wording::count(series)),
                ("read", &read.to_string()),
            ],
        );
        let candidate = self.candidate(Shelf::Series(series.folder.clone()), label, books, true);

        let mut next = 0;
        while next < candidate.books.len() {
            let visible = row_from(&candidate.widths, next, gap, right - left);
            let row = self.row(top, RUN_HEIGHT * self.unit);
            let mut x = left;
            let books = visible
                .clone()
                .map(|index| {
                    let size = Size::new(candidate.widths[index], 116.0 * self.unit);
                    let standing = self.spine(candidate.books[index], None, x, row.base, size);
                    x += size.width + gap;
                    standing
                })
                .collect();
            top = self.below(row.base);
            rows.push(Row {
                runs: vec![Run {
                    shelf: candidate.shelf.clone(),
                    label: if next == 0 {
                        self.fitted_label(&candidate.label, right - left)
                    } else {
                        String::new()
                    },
                    x: left,
                    width: x - gap - left,
                    books,
                    all: candidate.books.iter().map(|book| book.id).collect(),
                    visible: visible.clone(),
                    goes_on: true,
                }],
                ..row
            });
            next = visible.end;
        }
        top
    }

    /// `name` is for a book whose number alone would say nothing.
    fn spine(&self, book: &Book, name: Option<&str>, x: f32, base: f32, size: Size) -> Standing {
        let words = match (&book.number, name) {
            (Some(number), None) => number.value.clone(),
            (_, Some(name)) if is_upright(name) => name.to_string(),
            // Between the two lines of the spine.
            _ => wording::fitted(
                name.unwrap_or(&book.title),
                self.words_size(),
                self.room.typo.regular,
                size.height - 50.0 * self.unit,
            ),
        };
        Standing {
            id: book.id,
            bounds: Rectangle::new(Point::new(x.round(), (base - size.height).round()), size),
            facing: false,
            words,
        }
    }

    fn words_size(&self) -> f32 {
        words_size(self.unit, self.room.typo.scale)
    }

    fn cover_words(&self, book: &Book, width: f32) -> String {
        let size = cover_words_size(self.unit, self.room.typo.scale);
        // Between the edge and the ribbon.
        let room = width - 32.0 * self.unit;
        wording::fitted(&wording::short_name(book), size, self.room.typo.bold, room)
    }

    fn fitted_label(&self, label: &str, room: f32) -> String {
        let typo = &self.room.typo;
        wording::fitted(label, typo.sz(LABEL as u16), typo.regular, room)
    }

    /// Larger text needs a wider spine. A thick book has one too.
    fn spine_width(&self, book: &Book, varied: bool) -> f32 {
        let pages = book.pages.unwrap_or_default().max(1) as f32;
        let thick = ((pages / 80.0).log2() * 3.0).clamp(0.0, 8.0);
        let varied = if varied { variation(book, 0, 9.0) } else { 0.0 };
        let text = self.words_size() * 1.25;
        ((SPINE + thick.max(varied)) * self.unit).max(text).round()
    }
}

/// The size of what is written on a spine.
pub fn words_size(unit: f32, text: f32) -> f32 {
    11.0 * unit * text.clamp(0.85, 1.7)
}

pub fn cover_words_size(unit: f32, text: f32) -> f32 {
    12.0 * unit * text.clamp(0.85, 1.4)
}

/// Books that stand alone have sizes of their own, which never change.
fn variation(book: &Book, which: u8, most: f32) -> f32 {
    let mut hasher = DefaultHasher::new();
    (book.path.file_name(), which).hash(&mut hasher);
    (hasher.finish() % 1_000) as f32 / 1_000.0 * most
}

/// The book to go on with, or the first one that is not read.
fn place(books: &[&Book]) -> usize {
    let last_opened = books
        .iter()
        .enumerate()
        .filter(|(_, book)| book.progress.opened.is_some())
        .max_by_key(|(_, book)| book.progress.opened);
    let from = last_opened.map_or(0, |(index, _)| index);
    books[from..]
        .iter()
        .position(|book| !book.progress.finished)
        .map_or(from, |index| from + index)
}

/// The books from `first` on that fit in `room`. There is always one.
fn row_from(widths: &[f32], first: usize, gap: f32, room: f32) -> Range<usize> {
    let mut used = -gap;
    let count = widths[first..]
        .iter()
        .take_while(|width| {
            used += gap + **width;
            used <= room + 0.5
        })
        .count();
    first..(first + count.max(1)).min(widths.len())
}

/// The same, but without an empty place after the last book.
fn window(widths: &[f32], first: usize, gap: f32, room: f32) -> Range<usize> {
    let mut used = -gap;
    let last_ones = widths
        .iter()
        .rev()
        .take_while(|width| {
            used += gap + **width;
            used <= room + 0.5
        })
        .count()
        .max(1);
    row_from(widths, first.min(widths.len() - last_ones), gap, room)
}

/// Where a run starts so that `place` shows with most of the past before it.
fn start_around(widths: &[f32], place: usize, gap: f32, room: f32) -> usize {
    let mut used = 0.0;
    let before = widths[..place]
        .iter()
        .rev()
        .take_while(|width| {
            used += **width + gap;
            used <= room * PLACE_IN_RUN
        })
        .count();
    place - before
}

/// The books of `library` that a search finds, with the shelf where they stand.
pub fn found(library: &Library, query: &str) -> Vec<(Shelf, BookId)> {
    if fold(query).trim().is_empty() {
        return Vec::new();
    }
    library
        .search(query)
        .into_iter()
        .filter_map(|book| {
            let (series, _) = library.find(book.id)?;
            Some((shelf_of(series), book.id))
        })
        .collect()
}

pub fn shelf_of(series: &Series) -> Shelf {
    if series.is_alone() {
        Shelf::Alone
    } else {
        Shelf::Series(PathBuf::clone(&series.folder))
    }
}

#[cfg(test)]
mod tests;
