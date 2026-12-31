//! Where every book stands on the shelves, for a given size of the window.
//!
//! The proportions are those of the approved drawing, made for a window 782
//! wide and 560 high. A larger one gets larger books, up to a point.

use super::binding::{self, Bound, Item, Kind, Part, bind};
use super::draw::is_upright;
use super::foot;
use super::{Shelf, Unbound};
use crate::i18n::t;
use crate::library::natural::fold;
use crate::library::{Book, BookId, Gap, Library, Presence, Series};
use crate::wording;
use colony_ui::Typography;
use iced::widget::canvas;
use iced::{Point, Rectangle, Size};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The size the proportions are made for.
const DRAWING: Size = Size::new(782.0, 560.0);
const SMALLEST: f32 = 0.8;
const LARGEST: f32 = 2.2;

/// The board, from the edges of the window.
pub const BOARD_MARGIN: f32 = 28.0;
pub const BOARD: f32 = 12.0;
pub const BOARD_SHADOW: f32 = 7.0;
/// The books, from the ends of the board.
pub const FIRST_BOOK: f32 = 16.0;
const LAST_BOOK: f32 = 8.0;

const BETWEEN_COVERS: f32 = 20.0;
const BETWEEN_SPINES: f32 = 2.0;
const BETWEEN_RUNS: f32 = 32.0;
const SPINE: f32 = 20.0;
/// The thinnest and the thickest volume of bound chapters.
const VOLUME: (f32, f32) = (27.0, 46.0);
const FIRST_COVER: Size = Size::new(112.0, 160.0);
const COVER: Size = Size::new(98.0, 140.0);
/// How far a ribbon goes above its cover.
pub const RIBBON_ABOVE: f32 = 6.0;
/// The highest spine, with some air above it.
const RUN_HEIGHT: f32 = 145.0;
/// From one board to the next.
const PITCH: f32 = 208.0;
const LABEL: f32 = 13.0;
const LABEL_ABOVE: f32 = 9.0;
const BETWEEN_SHELVES: f32 = 27.0;
const BELOW_FOOT: f32 = 12.0;
/// A run with one or two books still has room for its name.
const NARROWEST_RUN: f32 = 190.0;
/// Where the words of a spine start, from its foot, and the least that is left
/// free above them.
pub const SPINE_FOOT: f32 = 25.0;
const ABOVE_WORDS: f32 = 25.0;
/// The same for a title that has nothing above it but the band of the spine.
const UNDER_BAND: f32 = 18.0;
/// The letters of a title that is too long, next to the usual ones, and the height
/// of a line then.
const SMALL_TITLE: f32 = 0.82;
pub const TITLE_LINE: f32 = 1.1;
/// Between the number of a spine and the name after it.
pub const AFTER_NUMBER: f32 = 6.0;
/// The words of a cover, from its edges.
const COVER_SIDES: f32 = 14.0;

pub struct Room<'a> {
    pub size: Size,
    /// The height of what is above the first shelf.
    pub header: f32,
    pub typo: Typography,
    /// Only this series, on as many shelves as it needs.
    pub opened: Option<&'a Shelf>,
    /// The first book that shows in the runs that were moved.
    pub starts: &'a HashMap<Shelf, usize>,
    /// The volumes that were opened: their series has shelves of its own.
    pub unbound: Option<&'a Unbound>,
    /// The books that have to show in their run.
    pub shown: &'a [(Shelf, BookId)],
}

#[derive(Debug, Default)]
pub struct Plan {
    /// How much larger than the drawing the books are.
    pub unit: f32,
    pub rows: Vec<Row>,
    /// The furniture goes on for one shelf when there is room.
    pub empty_board: Option<f32>,
    pub foot: Vec<foot::Item>,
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
    /// The empty places, with the numbers that are absent there.
    pub gaps: Vec<(Rectangle, String)>,
    /// All the books of the run, and which of them show. Those that are bound
    /// together show too.
    pub all: Vec<BookId>,
    pub visible: Range<usize>,
    /// The rest is on other shelves.
    pub goes_on: bool,
}

