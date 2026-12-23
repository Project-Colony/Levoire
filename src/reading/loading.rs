//! Opening the book, the chapters around it and their pages.

use super::{
    Action, Chapter, Desk, Message, Neighbour, Open, Reader, Stage, Word, open_file, save_place,
    set_view,
};
use crate::archive::BookError;
use crate::i18n::{t, t_with};
use crate::library::{Book, BookId, Command, Library};
use crate::reader::{
    self, Chapters, Crossed, Direction, Mode, OpenBook, Pages, Position, Reading, Which,
};
use crate::wording;
use iced::time::Instant;
use iced::{Size, Task};
use std::sync::mpsc;

/// The next chapter is opened when this many screens are left.
const NEXT_CHAPTER: f64 = 3.0;

impl Reader {
    pub(super) fn load(&mut self) -> Task<Message> {
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        if !self.settled || self.size == Size::ZERO {
            return Task::none();
        }
        let wanted = open.chapters.wanted();
        let wanted = wanted.into_iter().filter_map(|(which, page)| {
            let chapter = match which {
                Which::Current => Some(&open.current),
                Which::Before => open.before.chapter(),
                Which::After => open.after.chapter(),
            };
            Some((&chapter?.archive, page))
        });
        let jobs = open.pages.load(wanted);
        Task::batch(
            jobs.into_iter()
                .map(|job| Task::perform(job.run(), Message::Decoded)),
        )
    }

    pub(super) fn opened(&mut self, book: OpenBook, desk: &Desk<'_>) -> Task<Message> {
        let Stage::Opening { at, left, .. } = self.stage else {
            return Task::none();
        };
        let position = book.find(at);
        self.guess = Some(book.mode);
        let (chapter, mut reading, sizes) =
            self.start_chapter(self.book.clone(), &book, position, desk);
        let progress = &self.book.progress;
        if progress.is_under_way() && at == progress.start() {
            let was = progress.moved_from.unwrap_or(at.position.page);
            self.moved = (was != position.page).then_some((was, position.page));
            self.beyond = book.ends_before(at).then_some((at, progress.share));
        }
        if let Some(left) = left.filter(|left| *left != position) {
            reading.came_from(left);
            let page = (left.page + 1).to_string();
            let text = t_with("reading_place_left", &[("page", &page)]);
            self.say(text, Some(("reading_return", Action::Return)), desk.now);
        } else if self.is_whole() && self.is_new && self.choice.mode.is_none() {
            self.present(book.mode, desk);
        }
        if self.is_whole() {
            self.say_what_moved(desk.now);
        }
        self.stage = Stage::Open(Box::new(Open {
            chapters: Chapters::new(reading),
            current: chapter,
            before: Neighbour::Unknown,
            after: Neighbour::Unknown,
            pages: Pages::default(),
        }));
        if self.is_whole() {
            self.say_what_is_missing(desk.now);
        }
        (desk.send)(Command::ListBookmarks(self.book.id));
        Task::batch([sizes, self.load()])
    }

    /// Says how a book is shown, the first time one of its series is opened, and
    /// how to leave it the first time of all.
    fn present(&mut self, mode: Mode, desk: &Desk<'_>) {
        let was_opened = |book: &Book| book.id != self.book.id && book.progress.opened.is_some();
        let series = self.series(desk.library);
        if series.is_some_and(|series| series.books.iter().any(was_opened)) {
            return;
        }
        let mut books = desk.library.series.iter().flat_map(|series| &series.books);
        let is_first = !books.any(was_opened);
        let (text, other) = match mode {
            Mode::Strip => ("reading_as_strip", "reading_show_pages"),
            Mode::Page => ("reading_as_pages", "reading_show_strip"),
        };
        let mut text = t(text).to_string();
        if is_first {
            text.push('\n');
            text.push_str(t("reading_how_to_leave"));
        }
        self.say(text, Some((other, Action::ToggleMode)), desk.now);
    }

    /// The file changed since the last time, and the page has another number, or
    /// is not there.
    pub(super) fn say_what_moved(&mut self, now: Instant) {
        if let Some((was, is)) = self.moved.take() {
            let page = |page: usize| (page + 1).to_string();
            let text = if self.beyond.is_some() {
                t_with("reading_beyond", &[("was", &page(was))])
            } else {
                t_with("reading_moved", &[("was", &page(was)), ("is", &page(is))])
            };
            self.say(text, None, now);
        }
    }

    /// The file is damaged, and what can be read of it is not the whole book.
    pub(super) fn say_what_is_missing(&mut self, now: Instant) {
        let Stage::Open(open) = &self.stage else {
            return;
        };
        if !open.current.archive.is_partial() {
            return;
        }
        let text = wording::damage(open.current.archive.page_count());
        // What is said already stays under it, with its button.
        let said = self.word.take();
        self.word = Some(Word {
            text: match &said {
                Some(said) => format!("{text}\n{}", said.text),
                None => text,
            },
            button: said.and_then(|said| said.button),
            is_long: true,
            since: now,
        });
    }

