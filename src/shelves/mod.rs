//! The shelves: what is in focus, what is searched for, and which part shows.

mod binding;
mod covers;
mod draw;
mod foot;
mod plan;

pub use draw::{HEADER_EDGE, shelves, wood};
pub use foot::Kind as FootKind;
pub use plan::{BOARD, BOARD_MARGIN, BOARD_SHADOW};

use crate::library::{BookId, Library};
use crate::motion::{Fade, Glide};
use crate::wording::typography;
use covers::Covers;
use iced::mouse::ScrollDelta;
use iced::time::{Duration, Instant};
use iced::{Point, Size, Task};
use plan::{Plan, Room, found};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How long a book takes to rise.
const RISE: Duration = Duration::from_millis(140);
/// A pointer that only passes over a book does not open its card.
const BEFORE_CARD: Duration = Duration::from_millis(180);
/// One notch of the wheel.
const NOTCH: f32 = 90.0;
/// And over the books of a long series, sideways.
const BOOKS_A_NOTCH: f32 = 3.0;

/// A group of books on the shelves. A book can be in two of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Shelf {
    /// The books being read.
    Reading,
    /// The books of this folder.
    Series(PathBuf),
    /// The books that are alone in their folder.
    Alone,
    /// The novels of this folder, each on its own. Without a folder, those that
    /// have none for them.
    Novels(PathBuf),
    /// The same for the documents in pages.
    Documents(PathBuf),
}

impl Shelf {
    /// Whether its books go together, in an order of their own.
    pub fn is_series(&self) -> bool {
        matches!(self, Self::Series(_))
    }
}

/// One book, on one of its shelves.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Spot {
    pub shelf: Shelf,
    pub book: BookId,
}

/// The volumes of a series that are opened, by the books in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unbound {
    shelf: Shelf,
    books: HashSet<BookId>,
}

/// What is under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Book(Spot),
    /// The name of a shelf, which shows it whole.
    Name(Shelf),
    /// The arrow at one end of a run with more books, forward or not.
    More(Shelf, bool),
    /// One of the links under the last shelf.
    Foot(FootKind),
}

#[derive(Debug, Clone)]
pub enum Message {
    Pointer(Option<Target>),
    Wheel(ScrollDelta, Option<Shelf>),
    Press(Target),
    /// A right click.
    Menu(Spot),
    CoverLoaded(PathBuf, Option<iced::advanced::image::Handle>),
}

/// Where the arrow keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toward {
    Left,
    Right,
    Up,
    Down,
    /// The ends of a run.
    First,
    Last,
    /// The top and the bottom of the shelves.
    Top,
    Bottom,
}

pub struct Shelves {
    library: Arc<Library>,
    plan: Plan,
    /// The space for the shelves, and the height of what is above them.
    room: (Size, f32),
    scroll: f32,
    glide: Glide,
    /// Where the keyboard is.
    focus: Option<Spot>,
    hover: Option<Target>,
    /// The books out of their row, and the time when the last one left it.
    risen: Vec<(Spot, Fade)>,
    risen_since: Option<Instant>,
    query: Option<String>,
    /// What the search finds, in the order of the shelves.
    found: Vec<(Shelf, BookId)>,
    matches: HashSet<BookId>,
    /// The shelf shown alone.
    opened: Option<Shelf>,
    starts: HashMap<Shelf, usize>,
    unbound: Option<Unbound>,
    covers: Covers,
}

impl Default for Shelves {
    fn default() -> Self {
        Self {
            library: Arc::default(),
            plan: Plan::default(),
            room: (Size::ZERO, 0.0),
            scroll: 0.0,
            glide: Glide::default(),
            focus: None,
            hover: None,
            risen: Vec::new(),
            risen_since: None,
            query: None,
            found: Vec::new(),
            matches: HashSet::new(),
            opened: None,
            starts: HashMap::new(),
            unbound: None,
            covers: Covers::default(),
        }
    }
}