/// A book on its shelf, or several bound together.
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    /// The first one.
    pub id: BookId,
    /// The ranks of its books in the run.
    pub ranks: Range<usize>,
    pub bounds: Rectangle,
    /// Its cover faces the reader. Otherwise, its spine does.
    pub facing: bool,
    pub words: Words,
    /// The parts of a volume whose chapters are not there.
    pub holes: Vec<Hole>,
    /// How many numbers are absent in it.
    pub absent: usize,
}

/// A part of the width of a volume, from 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Hole {
    pub across: Range<f32>,
    pub what: Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// The files are gone.
    Gone,
    /// The numbers were never there.
    Absent,
}

/// What is written on a book.
#[derive(Debug, Clone, PartialEq)]
pub enum Words {
    /// At the foot of the cover: the series, then the book in it. One that
    /// stands alone has no series.
    Cover {
        series: Vec<String>,
        book: Vec<String>,
    },
    /// From the foot of the spine up. Either can be empty, not both.
    Spine {
        number: String,
        /// Two lines at most, side by side.
        title: Vec<String>,
        /// The size of the letters of the title.
        size: f32,
        /// The height left above them.
        free: f32,
    },
}

impl Standing {
    pub fn is_volume(&self) -> bool {
        self.ranks.len() > 1
    }
}

/// What has a place in a run.
#[derive(Debug, Clone)]
enum Slot {
    Book(usize),
    Gap(Gap),
}

struct Candidate<'a> {
    shelf: Shelf,
    label: String,
    label_width: f32,
    books: Vec<&'a Book>,
    widths: Vec<f32>,
    /// The books with the empty places between them.
    slots: Vec<Slot>,
    numbered: bool,
    /// The index of the book to show first of all.
    place: usize,
}

