//! Opening a book and learning the size of its pages, off the window's thread.

use super::{Direction, Mode, Position};
use crate::archive::{self, Archive, BookError, ComicInfo};
use crate::epub::Novel;
use crate::library::{KnownSizes, Place};
use crate::picture::{self, PageError, PageSize};
use iced::futures::Stream;
use iced::futures::channel::mpsc;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::Duration;

/// How many pages are looked at to choose the mode.
const SAMPLED_PAGES: usize = 12;
/// How many places where one page follows another are looked at when the shapes
/// do not tell. Each means decoding two pages.
const SAMPLED_SEAMS: usize = 6;
/// Sizes are sent in groups: each one makes the window lay the pages out
/// again. The first is small, to draw the first screen at once.
const FIRST_GROUP: usize = 4;
const GROUP: usize = 64;
/// How long the library has to tell the sizes it knows, before the file is read
/// for them.
const KNOWN_SOON: Duration = Duration::from_millis(200);
/// The proportion, height over width, from which a page is part of a strip. A
/// printed page is around 1.5.
const LONG_PAGE: f64 = 1.9;
/// How far apart, on average, the pixels on both sides of a cut can be. The
/// two rows were next to each other in the drawing.
const SAME_DRAWING: f64 = 16.0;

/// A part of a volume, or a line of the contents of a document.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub position: Position,
    pub name: String,
    /// 0, or more for a part of the one before.
    pub level: u8,
}

/// A book ready to be read.
#[derive(Debug, Clone)]
pub struct OpenBook {
    pub archive: Archive,
    /// The mode that was given, or the one the pages suggest.
    pub mode: Mode,
    /// What `ComicInfo.xml` says, if it does.
    pub direction: Option<Direction>,
    pub parts: Vec<Part>,
}

impl OpenBook {
    /// Brings back a saved place. The file can have been replaced by another
    /// version that nobody looked at yet: the page is found by its contents.
    pub fn find(&self, saved: &Place) -> Position {
        let position = saved.position;
        let last = self.archive.page_count() - 1;
        let page = saved
            .checksum
            .and_then(|checksum| self.archive.find_page(checksum, saved.size, position.page));
        Position {
            page: page.unwrap_or(position.page.min(last)),
            ..position
        }
    }

    /// Whether the file ends before a saved place, whose page is nowhere in it.
    pub fn ends_before(&self, saved: &Place) -> bool {
        let page = self.find(saved).page;
        let is_same = saved.checksum.is_some() && self.archive.page_mark(page).0 == saved.checksum;
        saved.position.page >= self.archive.page_count() && !is_same
    }
}

/// What a file turns out to be.
#[derive(Debug, Clone)]
pub enum Opened {
    Pictures(OpenBook),
    Text(Arc<Novel>),
}

/// Does some long work away from the window. The work can ask whether somebody
/// still waits for it: nobody does once this future is dropped. `None` when it
/// failed.
pub async fn aside<T: Send + 'static>(
    work: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static,
) -> Option<T> {
    let left = Arc::new(AtomicBool::new(false));
    let _leaving = Leaving(left.clone());
    let work = tokio::task::spawn_blocking(move || work(&|| !left.load(Ordering::Relaxed)));
    work.await.ok()
}

/// Set when nobody waits any more.
struct Leaving(Arc<AtomicBool>);

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Opens a book and reads its description. `mode` is the one chosen or guessed
/// before for this series. Without it, the pages are looked at, which takes a
/// moment longer. `password` is empty until it is asked for. Dropping the future
/// stops the unpacking of an archive.
pub async fn open(
    path: PathBuf,
    mode: Option<Mode>,
    password: String,
) -> Result<Opened, BookError> {
    let opened = aside(move |is_wanted| {
        let archive = match archive::open(&path, Some(&password), is_wanted)? {
            archive::Opened::Pictures(archive) => archive,
            archive::Opened::Text(novel) => return Ok(Opened::Text(Arc::from(novel))),
        };
        let info = archive.info();
        let mode = mode.unwrap_or_else(|| match info.direction {
            // Only a manga is read from right to left.
            Some(Direction::RightToLeft) => Mode::Page,
            _ if archive.pdf().is_some() => guess_for_document(&archive),
            _ => guess_mode(&archive),
        });
        Ok(Opened::Pictures(OpenBook {
            parts: parts(&archive, &info),
            direction: info.direction,
            mode,
            archive,
        }))
    });
    opened.await.unwrap_or(Err(BookError::Damaged))
}