impl Shelves {
    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn focus(&self) -> Option<&Spot> {
        self.focus.as_ref()
    }

    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// Whether the book in focus is in the window.
    #[cfg(test)]
    pub fn shows_focus(&self) -> bool {
        self.focus.as_ref().is_some_and(|focus| {
            let found = self.plan.find(&focus.shelf, focus.book);
            found.is_some_and(|(row, ..)| {
                let (size, header) = self.room;
                row.label_top - self.scroll >= header - 1.0 && row.base - self.scroll < size.height
            })
        })
    }

    #[cfg(test)]
    pub fn is_at_top(&self) -> bool {
        self.scroll == 0.0
    }

    /// Whether something is searched for that no book has.
    pub fn finds_nothing(&self) -> bool {
        self.matches.is_empty() && self.query().is_some_and(|query| !query.trim().is_empty())
    }

    pub fn opened(&self) -> Option<&Shelf> {
        self.opened.as_ref()
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        self.glide.is_moving()
            || self.risen.iter().any(|(_, fade)| fade.is_moving(now))
            || self
                .risen_since
                .is_some_and(|since| now.saturating_duration_since(since) < BEFORE_CARD + RISE)
    }

    // What changes the shelves.

    pub fn set_library(&mut self, library: Arc<Library>) -> Task<Message> {
        self.library = library;
        let gone = |id| self.library.find(id).is_none();
        if self.focus.as_ref().is_some_and(|spot| gone(spot.book)) {
            self.focus = None;
        }
        if let Some(Target::Book(spot)) = &self.hover
            && gone(spot.book)
        {
            self.hover = None;
        }
        let still_there = |shelf: &Shelf| match shelf {
            Shelf::Series(folder) => {
                let mut series = self.library.series.iter();
                series.any(|series| series.folder == *folder)
            }
            shelf => plan::has(&self.library, shelf),
        };
        self.opened = self.opened.take().filter(still_there);
        self.unbound = self
            .unbound
            .take()
            .filter(|opened| still_there(&opened.shelf));
        self.search_again();
        self.arrange()
    }

    /// `header` is the height of what is drawn over the top of the shelves.
    pub fn set_room(&mut self, size: Size, header: f32) -> Task<Message> {
        if self.room == (size, header) {
            return Task::none();
        }
        self.room = (size, header);
        self.arrange()
    }

    /// Lays the books out again, after a change of the text size or the theme.
    pub fn arrange(&mut self) -> Task<Message> {
        // The first one of each shelf.
        let mut known = HashSet::new();
        let first = self.found.iter().filter(|(shelf, _)| known.insert(shelf));
        let mut shown: Vec<(Shelf, BookId)> = first.cloned().collect();
        // The focus of a series can be on a volume, which stays bound.
        let is_followed = |focus: &&Spot| self.query.is_some() || !focus.shelf.is_series();
        if let Some(focus) = self.focus.as_ref().filter(is_followed) {
            shown.insert(0, (focus.shelf.clone(), focus.book));
        }
        self.plan = self.planned(&shown);
        // In a place too narrow for a volume, it could be nowhere.
        if let Some(focus) = &self.focus
            && self.plan.find(&focus.shelf, focus.book).is_none()
        {
            shown.insert(0, (focus.shelf.clone(), focus.book));
            self.plan = self.planned(&shown);
        }
        // A volume is named by its first book.
        if let Some(volume) = self.focus.as_ref().and_then(|focus| self.volume_at(focus)) {
            self.focus = Some(volume);
        }
        // A run stays where the focus took it.
        for run in self.plan.rows.iter().flat_map(|row| &row.runs) {
            if run.shelf.is_series() {
                continue;
            }
            if self.starts.contains_key(&run.shelf)
                || shown.iter().any(|(shelf, _)| *shelf == run.shelf)
            {
                self.starts.insert(run.shelf.clone(), run.visible.start);
            }
        }
        self.scroll = self.scroll.clamp(0.0, self.furthest());
        self.load_covers()
    }