impl Candidate<'_> {
    fn natural_width(&self, unit: f32) -> f32 {
        let widths: Vec<f32> = self
            .slots
            .iter()
            .map(|slot| self.width(slot, unit))
            .collect();
        span(&widths, BETWEEN_SPINES * unit)
    }

    fn width(&self, slot: &Slot, unit: f32) -> f32 {
        match slot {
            Slot::Book(rank) => self.widths[*rank],
            Slot::Gap(_) => (SPINE * unit).round(),
        }
    }

    /// The rank of a book among the books and the empty places.
    fn slot_of(&self, rank: usize) -> usize {
        let is_it = |slot: &Slot| matches!(slot, Slot::Book(book) if *book == rank);
        self.slots.iter().position(is_it).unwrap_or(0)
    }

    /// The books among some slots.
    fn ranks_in(&self, slots: &Range<usize>) -> Range<usize> {
        let mut ranks = self.slots[slots.clone()]
            .iter()
            .filter_map(|slot| match slot {
                Slot::Book(rank) => Some(*rank),
                Slot::Gap(_) => None,
            });
        let first = ranks.next();
        let last = ranks.next_back().or(first);
        first
            .zip(last)
            .map_or(0..0, |(first, last)| first..last + 1)
    }

    /// The parts of these slots that are not there, side by side.
    fn holes_in(&self, slots: &Range<usize>) -> Vec<Hole> {
        let share = |index: usize| (index - slots.start) as f32 / slots.len() as f32;
        let mut holes: Vec<Hole> = Vec::new();
        for index in slots.clone() {
            let what = match &self.slots[index] {
                Slot::Gap(_) => Lost::Absent,
                Slot::Book(rank) if self.books[*rank].presence == Presence::Missing => Lost::Gone,
                Slot::Book(_) => continue,
            };
            let across = share(index)..share(index + 1);
            match holes.last_mut() {
                Some(last) if last.what == what && last.across.end == across.start => {
                    last.across.end = across.end;
                }
                _ => holes.push(Hole { across, what }),
            }
        }
        holes
    }

    fn absent_in(&self, slots: &Range<usize>) -> usize {
        let counts = self.slots[slots.clone()].iter().map(|slot| match slot {
            Slot::Gap(gap) => gap.count,
            Slot::Book(_) => 0,
        });
        counts.sum()
    }

    fn rank_of(&self, id: BookId) -> Option<usize> {
        self.books.iter().position(|book| book.id == id)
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
            row.runs
                .iter()
                .filter(|run| run.shelf == *shelf)
                .find_map(|run| Some((row, run, run.standing(id)?)))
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
            let mut runs = row.runs.iter();
            runs.any(|run| run.shelf == *shelf && run.standing(id).is_some())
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

impl Run {
    /// Where a book stands, alone or in a volume.
    pub fn standing(&self, id: BookId) -> Option<&Standing> {
        let rank = self.all.iter().position(|book| *book == id)?;
        let mut books = self.books.iter();
        books.find(|standing| standing.ranks.contains(&rank))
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

        if let Some(shelf) = self.room.opened {
            let mut candidates = self.candidates().into_iter();
            if let Some(candidate) = candidates.find(|candidate| candidate.shelf == *shelf) {
                top = self.whole_shelf(candidate, &mut plan.rows, top);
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

        let foot = |top| {
            let left = BOARD_MARGIN + 2.0;
            let right = self.room.size.width - left;
            foot::foot(self.library, &self.room.typo, left, right, top)
        };
        (plan.foot, plan.height) = foot(top);
        if let Some(last) = plan.rows.last() {
            let base = last.base + PITCH * self.unit;
            let below = self.below(base);
            if below + plan.height - top + BELOW_FOOT <= self.room.size.height {
                plan.empty_board = Some(base);
                (plan.foot, plan.height) = foot(below);
            }
        }
        plan.height += BELOW_FOOT;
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
                ranks: index..index + 1,
                bounds: Rectangle::new(Point::new(x.round(), base - size.height), size),
                facing: true,
                words: self.cover_words(book, size.width),
                holes: Vec::new(),
                absent: 0,
            });
            x += size.width + BETWEEN_COVERS * unit;
        }
        x += (BETWEEN_RUNS - BETWEEN_COVERS) * unit;

        for (index, book) in reading.iter().enumerate().skip(facing) {
            let width = self.spine_width(book, true);
            if x + width > right {
                break;
            }
            let height = (122.0 + variation(book, 1, 12.0)) * unit;
            let size = Size::new(width, height);
            let ranks = index..index + 1;
            books.push(self.spine(book, ranks, self.name_apart(book), x, base, size));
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
            gaps: Vec::new(),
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

        let finish = |waiting: &mut Vec<(Candidate<'_>, f32)>, rows: &mut Vec<Row>, top: f32| {
            let row = self.row(top, RUN_HEIGHT * self.unit);
            let below = self.below(row.base);
            let runs = self.share_out(std::mem::take(waiting), row.base);
            rows.push(Row { runs, ..row });
            below
        };
        for candidate in self.candidates() {
            let opened = self.room.unbound;
            if let Some(opened) = opened.filter(|opened| opened.shelf == candidate.shelf) {
                if !waiting.is_empty() {
                    top = finish(&mut waiting, rows, top);
                    used = 0.0;
                }
                let place = candidate.slot_of(candidate.place);
                let bound = self.bound(&candidate, place, room);
                let is_opened = |part: &Part| {
                    let mut books = candidate.books[candidate.ranks_in(&part.items)].iter();
                    books.any(|book| opened.books.contains(&book.id))
                };
                let parts = bound.parts.into_iter().flat_map(|part| {
                    if is_opened(&part) {
                        self.singles(&candidate, part.items)
                    } else {
                        vec![part]
                    }
                });
                top = self.spread(&candidate, &parts.collect::<Vec<_>>(), rows, top);
                continue;
            }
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
                top = finish(&mut waiting, rows, top);
                used = 0.0;
            }
            used += wish + if waiting.is_empty() { 0.0 } else { gap };
            waiting.push((candidate, wish));
        }
        if !waiting.is_empty() {
            top = finish(&mut waiting, rows, top);
        }
        top
    }

    fn candidates(&self) -> Vec<Candidate<'_>> {
        let (alone, series): (Vec<&Series>, Vec<&Series>) = self
            .library
            .series
            .iter()
            .partition(|series| series.is_alone());
        let (documents, alone): (Vec<&Series>, Vec<&Series>) = alone
            .into_iter()
            .partition(|series| series.books[0].is_document);
        let (novels, alone): (Vec<&Series>, Vec<&Series>) = alone
            .into_iter()
            .partition(|series| series.books[0].is_novel);

        let mut candidates: Vec<Candidate<'_>> = series
            .into_iter()
            .map(|series| {
                let label = format!("{}, {}", series.name, wording::count(series));
                let shelf = Shelf::Series(series.folder.clone());
                self.series_candidate(shelf, label, series)
            })
            .collect();
        let novels = (novels, Shelf::Novels as Named, NOVELS);
        let documents = (documents, Shelf::Documents as Named, DOCUMENTS);
        for (books, shelf, words) in [novels, documents] {
            let mut others = Vec::new();
            for (folder, books) in by_folder(self.library, books) {
                if folder.as_os_str().is_empty() {
                    others = books;
                    continue;
                }
                let name = folder.file_name().unwrap_or(folder.as_os_str());
                let name = name.to_string_lossy();
                // "Novels, 12 novels" would say it twice.
                let label = if fold(&name) == fold(t(words.shelf)) {
                    name.into_owned()
                } else {
                    let count = wording::counted(words.count, books.len());
                    format!("{name}, {count}")
                };
                candidates.push(self.candidate(shelf(folder), label, books_of(&books), false));
            }
            if !others.is_empty() {
                // Another shelf can already have this name.
                let is_same = |other: &Candidate<'_>| {
                    std::mem::discriminant(&other.shelf)
                        == std::mem::discriminant(&shelf(PathBuf::new()))
                };
                let key = if candidates.iter().any(is_same) {
                    words.others
                } else {
                    words.shelf
                };
                let label = t(key).to_string();
                let shelf = shelf(PathBuf::new());
                candidates.push(self.candidate(shelf, label, books_of(&others), false));
            }
        }
        if !alone.is_empty() {
            let label = t("shelf_alone").to_string();
            candidates.push(self.candidate(Shelf::Alone, label, books_of(&alone), false));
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
            // Books that have nothing to do with each other show from the first.
            place: if numbered { place(&books) } else { 0 },
            slots: (0..books.len()).map(Slot::Book).collect(),
            shelf,
            books,
            numbered,
        }
    }

    fn series_candidate<'a>(
        &self,
        shelf: Shelf,
        label: String,
        series: &'a Series,
    ) -> Candidate<'a> {
        let mut candidate = self.candidate(shelf, label, series.books.iter().collect(), true);
        // From the last one, so that the ranks before it stay right.
        for gap in series.gaps.iter().rev() {
            candidate.slots.insert(gap.before, Slot::Gap(gap.clone()));
        }
        candidate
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
        let label = self.fitted_label(&candidate.label, room + FIRST_BOOK * self.unit);
        let start = self.room.starts.get(&candidate.shelf).copied();
        let shown = self.room.shown.iter().find_map(|(shelf, id)| {
            let is_here = *shelf == candidate.shelf;
            is_here.then(|| candidate.rank_of(*id))?
        });
        if candidate.numbered {
            let place = candidate.slot_of(shown.unwrap_or(candidate.place));
            let Bound { parts, window } = self.bound(candidate, place, room);
            return Run {
                visible: candidate.ranks_in(&window),
                ..self.stand(candidate, &parts, label, x, base)
            };
        }

        let gap = BETWEEN_SPINES * self.unit;
        let mut visible = window(&candidate.widths, start.unwrap_or(0), gap, room);
        if let Some(shown) = shown {
            if shown < visible.start {
                visible = window(&candidate.widths, shown, gap, room);
            }
            while shown >= visible.end {
                visible = window(&candidate.widths, visible.start + 1, gap, room);
            }
        }

        let mut at = x;
        let books = visible
            .clone()
            .map(|index| {
                let book = candidate.books[index];
                let size = Size::new(candidate.widths[index], self.own_height(book));
                let name = (None, book.title.as_str());
                let standing = self.spine(book, index..index + 1, name, at, base, size);
                at += size.width + gap;
                standing
            })
            .collect();
        Run {
            shelf: candidate.shelf.clone(),
            label,
            x,
            width: at - gap - x,
            books,
            gaps: Vec::new(),
            all: candidate.books.iter().map(|book| book.id).collect(),
            visible,
            goes_on: false,
        }
    }

    /// How the books of a series stand in a place that can be too small for all
    /// of them.
    fn bound(&self, candidate: &Candidate<'_>, shown: usize, room: f32) -> Bound {
        let items: Vec<Item> = candidate
            .slots
            .iter()
            .map(|slot| Item {
                width: candidate.width(slot, self.unit),
                kind: match slot {
                    Slot::Book(rank) => kind_of(candidate.books[*rank]),
                    Slot::Gap(_) => Kind::Apart,
                },
            })
            .collect();
        bind(&items, shown, &self.binding(room))
    }

    fn binding(&self, room: f32) -> binding::Place {
        // Large letters need a thicker one.
        let thinnest = (VOLUME.0 * self.unit).max(self.words_size() * 1.4);
        binding::Place {
            room,
            gap: BETWEEN_SPINES * self.unit,
            volume: (thinnest, (VOLUME.1 * self.unit).max(thinnest)),
        }
    }

    /// Stands the parts of a series next to each other, from `x` on.
    fn stand(
        &self,
        candidate: &Candidate<'_>,
        parts: &[Part],
        label: String,
        x: f32,
        base: f32,
    ) -> Run {
        let gap = BETWEEN_SPINES * self.unit;
        let height = 116.0 * self.unit;
        let (mut books, mut gaps) = (Vec::new(), Vec::new());
        let mut at = x;
        for part in parts {
            let slots = &candidate.slots[part.items.clone()];
            let ranks = candidate.ranks_in(&part.items);
            let size = Size::new(part.width, height);
            if let [Slot::Gap(absent)] = slots {
                let corner = Point::new(at.round(), (base - height).round());
                gaps.push((Rectangle::new(corner, size), absent.numbers.clone()));
            } else if let [book, .., end] = &candidate.books[ranks.clone()] {
                let words = volume_words(book, end, ranks.len());
                books.push(Standing {
                    holes: candidate.holes_in(&part.items),
                    absent: candidate.absent_in(&part.items),
                    ..self.spine(book, ranks, (Some(&words), ""), at, base, size)
                });
            } else if let [book] = &candidate.books[ranks.clone()] {
                let (words, size) = if candidate.numbered {
                    (number(book), size)
                } else {
                    let size = Size::new(size.width, self.own_height(book));
                    ((None, book.title.as_str()), size)
                };
                books.push(Standing {
                    absent: candidate.absent_in(&part.items),
                    ..self.spine(book, ranks, words, at, base, size)
                });
            }
            at += part.width + gap;
        }
        Run {
            shelf: candidate.shelf.clone(),
            label,
            x,
            width: at - gap - x,
            books,
            gaps,
            all: candidate.books.iter().map(|book| book.id).collect(),
            visible: 0..candidate.books.len(),
            goes_on: false,
        }
    }

    /// Each of these slots as a part of its own.
    fn singles(&self, candidate: &Candidate<'_>, slots: Range<usize>) -> Vec<Part> {
        let part = |slot: usize| Part {
            items: slot..slot + 1,
            width: candidate.width(&candidate.slots[slot], self.unit),
        };
        slots.map(part).collect()
    }

    /// All the books of a shelf, on as many as needed.
    fn whole_shelf(&self, mut candidate: Candidate<'_>, rows: &mut Vec<Row>, top: f32) -> f32 {
        let books = candidate.books.iter();
        let read = books.filter(|book| book.progress.finished).count();
        let read = match read {
            0 => t("count_none_read").to_string(),
            read => wording::counted("count_read", read),
        };
        candidate.label = format!("{}, {read}", candidate.label);
        let parts = self.singles(&candidate, 0..candidate.slots.len());
        self.spread(&candidate, &parts, rows, top)
    }

    /// Stands the parts of a series on as many shelves as they need.
    fn spread(
        &self,
        candidate: &Candidate<'_>,
        parts: &[Part],
        rows: &mut Vec<Row>,
        mut top: f32,
    ) -> f32 {
        let (left, right) = self.sides();
        let gap = BETWEEN_SPINES * self.unit;
        let widths: Vec<f32> = parts.iter().map(|part| part.width).collect();
        let mut next = 0;
        while next < parts.len() {
            let shown = row_from(&widths, next, gap, right - left);
            let row = self.row(top, RUN_HEIGHT * self.unit);
            let label = if next == 0 {
                self.fitted_label(&candidate.label, right - left)
            } else {
                String::new()
            };
            let run = Run {
                goes_on: true,
                ..self.stand(candidate, &parts[shown.clone()], label, left, row.base)
            };
            top = self.below(row.base);
            rows.push(Row {
                runs: vec![run],
                ..row
            });
            next = shown.end;
        }
        top
    }

    /// What to write on a book away from the others of its series: its number
    /// there, and the name of the series.
    fn name_apart<'b>(&'b self, book: &'b Book) -> (Option<&'b str>, &'b str) {
        let series = self.library.find(book.id).map(|(series, _)| series);
        match (series, &book.number) {
            (Some(series), Some(number)) if !series.is_alone() => {
                (Some(&number.value), &series.name)
            }
            _ => (None, &book.title),
        }
    }

    fn spine(
        &self,
        book: &Book,
        ranks: Range<usize>,
        (number, title): (Option<&str>, &str),
        x: f32,
        base: f32,
        size: Size,
    ) -> Standing {
        let (letters, font) = (self.words_size(), self.room.typo.regular);
        let number = number.unwrap_or_default().to_string();
        let width = |words: &str| wording::width(words, letters, font);
        let mut used = SPINE_FOOT * self.unit;
        if !number.is_empty() {
            used += width(&number);
            if !title.is_empty() {
                used += AFTER_NUMBER * self.unit;
            }
        }
        // The ribbon and the band of paper need this room.
        let is_free = number.is_empty() && !book.is_new && !book.progress.is_under_way();
        let above = if is_free { UNDER_BAND } else { ABOVE_WORDS };
        let room = size.height - used - above * self.unit;
        let (title, title_size) = if is_upright(title) {
            let most = (room / (letters * UPRIGHT_LINE)) as usize;
            (vec![upright(title, most)], letters)
        } else {
            self.title_on_spine(title, Size::new(size.width, room))
        };
        used += match &title[..] {
            [title] if is_upright(title) => title.chars().count() as f32 * letters * UPRIGHT_LINE,
            lines => {
                let widths = lines.iter();
                let widths = widths.map(|line| wording::width(line, title_size, font));
                widths.fold(0.0, f32::max)
            }
        };
        Standing {
            id: book.id,
            ranks,
            bounds: Rectangle::new(Point::new(x.round(), (base - size.height).round()), size),
            facing: false,
            words: Words::Spine {
                number,
                title,
                size: title_size,
                free: (size.height - used).max(0.0),
            },
            holes: Vec::new(),
            absent: 0,
        }
    }

    /// A title as large as it can be written whole: on one line, on two side by
    /// side on a thick spine, or in smaller letters. The longest ones are cut.
    fn title_on_spine(&self, title: &str, room: Size) -> (Vec<String>, f32) {
        let (letters, font) = (self.words_size(), self.room.typo.regular);
        let small = letters * SMALL_TITLE;
        let has_two = |size: f32| 2.0 * size * TITLE_LINE <= room.width - 3.0 * self.unit;
        let mut last = (Vec::new(), letters);
        for (size, lines) in [(letters, 1), (letters, 2), (small, 1), (small, 2)] {
            if lines == 2 && !has_two(size) {
                continue;
            }
            last = (wording::lines(title, size, font, room.height, lines), size);
            if !last.0.last().is_some_and(|line| line.ends_with('…')) {
                break;
            }
        }
        last
    }

    fn words_size(&self) -> f32 {
        words_size(self.unit, self.room.typo.scale)
    }

    fn cover_words(&self, book: &Book, width: f32) -> Words {
        let typo = &self.room.typo;
        let size = cover_words_size(self.unit, typo.scale);
        let room = width - COVER_SIDES * self.unit;
        let lines = |words, size, font| wording::lines(words, size, font, room, 2);
        match self.library.find(book.id) {
            Some((series, _)) if !series.is_alone() => Words::Cover {
                series: lines(&series.name, size * SERIES_ON_COVER, typo.regular),
                book: vec![wording::fitted(
                    &wording::short_name(book),
                    size,
                    typo.bold,
                    room,
                )],
            },
            _ => Words::Cover {
                series: Vec::new(),
                book: lines(&book.title, size, typo.bold),
            },
        }
    }

    fn fitted_label(&self, label: &str, room: f32) -> String {
        let typo = &self.room.typo;
        wording::fitted(label, typo.sz(LABEL as u16), typo.regular, room)
    }

    /// The height of a book that stands on its own.
    fn own_height(&self, book: &Book) -> f32 {
        (94.0 + variation(book, 1, 29.0)) * self.unit
    }

    /// Larger text needs a wider spine. A thick book has one too, and for a novel
    /// nothing else counts. Even a thin one has room for a title on two lines.
    fn spine_width(&self, book: &Book, varied: bool) -> f32 {
        let (pages, thinnest, thickest) = match book.letters {
            Some(letters) => (
                (letters / wording::LETTERS_OF_A_PAGE).max(1) as f32,
                3.0,
                14.0,
            ),
            None => (book.pages.unwrap_or_default().max(1) as f32, 0.0, 8.0),
        };
        let thick = ((pages / 80.0).log2() * 3.0).clamp(0.0, thickest - thinnest) + thinnest;
        let varied = varied && book.letters.is_none();
        let varied = if varied { variation(book, 0, 9.0) } else { 0.0 };
        let text = self.words_size() * 1.25;
        ((SPINE + thick.max(varied)) * self.unit).max(text).round()
    }
}