/// The contents of a document, or the parts of a volume.
fn parts(archive: &Archive, info: &ComicInfo) -> Vec<Part> {
    if let Some(pdf) = archive.pdf() {
        let entries = pdf.contents().iter();
        let entries = entries.filter(|entry| entry.page < archive.page_count());
        return entries
            .map(|entry| Part {
                position: Position {
                    page: entry.page,
                    offset: entry.offset,
                },
                name: entry.name.clone(),
                level: entry.level,
            })
            .collect();
    }
    let parts = archive.parts(info).into_iter();
    parts
        .map(|(page, name)| Part {
            position: Position { page, offset: 0.0 },
            name,
            level: 0,
        })
        .collect()
}

/// The size of some pages of a book.
#[derive(Debug, Clone)]
pub struct PageSizes {
    pub sizes: Vec<(usize, Result<PageSize, PageError>)>,
    /// They come from the file, and were not known before.
    pub are_new: bool,
}

/// The size of every page, in groups, starting with the page `first` where the
/// reader is. Those that `known` gives are not read again. The reading of the
/// file stops when the stream is dropped.
pub fn page_sizes(
    archive: Archive,
    first: usize,
    known: Receiver<KnownSizes>,
) -> impl Stream<Item = PageSizes> {
    let (sender, receiver) = mpsc::unbounded();
    thread::spawn(move || {
        let count = archive.page_count();
        if archive.pdf().is_some() {
            // They came with the file.
            let sizes = (0..count).map(|page| (page, archive.page_size(page)));
            let _ = sender.unbounded_send(PageSizes {
                sizes: sizes.collect(),
                are_new: false,
            });
            return;
        }
        let known = known.recv_timeout(KNOWN_SOON).unwrap_or_default();
        let is_known = |page: usize| {
            let (bytes, size) = known.get(page)?;
            // It can be the table of the file as it was before.
            size.filter(|_| known.len() == count && archive.page_mark(page).1 == *bytes)
        };
        let sizes: Vec<_> = (0..count)
            .filter_map(|page| Some((page, Ok(is_known(page)?))))
            .collect();
        let are_new = false;
        if !sizes.is_empty() && sender.unbounded_send(PageSizes { sizes, are_new }).is_err() {
            return;
        }

        let first = first.min(count);
        let pages = (first..count).chain(0..first);
        let pages: Vec<usize> = pages.filter(|page| is_known(*page).is_none()).collect();
        let (start, rest) = pages.split_at(FIRST_GROUP.min(pages.len()));
        for group in [start].into_iter().chain(rest.chunks(GROUP)) {
            let sizes = group.iter().map(|page| (*page, archive.page_size(*page)));
            let sizes = PageSizes {
                sizes: sizes.collect(),
                are_new: true,
            };
            if !group.is_empty() && sender.unbounded_send(sizes).is_err() {
                return;
            }
        }
    });
    receiver
}

/// Text goes on from a page to the next. The pages of a presentation are wider
/// than long, and each is made to be seen whole.
fn guess_for_document(archive: &Archive) -> Mode {
    let pages = 0..archive.page_count();
    let count = pages.len();
    let sizes = pages.filter_map(|page| archive.page_size(page).ok());
    let wide = sizes.filter(|size| size.width > size.height).count();
    if wide * 2 > count {
        Mode::Page
    } else {
        Mode::Strip
    }
}

