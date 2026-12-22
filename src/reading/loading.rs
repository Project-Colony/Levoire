//! Opening the book, the chapters around it and their pages.

use super::{
    Chapter, Desk, Message, Neighbour, Open, Reader, Stage, open_file, save_place, set_view,
};
use crate::archive::BookError;
use crate::i18n::t;
use crate::library::{Book, BookId, Command, Library};
use crate::reader::{
    self, Chapters, Crossed, Direction, Mode, OpenBook, Pages, Position, Reading, Which,
};
use iced::{Size, Task};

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
        let start = self.book.progress.start();
        let position = book.find(start.position, start.checksum);
        let guessed = self.choice.mode.is_none();
        let task = if guessed {
            self.choice.mode = Some(book.mode);
            self.keep_choice(desk);
            if self.is_whole() {
                self.say(t(match book.mode {
                    Mode::Strip => "reading_as_strip",
                    Mode::Page => "reading_as_pages",
                }));
            }
            Task::none()
        } else {
            Task::none()
        };
        let (chapter, reading, sizes) = self.start_chapter(self.book.clone(), &book, position);
        self.stage = Stage::Open(Box::new(Open {
            chapters: Chapters::new(reading),
            current: chapter,
            before: Neighbour::Unknown,
            after: Neighbour::Unknown,
            pages: Pages::default(),
        }));
        (desk.send)(Command::ListBookmarks(self.book.id));
        Task::batch([task, sizes, self.load()])
    }

    pub(super) fn start_chapter(
        &self,
        book: Book,
        opened: &OpenBook,
        position: Position,
    ) -> (Chapter, Reading, Task<Message>) {
        let archive = opened.archive.clone();
        let mode = self.choice.mode.unwrap_or(opened.mode);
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
        let (sizes, handle) = Task::run(
            reader::page_sizes(archive.clone(), position.page),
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
        let mode = self.choice.mode;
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
            *neighbour = Neighbour::Opening(book.id);
            open_file(book, mode, move |id, opened| {
                Message::NeighbourOpened(which, id, opened)
            })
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
        library: &Library,
    ) -> Task<Message> {
        let Some((series, index)) = library.find(id) else {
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
            self.start_chapter(book, &opened, position)
        });
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let neighbour = match which {
            Which::Before => &mut open.before,
            _ => &mut open.after,
        };
        // Another chapter can be the current one since.
        if !matches!(neighbour, Neighbour::Opening(expected) if *expected == id) {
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
        (desk.send)(Command::ListBookmarks(self.book.id));
    }
}