fn books_of<'a>(series: &[&'a Series]) -> Vec<&'a Book> {
    series.iter().flat_map(|series| &series.books).collect()
}

/// What the spine of a book says among the others of its series.
fn number(book: &Book) -> (Option<&str>, &str) {
    match &book.number {
        Some(number) => (Some(&number.value), ""),
        None => (None, &book.title),
    }
}

/// What is written on a volume: the numbers it goes from and to.
fn volume_words(first: &Book, last: &Book, count: usize) -> String {
    match (&first.number, &last.number) {
        (Some(first), Some(last)) => format!("{}-{}", first.value, last.value),
        _ => wording::counted("count_books", count),
    }
}

/// How a book can be bound with others.
fn kind_of(book: &Book) -> Kind {
    let stands_out = book.is_marked || book.is_damaged() || book.progress.is_under_way();
    if stands_out {
        Kind::Apart
    } else if book.presence == Presence::Missing {
        Kind::Gone
    } else if book.is_new {
        Kind::New
    } else if book.progress.finished {
        Kind::Read
    } else {
        Kind::Unread
    }
}

/// A title written from top to bottom, one letter under the other: a space
/// would be a hole.
fn upright(title: &str, most: usize) -> String {
    let letters: Vec<char> = title.chars().filter(|letter| *letter != ' ').collect();
    if letters.len() <= most {
        return letters.into_iter().collect();
    }
    let kept = letters.into_iter().take(most.saturating_sub(1).max(1));
    kept.chain(['…']).collect()
}