    fn planned(&self, shown: &[(Shelf, BookId)]) -> Plan {
        let (size, header) = self.room;
        Plan::new(
            &self.library,
            &Room {
                size,
                header,
                typo: typography(),
                opened: self.opened.as_ref(),
                starts: &self.starts,
                unbound: self.unbound.as_ref(),
                shown,
            },
        )
    }

    pub fn set_query(&mut self, query: Option<String>) -> Task<Message> {
        self.unbound = None;
        self.starts.clear();
        self.query = query;
        self.search_again();
        if let Some((shelf, book)) = self.found.first().cloned() {
            self.opened = None;
            return self.set_focus(Some(Spot { shelf, book }));
        }
        // Enter must not open the book of the search before.
        if self
            .query
            .as_deref()
            .is_some_and(|query| !query.trim().is_empty())
        {
            // It is said on the first shelf.
            let _ = self.glide.finish();
            self.glide_by(-self.scroll);
            return self.set_focus(None);
        }
        self.arrange()
    }

    fn search_again(&mut self) {
        let query = self.query.as_deref().unwrap_or_default();
        self.found = found(&self.library, query);
        self.matches = self.found.iter().map(|(_, id)| *id).collect();
    }

    /// Shows one shelf alone, or all of them again.
    pub fn open_shelf(&mut self, shelf: Option<Shelf>) -> Task<Message> {
        self.opened = shelf;
        self.scroll = 0.0;
        self.hover = None;
        if let Some(shelf) = &self.opened
            && self.focus.as_ref().is_none_or(|spot| spot.shelf != *shelf)
        {
            self.focus = None;
        }
        let task = self.arrange();
        self.show_focus();
        task
    }

    // Volumes.

    /// The first book of the volume that is at a spot, when one is.
    pub fn volume_at(&self, spot: &Spot) -> Option<Spot> {
        let (_, _, standing) = self.plan.find(&spot.shelf, spot.book)?;
        standing.is_volume().then(|| Spot {
            shelf: spot.shelf.clone(),
            book: standing.id,
        })
    }

    /// Whether a volume is opened.
    pub fn is_unbound(&self) -> bool {
        self.unbound.is_some()
    }

    /// Gives a series shelves of its own, on which the books of the volume at
    /// this spot stand one by one. Those already opened stay so.
    pub fn open_volume(&mut self, volume: Spot) -> Task<Message> {
        let Some((_, run, standing)) = self.plan.find(&volume.shelf, volume.book) else {
            return Task::none();
        };
        let books = run.all[standing.ranks.clone()].iter().copied();
        let opened = self.unbound.take();
        let opened = opened.filter(|opened| opened.shelf == volume.shelf);
        let opened = opened.map(|opened| opened.books).unwrap_or_default();
        self.unbound = Some(Unbound {
            shelf: volume.shelf.clone(),
            books: opened.into_iter().chain(books).collect(),
        });
        self.set_focus(Some(volume))
    }

    /// Binds the volumes again.
    pub fn close_volume(&mut self) -> Task<Message> {
        self.unbound = None;
        let task = self.arrange();
        self.show_focus();
        task
    }

    // Moving.

    fn furthest(&self) -> f32 {
        (self.plan.height - self.room.0.height).max(0.0)
    }

    fn scroll_by(&mut self, distance: f32) {
        self.scroll = (self.scroll + distance).clamp(0.0, self.furthest());
    }

    pub fn glide_by(&mut self, distance: f32) {
        // Never further than the end, or coming back would wait.
        let to = (self.scroll + distance).clamp(0.0, self.furthest());
        let now = self.glide.push(to - self.scroll);
        self.scroll_by(now);
    }

    /// Moves by a screen, for the keys that do so.
    pub fn glide_screen(&mut self, down: bool) {
        let screen = (self.room.0.height - self.room.1).max(100.0) * 0.8;
        self.glide_by(if down { screen } else { -screen });
    }