/// Whether the pages are the pieces of a long strip. A manhwa is cut into
/// pictures that are very long, or that have one width and all sorts of
/// heights. When the shapes could be those of a printed book, the cuts decide:
/// a drawing that goes on from one picture to the next was a strip. A cut in an
/// empty space says nothing, and half of the others have to agree: two drawings
/// of a printed book can look alike once.
fn guess_mode(archive: &Archive) -> Mode {
    // The first and last pages are often a cover and credits.
    let count = archive.page_count();
    let pages = if count > 4 { 1..count - 1 } else { 0..count };
    let step = pages.len().div_ceil(SAMPLED_PAGES).max(1);
    let sizes: Vec<PageSize> = pages
        .clone()
        .step_by(step)
        .filter_map(|page| archive.page_size(page).ok())
        // A double page says nothing.
        .filter(|size| size.height > size.width || count == 1)
        .collect();
    if let Some(mode) = guess_from_shapes(&sizes) {
        return mode;
    }

    let seams = pages.len().saturating_sub(1);
    let step = seams.div_ceil(SAMPLED_SEAMS).max(1);
    let found: Vec<Option<bool>> = thread::scope(|scope| {
        let seams: Vec<_> = pages
            .take(seams)
            .step_by(step)
            .map(|page| scope.spawn(move || goes_on(archive, page)))
            .collect();
        let found = seams.into_iter().map(|seam| seam.join().ok().flatten());
        found.collect()
    });
    let (cut, apart): (Vec<bool>, Vec<bool>) = found.into_iter().flatten().partition(|cut| *cut);
    if !cut.is_empty() && cut.len() >= apart.len() {
        Mode::Strip
    } else {
        Mode::Page
    }
}

/// `None` when the shapes do not settle it.
fn guess_from_shapes(sizes: &[PageSize]) -> Option<Mode> {
    let ratio = |size: &PageSize| f64::from(size.height) / f64::from(size.width);
    let mut ratios: Vec<f64> = sizes.iter().map(ratio).collect();
    ratios.sort_by(f64::total_cmp);
    if *ratios.get(ratios.len() / 2)? >= LONG_PAGE {
        return Some(Mode::Strip);
    }
    let widths = || sizes.iter().map(|size| f64::from(size.width));
    let one_width = widths().fold(0.0, f64::max) <= widths().fold(f64::MAX, f64::min) * 1.02;
    let uneven = ratios[ratios.len() - 1] >= ratios[0] * 1.5;
    (sizes.len() >= 4 && one_width && uneven).then_some(Mode::Strip)
}

/// Whether the drawing of a page continues on the next one. `None` when nothing
/// is drawn on one side of the cut.
fn goes_on(archive: &Archive, page: usize) -> Option<bool> {
    let edges = |page| picture::edges(&archive.page(page).ok()?).ok();
    let ((_, last), (first, _)) = (edges(page)?, edges(page + 1)?);
    is_same_drawing(&last, &first)
}