/// The size of what is written on a spine.
pub fn words_size(unit: f32, text: f32) -> f32 {
    11.0 * unit * text.clamp(0.85, 1.7)
}

/// The name of the series on a cover, next to the size of the number under it.
pub const SERIES_ON_COVER: f32 = 0.8;
/// The height of a line of one letter, next to the size of the letter.
pub const UPRIGHT_LINE: f32 = 1.1;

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

/// Makes the shelf of a folder.
type Named = fn(PathBuf) -> Shelf;

/// The texts of the shelves of one kind of books.
#[derive(Clone, Copy)]
struct Labels {
    shelf: &'static str,
    /// For those that are in no folder of their own, when others are.
    others: &'static str,
    count: &'static str,
}

const NOVELS: Labels = Labels {
    shelf: "shelf_novels",
    others: "shelf_other_novels",
    count: "count_novels",
};
const DOCUMENTS: Labels = Labels {
    shelf: "shelf_documents",
    others: "shelf_other_documents",
    count: "count_documents",
};

/// The books of `library` that a search finds, with the shelf where they stand.
pub fn found(library: &Library, query: &str) -> Vec<(Shelf, BookId)> {
    if fold(query).trim().is_empty() {
        return Vec::new();
    }
    let named = shelves_by_folder(library);
    let found = library.search(query).into_iter();
    found
        .map(|(series, book)| (shelf_of(series, &named), book.id))
        .collect()
}