    pub fn frame(&mut self, now: Instant) {
        let part = self.glide.frame(now);
        self.scroll_by(part);
        let plan = &self.plan;
        self.risen.retain(|(spot, fade)| {
            let is_out = fade.is_there() || fade.is_moving(now);
            // Its words go back among those of its row.
            if !is_out && let Some((row, ..)) = plan.find(&spot.shelf, spot.book) {
                row.words.clear();
            }
            is_out
        });
    }

    pub fn update(&mut self, message: Message, now: Instant) -> Task<Message> {
        match message {
            Message::Pointer(target) => {
                self.hover = target;
                self.raise(now);
                self.load_covers()
            }
            Message::Wheel(delta, over) => {
                let (x, y) = match delta {
                    ScrollDelta::Lines { x, y } => (x * NOTCH, y * NOTCH),
                    ScrollDelta::Pixels { x, y } => (x, y),
                };
                if x.abs() > y.abs() {
                    return match over {
                        Some(shelf) => self.move_run(&shelf, -x / NOTCH * BOOKS_A_NOTCH),
                        None => Task::none(),
                    };
                }
                match delta {
                    ScrollDelta::Lines { .. } => self.glide_by(-y),
                    ScrollDelta::Pixels { .. } => self.scroll_by(-y),
                }
                // The book under the pointer is not the same any more.
                self.hover = None;
                self.raise(now);
                Task::none()
            }
            Message::CoverLoaded(path, cover) => {
                self.covers.finish(path, cover);
                self.load_covers()
            }
            Message::Press(Target::More(shelf, forward)) => {
                let shown = self.plan.run(&shelf).map_or(1, |run| run.visible.len());
                let step = (shown as f32 - 1.0).max(1.0);
                self.move_run(&shelf, if forward { step } else { -step })
            }
            // Handled by the window: they open something.
            Message::Press(_) | Message::Menu(_) => Task::none(),
        }
    }

    /// Shows other books of a run that is too long for its place.
    fn move_run(&mut self, shelf: &Shelf, books: f32) -> Task<Message> {
        let Some(run) = self.plan.run(shelf) else {
            return Task::none();
        };
        // Nothing moves in a run that shows every book.
        if run.goes_on || run.visible.len() == run.all.len() {
            return Task::none();
        }
        let step = if books < 0.0 {
            books.floor()
        } else {
            books.ceil()
        } as isize;
        let start = run.visible.start.saturating_add_signed(step);
        self.starts.insert(shelf.clone(), start);
        // Otherwise the run would go back to it.
        if self.focus.as_ref().is_some_and(|spot| spot.shelf == *shelf) {
            self.focus = None;
        }
        let task = self.arrange();
        if let Some(run) = self.plan.run(shelf) {
            self.starts.insert(shelf.clone(), run.visible.start);
        }
        task
    }

    pub fn set_focus(&mut self, focus: Option<Spot>) -> Task<Message> {
        self.focus = focus;
        self.hover = None;
        let task = self.arrange();
        self.show_focus();
        self.raise(Instant::now());
        task
    }

    /// Scrolls until the book in focus and the name of its shelf show.
    fn show_focus(&mut self) {
        let Some(focus) = &self.focus else {
            return;
        };
        let Some((row, ..)) = self.plan.find(&focus.shelf, focus.book) else {
            return;
        };
        let (size, header) = self.room;
        let top = row.label_top - header;
        let bottom = row.base + plan::BOARD + plan::BOARD_SHADOW + 12.0 - size.height;
        // What is left of the last movement went somewhere else: letters typed
        // in a row would add up.
        let _ = self.glide.finish();
        if self.scroll > top {
            self.glide_by(top - self.scroll);
        } else if self.scroll < bottom {
            self.glide_by(bottom.min(top) - self.scroll);
        }
    }

    pub fn move_focus(&mut self, toward: Toward) -> Task<Message> {
        let Some(spot) = self.next_focus(toward) else {
            return Task::none();
        };
        self.set_focus(Some(spot))
    }