/// The same for the last row of a page and the first one of the next.
fn is_same_drawing(last: &[u8], first: &[u8]) -> Option<bool> {
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let spread = |row: &[u8]| {
        let row: Vec<f64> = row.iter().copied().map(f64::from).collect();
        let mean_of_row = mean(&row);
        let squares: Vec<f64> = row
            .iter()
            .map(|grey| (grey - mean_of_row).powi(2))
            .collect();
        mean(&squares).sqrt()
    };
    // Two blank margins are alike too, and prove nothing.
    let drawn = spread(last).min(spread(first));
    if drawn <= SAME_DRAWING {
        return None;
    }
    if last.len() != first.len() {
        return Some(false);
    }
    let pairs = last.iter().zip(first);
    let apart: Vec<f64> = pairs
        .map(|(last, first)| f64::from(last.abs_diff(*first)))
        .collect();
    Some(mean(&apart) < SAME_DRAWING && mean(&apart) < drawn / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::Cbz;
    use crate::picture::tests::page;
    use iced::futures::StreamExt;
    use iced::futures::executor::block_on;
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use std::io::Cursor;

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn comic(
        future: impl Future<Output = Result<Opened, BookError>>,
    ) -> Result<OpenBook, BookError> {
        run(future).map(|opened| match opened {
            Opened::Pictures(book) => book,
            Opened::Text(_) => panic!("a comic"),
        })
    }

    fn guess(sizes: &[(u32, u32)]) -> Option<Mode> {
        let sizes: Vec<_> = sizes
            .iter()
            .map(|(width, height)| PageSize {
                width: *width,
                height: *height,
            })
            .collect();
        guess_from_shapes(&sizes)
    }

    #[test]
    fn the_shape_of_the_pages_can_give_the_mode() {
        assert_eq!(guess(&[(800, 12_000)]), Some(Mode::Strip));
        assert_eq!(guess(&[(720, 1_600); 6]), Some(Mode::Strip));
        assert_eq!(
            guess(&[(800, 1_200), (800, 840), (800, 1_280), (800, 900)]),
            Some(Mode::Strip),
            "one width, uneven heights"
        );

        assert_eq!(guess(&[(1_000, 1_500); 6]), None);
        // Two manga that Kavita took for webtoons.
        assert_eq!(guess(&[(650, 924), (672, 1_009)]), None);
        assert_eq!(guess(&[]), None);
    }

    /// Pieces of 200 by 300 of one long drawing, or separate ones.
    fn pieces(joined: bool, margin: u32) -> Mode {
        let folder = tempfile::tempdir().unwrap();
        let mut book = Cbz::new();
        for number in 0..8_u32 {
            let piece = RgbImage::from_fn(200, 300, |x, y| {
                if x < margin || y < margin || x >= 200 - margin || y >= 300 - margin {
                    return Rgb([255; 3]);
                }
                let y = if joined { number * 300 + y } else { y };
                let wave = (f64::from(x) / 9.0 + f64::from(y) / 40.0).sin();
                let shade =
                    128.0 + 120.0 * wave * if joined || number % 2 == 0 { 1.0 } else { -1.0 };
                Rgb([shade as u8; 3])
            });
            let mut bytes = Cursor::new(Vec::new());
            DynamicImage::from(piece)
                .write_to(&mut bytes, ImageFormat::Jpeg)
                .unwrap();
            book = book.file(&format!("{number}.jpg"), bytes.into_inner());
        }
        let path = book.save(&folder.path().join("a.cbz"));
        comic(open(path, None, String::new())).unwrap().mode
    }

    #[test]
    fn a_drawing_cut_between_two_pages_is_a_strip() {
        assert_eq!(pieces(true, 0), Mode::Strip);
        assert_eq!(pieces(false, 0), Mode::Page, "drawings up to the edge");
        assert_eq!(pieces(true, 20), Mode::Page, "white margins prove nothing");
    }

    #[test]
    fn one_cut_that_looks_like_a_drawing_is_not_enough() {
        let waves = |shift: f64| -> Vec<u8> {
            let wave = |x: u32| 128.0 + 100.0 * (f64::from(x) / 9.0 + shift).sin();
            (0..200).map(|x| wave(x) as u8).collect()
        };
        assert_eq!(is_same_drawing(&waves(0.0), &waves(0.05)), Some(true));
        assert_eq!(is_same_drawing(&waves(0.0), &waves(3.0)), Some(false));
        assert_eq!(is_same_drawing(&waves(0.0), &[255; 200]), None);
        assert_eq!(is_same_drawing(&waves(0.0), &waves(0.0)[..90]), Some(false));
    }

    #[test]
    fn a_book_opens_with_its_mode_and_direction() {
        let folder = tempfile::tempdir().unwrap();
        let strip = page(40, 400, ImageFormat::Png);
        let book = |name: &str, info: &str| {
            Cbz::new()
                .file("ComicInfo.xml", info)
                .file("a/1.png", &strip)
                .file("b/2.png", &strip)
                .save(&folder.path().join(name))
        };
        let plain = book("a.cbz", "");
        let manga = book(
            "b.cbz",
            "<ComicInfo><Manga>YesAndRightToLeft</Manga></ComicInfo>",
        );

        let opened = comic(open(plain.clone(), None, String::new())).unwrap();
        assert_eq!((opened.mode, opened.direction), (Mode::Strip, None));
        let parts = opened.parts.iter();
        let parts: Vec<_> = parts
            .map(|part| (part.position.page, part.name.as_str()))
            .collect();
        assert_eq!(parts, [(0, "a"), (1, "b")]);
        let opened = comic(open(plain, Some(Mode::Page), String::new())).unwrap();
        assert_eq!(opened.mode, Mode::Page, "the choice comes first");
        let opened = comic(open(manga, None, String::new())).unwrap();
        assert_eq!(opened.direction, Some(Direction::RightToLeft));
        assert_eq!(opened.mode, Mode::Page);

        let missing = comic(open(folder.path().join("none.cbz"), None, String::new()));
        assert_eq!(missing.unwrap_err(), BookError::Missing);
    }

    #[test]
    fn a_place_follows_its_page_into_a_new_version_of_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = Cbz::new()
            .file("0.png", "added")
            .file("1.png", "one")
            .file("2.png", "two")
            .save(&folder.path().join("a.cbz"));
        let book = comic(open(path, Some(Mode::Page), String::new())).unwrap();
        let saved = |page, (checksum, size): (Option<u32>, u64)| Place {
            position: Position { page, offset: 0.3 },
            checksum,
            size: Some(size),
            around: None,
        };
        let two = book.archive.page_mark(2);
        assert_eq!(book.find(&saved(1, two)).page, 2);
        assert_eq!(book.find(&saved(1, (Some(1), 3))).page, 1, "it is gone");
        assert_eq!(book.find(&saved(1, (None, 3))).page, 1);
        assert_eq!(book.find(&saved(9, (None, 3))).page, 2, "a shorter book");
        assert!(book.ends_before(&saved(9, (None, 3))) && !book.ends_before(&saved(1, (None, 3))));
        assert!(!book.ends_before(&saved(9, two)), "it has another number");
        assert_eq!(book.find(&saved(1, two)).offset, 0.3);
    }

    #[test]
    fn sizes_start_where_the_reader_is_and_a_bad_page_does_not_stop_them() {
        let folder = tempfile::tempdir().unwrap();
        let mut book = Cbz::new();
        for number in 1..=40 {
            let bytes = if number == 3 {
                b"broken".to_vec()
            } else {
                page(number, 10, ImageFormat::Png)
            };
            book = book.file(&format!("{number}.png"), bytes);
        }
        let archive = Archive::open(&book.save(&folder.path().join("a.cbz"))).unwrap();

        let nobody = || std::sync::mpsc::channel().1;
        let groups: Vec<_> = block_on(page_sizes(archive.clone(), 30, nobody()).collect());
        assert_eq!(groups[0].sizes.len(), FIRST_GROUP);
        assert!(groups.iter().all(|group| group.are_new));
        let sizes: Vec<_> = groups.into_iter().flat_map(|group| group.sizes).collect();
        assert_eq!(sizes.len(), 40);
        assert_eq!(sizes[0].0, 30);
        assert_eq!(sizes[10].0, 0);
        assert_eq!(sizes[12], (2, Err(PageError::Damaged)));
        assert!(
            sizes
                .iter()
                .filter(|(page, _)| *page != 2)
                .all(|(page, size)| size.as_ref().unwrap().width == *page as u32 + 1)
        );

        // The next time, only what is not known is read.
        let read = |known: KnownSizes| -> Vec<_> {
            let (sender, receiver) = std::sync::mpsc::channel();
            sender.send(known).unwrap();
            block_on(page_sizes(archive.clone(), 0, receiver).collect())
        };
        let known = |page: usize| {
            let size = PageSize {
                width: 7,
                height: 7,
            };
            (archive.page_mark(page).1, (page != 5).then_some(size))
        };
        let mut table: KnownSizes = (0..40).map(known).collect();
        let groups = read(table.clone());
        assert_eq!((groups[0].sizes.len(), groups[0].are_new), (39, false));
        assert_eq!((groups[1].sizes[0].0, groups[1].are_new), (5, true));
        assert_eq!(groups.len(), 2);
        // A table of the file as it was before does not count.
        table.pop();
        assert!(read(table).iter().all(|group| group.are_new));
    }
}
