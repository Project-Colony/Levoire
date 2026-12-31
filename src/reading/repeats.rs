//! The pages that come back in the chapters of a series, such as the notice of a
//! team: offered once at the end of a chapter, then skipped or left alone.

use super::{Action, Chapter, Desk, Message, Reader, Stage};
use crate::archive::Archive;
use crate::i18n::t;
use crate::library::{BookId, Command, Library, Repeat, Repeats, Skipped};
use crate::picture;
use crate::reader::{Chapters, Which};
use iced::Task;
use iced::advanced::image::Handle;
use image::codecs::jpeg::JpegEncoder;
use std::path::PathBuf;

/// The width of the picture that is kept to recognise a page.
const WIDTH: u32 = 160;
/// Of a long page, the start is enough.
const HIGHEST: u32 = 240;
/// How many pages are looked at to find one to offer. Most of the time it is the
/// first.
const TRIES: usize = 12;
/// The offer leaves when the reader is this far from the end, in screens.
const STAYS: f64 = 1.0;

/// A page to skip or not.
pub struct Proposal {
    pub repeat: Repeat,
    pub picture: Handle,
    /// The same as a JPEG, to keep it.
    jpeg: Vec<u8>,
    book: BookId,
}

/// A small picture of a page, as pixels and as a JPEG.
type Small = (Handle, Vec<u8>);

/// What looking at the pages that come back gives.
#[derive(Debug, Clone, Default)]
pub struct Search {
    /// Those of one colour, or that cannot be read: there is nothing to offer.
    left_out: Vec<Repeat>,
    found: Option<(Repeat, Small)>,
}

fn key(repeat: &Repeat) -> (u32, u64) {
    (repeat.checksum, repeat.size)
}

impl Reader {
    /// Asks which pages of a book the others of its series have.
    pub(super) fn look_for_repeats(&self, book: BookId, desk: &Desk<'_>) {
        if let Some((series, _)) = desk.library.find(book)
            && !series.is_alone()
        {
            (desk.send)(Command::LookForRepeats {
                book,
                among: series.books.iter().map(|book| book.id).collect(),
                folder: series.folder.clone(),
            });
        }
    }

    /// Asks again for every open chapter, after a choice.
    pub(super) fn look_again(&self, desk: &Desk<'_>) {
        if let Stage::Open(open) = &self.stage {
            for which in [Which::Current, Which::Before, Which::After] {
                let chapter = open.chapter(which);
                if let Some(chapter) = chapter.filter(|open| open.archive.pdf().is_none()) {
                    self.look_for_repeats(chapter.book.id, desk);
                }
            }
        }
    }

    pub fn set_repeats(&mut self, book: BookId, repeats: Repeats) -> Task<Message> {
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        for which in [Which::Current, Which::Before, Which::After] {
            if let Some(chapter) = open.chapter_mut(which)
                && chapter.book.id == book
            {
                chapter.repeats = repeats.clone();
                let skips = chapter_skips(chapter);
                skip(&mut open.chapters, which, &skips);
            }
        }
        self.load()
    }

    /// Shows a skipped page until the chapter is closed.
    pub(super) fn reveal(&mut self, which: Which, page: usize) -> Task<Message> {
        let Stage::Open(open) = &mut self.stage else {
            return Task::none();
        };
        let Some(chapter) = open.chapter_mut(which) else {
            return Task::none();
        };
        chapter.revealed.push(page);
        let skips = chapter_skips(chapter);
        skip(&mut open.chapters, which, &skips);
        if which == Which::Current && open.chapters.current().mode() == crate::reader::Mode::Page {
            open.chapters
                .go_to(crate::reader::Position { page, offset: 0.0 });
        }
        self.load()
    }

    /// At the end of a chapter, offers to skip one of its pages, once.
    pub(super) fn propose(&mut self) -> Task<Message> {
        let Stage::Open(open) = &self.stage else {
            return Task::none();
        };
        let reading = open.chapters.current();
        if let Some(proposal) = &self.proposal
            && if proposal.book == open.current.book.id {
                reading.screens_left() > STAYS
            } else {
                reading.screens_read() > STAYS
            }
        {
            self.proposal = None;
        }
        // Someone who only looks at the end from the next chapter is not asked.
        let is_over = reading.is_at_end() && !reading.is_seen_from_the_end();
        if self.is_secret || self.proposal.is_some() || !is_over {
            return Task::none();
        }
        let found = open.current.repeats.found.iter().copied();
        let found = found.filter(|repeat| !self.proposed.contains(&key(repeat)));
        let found: Vec<Repeat> = found.take(TRIES).collect();
        // One for each chapter: a second one would ask twice in a row.
        if found.is_empty() || open.current.has_proposed {
            return Task::none();
        }
        let (book, archive) = (open.current.book.id, open.current.archive.clone());
        if let Stage::Open(open) = &mut self.stage {
            open.current.has_proposed = true;
        }
        Task::perform(search(archive, found), move |search| {
            Message::Proposed(book, search)
        })
    }