    fn next_focus(&self, toward: Toward) -> Option<Spot> {
        let first = || {
            let run = self.plan.rows.first()?.runs.first()?;
            Some(Spot {
                shelf: run.shelf.clone(),
                book: run.books.first()?.id,
            })
        };
        let Some(focus) = &self.focus else {
            return first();
        };
        let run = self.plan.run(&focus.shelf)?;
        let standing = self.plan.find(&focus.shelf, focus.book);
        // During a search, the arrows go over what was found.
        let stops: Vec<BookId> = run
            .all
            .iter()
            .copied()
            .filter(|id| self.matches.is_empty() || self.matches.contains(id))
            .collect();
        let at = |index: usize| {
            Some(Spot {
                shelf: focus.shelf.clone(),
                book: *stops.get(index)?,
            })
        };
        let index = stops.iter().position(|id| *id == focus.book);
        // A volume is passed over at once.
        let ranks = standing
            .filter(|(.., standing)| self.matches.is_empty() && standing.is_volume())
            .map(|(.., standing)| standing.ranks.clone());
        let (left, right) = match ranks {
            Some(ranks) => (Some(ranks.start), Some(ranks.end - 1)),
            None => (index, index),
        };
        match toward {
            Toward::Left => match left.and_then(|index| index.checked_sub(1)) {
                Some(index) => at(index),
                None => self.beside(&focus.shelf, false),
            },
            Toward::Right => match right.and_then(|index| at(index + 1)) {
                Some(spot) => Some(spot),
                None => self.beside(&focus.shelf, true),
            },
            Toward::Up | Toward::Down => {
                let down = toward == Toward::Down;
                let (shelf, book) = self.plan.across(&focus.shelf, focus.book, down)?;
                Some(Spot { shelf, book })
            }
            Toward::First => at(0),
            Toward::Last => at(stops.len().checked_sub(1)?),
            Toward::Top => first(),
            Toward::Bottom => {
                let run = self.plan.rows.last()?.runs.last()?;
                Some(Spot {
                    shelf: run.shelf.clone(),
                    book: *run.all.last()?,
                })
            }
        }
    }

    /// The end of the run next to this one, in the order of reading.
    fn beside(&self, shelf: &Shelf, after: bool) -> Option<Spot> {
        let runs: Vec<_> = self.plan.rows.iter().flat_map(|row| &row.runs).collect();
        let position = runs.iter().position(|run| run.shelf == *shelf)?;
        let run = if after {
            runs[position + 1..].iter().find(|run| run.shelf != *shelf)
        } else {
            runs[..position].last()
        }?;
        let book = if after {
            run.all.first()
        } else {
            run.all.last()
        };
        Some(Spot {
            shelf: run.shelf.clone(),
            book: *book?,
        })
    }

    // Books that rise from their row.

    /// The book to look at: under the pointer, or else in focus. A volume is
    /// named by its first book.
    fn raised(&self) -> Option<Spot> {
        let spot = match &self.hover {
            Some(Target::Book(spot)) => spot,
            _ => self.focus.as_ref()?,
        };
        Some(self.volume_at(spot).unwrap_or_else(|| spot.clone()))
    }

    fn raise(&mut self, now: Instant) {
        let raised = self.raised();
        let was = self
            .risen
            .iter()
            .find(|(_, fade)| fade.is_there())
            .map(|(spot, _)| spot.clone());
        if raised == was {
            return;
        }
        self.risen_since = raised.is_some().then_some(now);
        for (spot, fade) in &mut self.risen {
            fade.turn(raised.as_ref() == Some(spot), now);
        }
        if let Some(raised) = &raised
            && self.risen.iter().all(|(spot, _)| spot != raised)
        {
            let mut fade = Fade::new(false, RISE);
            fade.turn(true, now);
            self.risen.push((raised.clone(), fade));
        }
        // The words of the books that rise are drawn apart.
        for spot in raised.iter().chain(&was) {
            if let Some((row, ..)) = self.plan.find(&spot.shelf, spot.book) {
                row.words.clear();
            }
        }
    }