    pub(super) fn start_chapter(
        &self,
        book: Book,
        opened: &OpenBook,
        position: Position,
        desk: &Desk<'_>,
    ) -> (Chapter, Reading, Task<Message>) {
        let archive = opened.archive.clone();
        let mode = self.mode().unwrap_or(opened.mode);
        let direction = self
            .choice
            .direction
            .or(opened.direction)
            .unwrap_or(Direction::LeftToRight);
        let mut reading = Reading::new(archive.page_count(), mode, direction, position);
        if let Some(fit) = self.choice.fit {
            reading.set_fit(fit);
        }
        let zoom = self.choice.strip_zoom.filter(|_| self.inset == 0.0);
        set_view(&mut reading, self.view_size(), self.scale, zoom);

        let id = archive.id();
        let (to, known) = mpsc::channel();
        (desk.send)(Command::TellSizes { book: book.id, to });
        let (sizes, handle) = Task::run(
            reader::page_sizes(archive.clone(), position.page, known),
            move |sizes| Message::Sizes(id, sizes),
        )
        .abortable();
        let chapter = Chapter {
            book,
            archive,
            parts: opened.parts.clone(),
            _sizes: handle.abort_on_drop(),
        };
        (chapter, reading, sizes)
    }

    /// Opens the chapters around when the reader comes near them.
    pub(super) fn open_neighbours(&mut self, library: &Library) -> Task<Message> {
        if !self.is_whole() {
            return Task::none();
        }
        let mode = self.mode();
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let reading = open.chapters.current();
        if reading.mode() == Mode::Page {
            return Task::none();
        }
        let near_end = reading.screens_left() < NEXT_CHAPTER;
        let near_start = reading.position().page == 0;
        let id = open.current.book.id;
        let open_one = |which, neighbour: &mut Neighbour, book: Option<&Book>| {
            if !matches!(neighbour, Neighbour::Unknown) {
                return Task::none();
            }
            let Some(book) = book else {
                *neighbour = Neighbour::None;
                return Task::none();
            };
            let (task, file) = open_file(book, mode, move |id, opened| {
                Message::NeighbourOpened(which, id, opened)
            });
            *neighbour = Neighbour::Opening {
                book: book.id,
                _file: file,
            };
            task
        };
        let mut tasks = Vec::new();
        if near_end {
            let next = library.around(id, true).0;
            tasks.push(open_one(Which::After, &mut open.after, next));
        }
        if near_start {
            let previous = library.around(id, false).0;
            tasks.push(open_one(Which::Before, &mut open.before, previous));
        }
        Task::batch(tasks)
    }

    pub(super) fn neighbour_opened(
        &mut self,
        which: Which,
        id: BookId,
        opened: Result<OpenBook, BookError>,
        desk: &Desk<'_>,
    ) -> Task<Message> {
        let Some((series, index)) = desk.library.find(id) else {
            return Task::none();
        };
        let book = series.books[index].clone();
        let started = opened.map(|opened| {
            let position = match which {
                Which::Before => Position {
                    page: opened.archive.page_count().saturating_sub(1),
                    offset: 1.0,
                },
                _ => Position::default(),
            };
            self.start_chapter(book, &opened, position, desk)
        });
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let neighbour = match which {
            Which::Before => &mut open.before,
            _ => &mut open.after,
        };
        // Another chapter can be the current one since.
        if !matches!(neighbour, Neighbour::Opening { book, .. } if *book == id) {
            return Task::none();
        }
        match started {
            Ok((chapter, reading, sizes)) => {
                *neighbour = Neighbour::Open(Box::new(chapter));
                open.chapters.set_neighbour(which, reading);
                Task::batch([sizes, self.load()])
            }
            Err(error) => {
                tracing::warn!("the chapter around cannot be opened: {error:?}");
                *neighbour = Neighbour::None;
                Task::none()
            }
        }
    }

    /// The reader scrolled into another chapter: it is the current one now.
    pub(super) fn crossed(&mut self, crossed: Crossed, desk: &Desk<'_>) {
        let Stage::Open(open) = &mut self.stage else {
            return;
        };
        let (came_from, entered) = match crossed {
            Crossed::Next => (Which::Before, &mut open.after),
            Crossed::Previous => (Which::After, &mut open.before),
        };
        let Neighbour::Open(chapter) = std::mem::replace(entered, Neighbour::Unknown) else {
            return;
        };
        let left = std::mem::replace(&mut open.current, *chapter);
        if let Some(reading) = open.chapters.get(came_from) {
            save_place(&left, reading, desk);
        }
        let left = Neighbour::Open(Box::new(left));
        match crossed {
            Crossed::Next => open.before = left,
            Crossed::Previous => open.after = left,
        }
        self.book = open.current.book.clone();
        self.bookmarks.clear();
        self.noting = false;
        if crossed == Crossed::Next {
            self.say_what_is_missing(desk.now);
        }
        (desk.send)(Command::ListBookmarks(self.book.id));
    }
}