/// The shelves of the novels and of the documents, by the folder of each book.
fn shelves_by_folder(library: &Library) -> HashMap<&Path, Shelf> {
    type IsOne = fn(&Book) -> bool;
    let kinds: [(IsOne, Named); 2] = [
        (|book| book.is_document, Shelf::Documents),
        (|book| book.is_novel && !book.is_document, Shelf::Novels),
    ];
    let mut shelves = HashMap::new();
    for (is_one, shelf) in kinds {
        let books = library.series.iter();
        let books = books.filter(|series| series.is_alone() && is_one(&series.books[0]));
        for (folder, books) in by_folder(library, books.collect()) {
            let books = books.into_iter();
            shelves.extend(books.map(|book| (book.folder.as_path(), shelf(folder.clone()))));
        }
    }
    shelves
}

/// The shelf where the books of a series stand.
fn shelf_of(series: &Series, named: &HashMap<&Path, Shelf>) -> Shelf {
    if !series.is_alone() {
        return Shelf::Series(PathBuf::clone(&series.folder));
    }
    let shelf = named.get(series.folder.as_path());
    shelf.cloned().unwrap_or(Shelf::Alone)
}

/// Whether a shelf has books.
pub fn has(library: &Library, shelf: &Shelf) -> bool {
    let named = shelves_by_folder(library);
    let mut series = library.series.iter();
    series.any(|series| shelf_of(series, &named) == *shelf)
}

/// Books on their own, by the folder that gives its name to their shelf. The
/// others are under an empty path: those right in a chosen folder, and the ones
/// that are alone in theirs, as some programs keep them.
fn by_folder<'a>(library: &Library, books: Vec<&'a Series>) -> BTreeMap<PathBuf, Vec<&'a Series>> {
    let mut folders: BTreeMap<PathBuf, Vec<&Series>> = BTreeMap::new();
    for series in books {
        let folder = series.books[0].path.parent().map(Path::to_path_buf);
        let folder = folder.unwrap_or_default();
        let is_chosen = library.folders.iter().any(|chosen| chosen.path == folder);
        let folder = if is_chosen { PathBuf::new() } else { folder };
        folders.entry(folder).or_default().push(series);
    }
    let lone: Vec<PathBuf> = folders
        .iter()
        .filter(|(folder, books)| books.len() == 1 && !folder.as_os_str().is_empty())
        .map(|(folder, _)| folder.clone())
        .collect();
    for folder in lone {
        let books = folders.remove(&folder).unwrap_or_default();
        folders.entry(PathBuf::new()).or_default().extend(books);
    }
    folders
}

#[cfg(test)]
mod tests;