    /// How far a book is out of its row, from 0 to 1.
    fn risen(&self, spot: &Spot, now: Instant) -> f32 {
        self.risen
            .iter()
            .find(|(risen, _)| risen == spot)
            .map_or(0.0, |(_, fade)| fade.value(now))
    }

    /// Hides the card of a book, for a sheet that says more.
    pub fn hide_card(&mut self) {
        self.risen_since = None;
    }

    /// The book that shows its card, and how much of it.
    fn card(&self, now: Instant) -> Option<(Spot, f32)> {
        let spot = self.raised()?;
        let time = now.saturating_duration_since(self.risen_since?);
        // The keyboard stops where the user wants.
        let wait = if matches!(self.hover, Some(Target::Book(_))) {
            BEFORE_CARD
        } else {
            Duration::ZERO
        };
        if !colony_ui::effects_enabled() {
            return Some((spot, 1.0));
        }
        let shown = time.checked_sub(wait)?.as_secs_f32() / RISE.as_secs_f32();
        (shown > 0.0).then_some((spot, shown.min(1.0)))
    }

    // Covers.

    /// Asks for the covers that show, and those of the book to look at.
    fn load_covers(&mut self) -> Task<Message> {
        let facing = self
            .plan
            .rows
            .iter()
            .flat_map(|row| &row.runs)
            .flat_map(|run| &run.books)
            .filter(|standing| standing.facing)
            .map(|standing| standing.id);
        let wanted: Vec<PathBuf> = self
            .raised()
            .map(|spot| spot.book)
            .into_iter()
            .chain(facing)
            .filter_map(|id| {
                let (series, index) = self.library.find(id)?;
                series.books[index].cover.clone()
            })
            .collect();
        self.covers.load(wanted)
    }

    pub fn cover(&self, path: &Path) -> Option<&iced::advanced::image::Handle> {
        self.covers.get(path)
    }

    /// What is at a point of the window.
    fn target_at(&self, point: Point) -> Option<Target> {
        let (size, header) = self.room;
        if point.y < header - HEADER_EDGE || point.y > size.height {
            return None;
        }
        let point = Point::new(point.x, point.y + self.scroll);
        let mut links = self.plan.foot.iter().filter(|item| item.is_link());
        if let Some(link) = links.find(|link| link.bounds.expand(3.0).contains(point)) {
            return Some(Target::Foot(link.kind));
        }
        let row = self
            .plan
            .rows
            .iter()
            .find(|row| point.y < row.base + plan::BOARD + plan::BOARD_SHADOW)?;
        let gap = plan::BOARD_MARGIN;
        for run in &row.runs {
            // The space between two spines belongs to the one on its left, so
            // that the card does not blink.
            let book = run.books.iter().find(|standing| {
                let mut bounds = standing.bounds.expand(1.0);
                bounds.y -= draw::RISE_BY;
                bounds.height += draw::RISE_BY;
                bounds.contains(point)
            });
            if let Some(standing) = book {
                return Some(Target::Book(Spot {
                    shelf: run.shelf.clone(),
                    book: standing.id,
                }));
            }
            let label = draw::label_bounds(row, run, self.plan.unit);
            if run.shelf != Shelf::Reading && self.opened.is_none() && label.contains(point) {
                return Some(Target::Name(run.shelf.clone()));
            }
            for (forward, bounds) in draw::arrows(row, run, gap) {
                if bounds.contains(point) {
                    return Some(Target::More(run.shelf.clone(), forward));
                }
            }
        }
        None
    }

    /// The run under a point, for the wheel.
    fn shelf_at(&self, point: Point) -> Option<Shelf> {
        let y = point.y + self.scroll;
        let row = self
            .plan
            .rows
            .iter()
            .find(|row| (row.label_top..row.base).contains(&y))?;
        row.runs
            .iter()
            .find(|run| (run.x..run.x + run.width).contains(&point.x))
            .map(|run| run.shelf.clone())
    }
}