    pub(super) fn proposed(&mut self, book: BookId, search: Search) {
        self.proposed.extend(search.left_out.iter().map(key));
        let is_open = matches!(&self.stage, Stage::Open(open)
        if [Which::Current, Which::Before].into_iter().any(|which| {
            open.chapter(which).is_some_and(|chapter| chapter.book.id == book)
        }));
        if let Some((repeat, (picture, jpeg))) = search.found.filter(|_| is_open) {
            self.proposed.push(key(&repeat));
            self.proposal = Some(Proposal {
                repeat,
                picture,
                jpeg,
                book,
            });
        }
    }

    pub(super) fn decide(&mut self, skips: bool, desk: &Desk<'_>) {
        let Some(proposal) = self.proposal.take() else {
            return;
        };
        let Some((series, _)) = desk.library.find(proposal.book) else {
            return;
        };
        let folder = series.folder.clone();
        let page = Skipped {
            checksum: proposal.repeat.checksum,
            size: proposal.repeat.size,
            picture: proposal.jpeg,
        };
        (desk.send)(Command::DecideRepeat {
            folder: folder.clone(),
            page: page.clone(),
            skips,
        });
        self.look_again(desk);
        if skips {
            let back = Action::ShowRepeat(folder, page);
            let text = t("repeat_skipped").to_string();
            self.say(text, Some(("undo", back)), desk.now);
        }
    }

    /// Shows a page again in the whole series. It is not offered any more.
    pub(super) fn show_repeat(&mut self, folder: PathBuf, page: Skipped, desk: &Desk<'_>) {
        (desk.send)(Command::DecideRepeat {
            folder,
            page,
            skips: false,
        });
        self.look_again(desk);
        self.say(t("sheet_shown_again").to_string(), None, desk.now);
    }

    /// Makes what is on the screen the cover of the series.
    pub(super) fn choose_cover(&mut self, desk: &Desk<'_>) {
        if self.is_secret {
            self.say(t("secret_no_cover").to_string(), None, desk.now);
            return;
        }
        let Stage::Open(open) = &self.stage else {
            return;
        };
        let reading = open.chapters.current();
        let position = reading.position();
        let is_strip = reading.mode() == crate::reader::Mode::Strip;
        let folder = folder_of(desk.library, &open.current);
        (desk.send)(Command::ChooseCover {
            folder,
            book: open.current.book.path.clone(),
            page: position.page,
            from: is_strip.then_some(position.offset),
        });
        let words = if self.is_alone(desk.library) {
            "cover_chosen_alone"
        } else {
            "cover_chosen"
        };
        self.say(t(words).to_string(), None, desk.now);
    }
}

fn folder_of(library: &Library, chapter: &Chapter) -> PathBuf {
    let series = library.find(chapter.book.id).map(|(series, _)| series);
    series.map_or_else(|| chapter.book.path.clone(), |series| series.folder.clone())
}

/// The pages of a chapter to leave out, without those shown again.
fn chapter_skips(chapter: &Chapter) -> Vec<usize> {
    let skipped = chapter.repeats.skipped.iter().copied();
    skipped
        .filter(|page| !chapter.revealed.contains(page))
        .collect()
}

fn skip(chapters: &mut Chapters, which: Which, pages: &[usize]) {
    chapters.update(which, |reading| reading.set_skipped(pages));
}

/// The first of these pages that has something to see.
async fn search(archive: Archive, pages: Vec<Repeat>) -> Search {
    let look = move || {
        let mut search = Search::default();
        for repeat in pages {
            if let Some(small) = small(&archive, repeat.page) {
                search.found = Some((repeat, small));
                break;
            }
            search.left_out.push(repeat);
        }
        search
    };
    tokio::task::spawn_blocking(look).await.unwrap_or_default()
}

/// `None` for a page of one colour: a strip cut every so many pixels has some,
/// and nobody wants to be asked about them.
fn small(archive: &Archive, page: usize) -> Option<Small> {
    let bytes = archive.page(page).ok()?;
    let size = picture::size(&bytes).ok()?;
    let width = WIDTH.min(size.width);
    let start = |height: u32| 0..height.min(HIGHEST);
    let page = picture::show(&bytes, width, size.height, start).ok()?;
    if page.is_of_one_colour() {
        return None;
    }
    let (width, height) = page.pixels.dimensions();
    let mut jpeg = Vec::new();
    let rgb = image::DynamicImage::from(page.pixels.clone()).into_rgb8();
    JpegEncoder::new_with_quality(&mut jpeg, 80)
        .encode_image(&rgb)
        .ok()?;
    let picture = Handle::from_rgba(width, height, page.pixels.into_raw());
    Some((picture, jpeg))
}
