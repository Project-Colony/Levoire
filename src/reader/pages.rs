//! The decoded pages: which to load, and which to forget.

use super::Wanted;
use super::layout::Gutter;
use crate::archive::Archive;
use crate::picture::{self, PageError};
use iced::advanced::image::{Allocation, Handle};
use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// How much memory the decoded pages can take. The pages in the window are
/// kept whatever their size.
const BUDGET: u64 = 256 << 20;
/// How many pages are decoded at the same time. More would make the visible
/// ones wait for those that are not.
const JOBS: usize = 3;
/// The largest piece iced puts in one texture. It would cut larger ones by
/// itself, into pieces that do not end on whole pixels.
const TILE: u32 = 2_048;
/// The thinnest space between two drawings, in pixels of the file.
const THINNEST_GUTTER: f64 = 12.0;

/// What there is to show for a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageState<'a> {
    Loading,
    Ready(&'a Picture),
    Failed(&'a PageError),
}

/// A decoded page, in pieces to draw next to each other.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub tiles: Arc<[Tile]>,
    /// For the steps to stop between two drawings.
    pub gutters: Arc<[Gutter]>,
    /// The width that was asked for.
    asked: u32,
}

/// A piece of a page, in pixels of the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub handle: Handle,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Picture {
    fn new(page: &RgbaImage, asked: u32, thinnest_gutter: u32) -> Self {
        let (width, height) = page.dimensions();
        let gutters = picture::empty_bands(page, thinnest_gutter)
            .into_iter()
            .map(|(start, end)| {
                let share = |row: u32| row as f32 / height as f32;
                (share(start), share(end))
            })
            .collect();
        let cuts = |length: u32| {
            (0..length)
                .step_by(TILE as usize)
                .map(move |start| (start, TILE.min(length - start)))
        };
        let tiles = cuts(height)
            .flat_map(|(y, height)| cuts(width).map(move |(x, width)| (x, y, width, height)))
            .map(|(x, y, width, height)| Tile {
                handle: Handle::from_rgba(width, height, cut(page, x, y, width, height)),
                x,
                y,
                width,
                height,
            })
            .collect();
        Self {
            width,
            height,
            tiles,
            gutters,
            asked,
        }
    }

    fn bytes(&self) -> u64 {
        4 * u64::from(self.width) * u64::from(self.height)
    }

    /// Whether the picture is right for this width: neither blurred nor so
    /// large that the reduction by the graphics card shows.
    fn suits(&self, width: u32) -> bool {
        // Narrower than asked means that the file has no more pixels.
        let sharp = self.asked >= width || self.width < self.asked;
        sharp && self.width <= width.saturating_add(width / 2)
    }
}

fn cut(page: &RgbaImage, x: u32, y: u32, width: u32, height: u32) -> Vec<u8> {
    let row = page.width() as usize * 4;
    let (from, length) = (x as usize * 4, width as usize * 4);
    let rows = page.as_raw().chunks_exact(row).skip(y as usize);
    let mut pixels = Vec::with_capacity(length * height as usize);
    for row in rows.take(height as usize) {
        pixels.extend_from_slice(&row[from..from + length]);
    }
    pixels
}

/// A page of a book: two chapters can be on the screen together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    book: u64,
    page: usize,
}

#[derive(Debug, Default)]
pub struct Pages {
    loaded: HashMap<Key, Loaded>,
    loading: HashSet<Key>,
    /// The pages asked for last, without those over the budget.
    wanted: HashSet<Key>,
    clock: u64,
}

#[derive(Debug)]
struct Loaded {
    page: Result<Picture, PageError>,
    /// Keeps its tiles on the graphics card, ready to be drawn.
    _allocations: Vec<Allocation>,
    /// When it was last wanted.
    used: u64,
}

/// The reading and decoding of one page, to run as a task.
#[derive(Debug, Clone)]
pub struct PageJob {
    archive: Archive,
    wanted: Wanted,
}

/// The end of a [`PageJob`], to give to [`Pages::finish`].
#[derive(Debug, Clone)]
pub struct LoadedPage {
    key: Key,
    result: Result<Picture, PageError>,
}

impl LoadedPage {
    /// Whether it is a page of this book.
    pub fn is_of(&self, archive: &Archive) -> bool {
        self.key.book == archive.id()
    }

    pub fn page(&self) -> usize {
        self.key.page
    }

    /// The page, to send its tiles to the graphics card before it is shown.
    pub fn picture(&self) -> Option<&Picture> {
        self.result.as_ref().ok()
    }
}

impl Pages {
    pub fn state(&self, archive: &Archive, page: usize) -> PageState<'_> {
        let key = Key {
            book: archive.id(),
            page,
        };
        match self.loaded.get(&key).map(|loaded| &loaded.page) {
            None => PageState::Loading,
            Some(Ok(picture)) => PageState::Ready(picture),
            Some(Err(error)) => PageState::Failed(error),
        }
    }

    /// Takes the pages needed now, the most urgent first, and gives the jobs
    /// to start. To call after every move and every finished job.
    pub fn load<'a>(
        &mut self,
        wanted: impl IntoIterator<Item = (&'a Archive, Wanted)>,
    ) -> Vec<PageJob> {
        self.clock += 1;
        self.wanted.clear();
        let mut jobs = Vec::new();
        let mut planned = 0;
        for (archive, want) in wanted {
            planned += 4 * u64::from(want.width) * u64::from(want.height);
            // Loading what will not fit would only push out the rest.
            if planned > BUDGET && !want.visible {
                break;
            }
            let key = Key {
                book: archive.id(),
                page: want.page,
            };
            self.wanted.insert(key);
            let suits = self.loaded.get_mut(&key).is_some_and(|loaded| {
                loaded.used = self.clock;
                let page = loaded.page.as_ref();
                page.map_or(true, |picture| picture.suits(want.width))
            });
            if !suits && self.loading.len() < JOBS && self.loading.insert(key) {
                jobs.push(PageJob {
                    archive: archive.clone(),
                    wanted: want,
                });
            }
        }
        self.forget();
        jobs
    }

    /// Takes a page whose tiles are on the graphics card. They leave it with the
    /// page.
    pub fn finish(&mut self, loaded: LoadedPage, allocations: Vec<Allocation>) {
        self.loading.remove(&loaded.key);
        self.loaded.insert(
            loaded.key,
            Loaded {
                page: loaded.result,
                _allocations: allocations,
                used: self.clock,
            },
        );
        self.forget();
    }

    /// Forgets the pages that failed, to try them again.
    pub fn retry(&mut self) {
        self.loaded.retain(|_, loaded| loaded.page.is_ok());
    }

    /// Drops the pages unused for the longest time until the rest fits.
    fn forget(&mut self) {
        while self.bytes() > BUDGET {
            let oldest = self
                .loaded
                .iter()
                .filter(|(key, loaded)| !self.wanted.contains(key) && loaded.page.is_ok())
                .min_by_key(|(_, loaded)| loaded.used)
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else {
                break;
            };
            self.loaded.remove(&oldest);
        }
    }

    fn bytes(&self) -> u64 {
        let pages = self.loaded.values().map(|loaded| &loaded.page);
        pages.flatten().map(Picture::bytes).sum()
    }
}

impl PageJob {
    /// Reads and decodes the page on a thread made for work that blocks.
    pub async fn run(self) -> LoadedPage {
        let key = Key {
            book: self.archive.id(),
            page: self.wanted.page,
        };
        let result = tokio::task::spawn_blocking(move || self.decode())
            .await
            .unwrap_or(Err(PageError::Damaged));
        LoadedPage { key, result }
    }

    fn decode(&self) -> Result<Picture, PageError> {
        let Wanted {
            page,
            width,
            height,
            ..
        } = self.wanted;
        let decode = || {
            let bytes = self.archive.page(page)?;
            let full = picture::size(&bytes)?;
            let picture = picture::decode(&bytes, width, Some(height))?;
            let reduced = f64::from(picture.width()) / f64::from(full.width);
            let thinnest = (THINNEST_GUTTER * reduced).ceil().max(1.0) as u32;
            Ok(Picture::new(&picture, width, thinnest))
        };
        decode().inspect_err(|error| {
            let name = self.archive.page_name(page);
            tracing::warn!("page {name:?} cannot be shown: {error:?}");
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::Cbz;
    use crate::picture::tests::page;
    use image::ImageFormat;

    fn book() -> Archive {
        let folder = tempfile::tempdir().unwrap();
        let mut book = Cbz::new();
        for number in 0..20 {
            let bytes = if number == 1 {
                b"broken".to_vec()
            } else {
                page(60, 90, ImageFormat::Png)
            };
            book = book.file(&format!("{number:02}.png"), bytes);
        }
        Archive::open(&book.save(&folder.path().join("a.cbz"))).unwrap()
    }

    fn want(page: usize, width: u32, visible: bool) -> Wanted {
        Wanted {
            page,
            width,
            height: width * 3 / 2,
            visible,
        }
    }

    fn start(pages: &mut Pages, archive: &Archive, wanted: &[Wanted]) -> Vec<PageJob> {
        pages.load(wanted.iter().map(|wanted| (archive, *wanted)))
    }

    /// Runs the jobs, and the ones that follow, to the end.
    fn load_all(pages: &mut Pages, archive: &Archive, wanted: &[Wanted]) -> usize {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut count = 0;
        loop {
            let jobs = start(pages, archive, wanted);
            if jobs.is_empty() {
                return count;
            }
            for job in jobs {
                count += 1;
                pages.finish(runtime.block_on(job.run()), Vec::new());
            }
        }
    }

    fn width(pages: &Pages, archive: &Archive, page: usize) -> u32 {
        match pages.state(archive, page) {
            PageState::Ready(picture) => picture.width,
            state => panic!("{state:?}"),
        }
    }

    #[test]
    fn pages_load_once_and_a_bad_one_only_fails_itself() {
        let archive = book();
        let mut pages = Pages::default();
        let wanted = [want(0, 30, true), want(1, 30, true), want(2, 30, false)];

        assert_eq!(start(&mut pages, &archive, &wanted).len(), 3);
        let again = start(&mut pages, &archive, &wanted);
        assert!(again.is_empty(), "already on their way");
        assert_eq!(pages.state(&archive, 0), PageState::Loading);

        let mut pages = Pages::default();
        assert_eq!(load_all(&mut pages, &archive, &wanted), 3);
        assert_eq!(width(&pages, &archive, 0), 30);
        assert_eq!(
            pages.state(&archive, 1),
            PageState::Failed(&PageError::Damaged)
        );
        assert_eq!(load_all(&mut pages, &archive, &wanted), 0);

        pages.retry();
        assert_eq!(load_all(&mut pages, &archive, &wanted), 1);
    }

    #[test]
    fn the_same_page_of_two_books_is_not_the_same() {
        let (left, right) = (book(), book());
        let mut pages = Pages::default();
        load_all(&mut pages, &left, &[want(0, 30, true)]);
        assert_eq!(pages.state(&right, 0), PageState::Loading);
        load_all(&mut pages, &right, &[want(0, 10, true)]);
        assert_eq!(width(&pages, &left, 0), 30);
    }

    #[test]
    fn only_a_few_pages_load_at_once_the_first_ones_first() {
        let archive = book();
        let wanted: Vec<_> = (0..10).map(|page| want(page, 30, page == 0)).collect();
        let started: Vec<usize> = start(&mut Pages::default(), &archive, &wanted)
            .iter()
            .map(|job| job.wanted.page)
            .collect();
        assert_eq!(started, [0, 1, 2]);
    }

    #[test]
    fn a_page_is_decoded_again_only_when_its_size_no_longer_suits() {
        let archive = book();
        let mut pages = Pages::default();
        for (asked, jobs, shown) in [
            (30, 1, 30),
            (25, 0, 30),
            (50, 1, 50),
            (900, 1, 60),
            (2_000, 0, 60),
            (10, 1, 10),
        ] {
            let done = load_all(&mut pages, &archive, &[want(0, asked, true)]);
            assert_eq!(done, jobs, "for {asked}");
            assert_eq!(width(&pages, &archive, 0), shown, "for {asked}");
        }
    }

    #[test]
    fn a_large_page_is_cut_in_tiles_that_cover_it() {
        let page = RgbaImage::from_fn(3_000, 5_000, |x, y| {
            image::Rgba([(x % 251) as u8, (y % 241) as u8, 0, 255])
        });
        let picture = Picture::new(&page, 3_000, 12);

        assert_eq!(picture.tiles.len(), 6);
        let area: u32 = picture
            .tiles
            .iter()
            .map(|tile| tile.width * tile.height)
            .sum();
        assert_eq!(area, 3_000 * 5_000);
        for tile in picture.tiles.iter() {
            let Handle::Rgba { pixels, .. } = &tile.handle else {
                panic!("not pixels");
            };
            assert!(tile.width <= TILE && tile.height <= TILE);
            assert_eq!(pixels.len() as u32, tile.width * tile.height * 4);
            assert_eq!(pixels[0], (tile.x % 251) as u8);
            assert_eq!(pixels[1], (tile.y % 241) as u8);
        }
    }

    /// Stands for a page that takes this much memory.
    fn heavy(pages: &mut Pages, archive: &Archive, page: usize, bytes: u64) {
        let page = LoadedPage {
            key: Key {
                book: archive.id(),
                page,
            },
            result: Ok(Picture {
                width: 1_024,
                height: (bytes / 4_096) as u32,
                tiles: Arc::new([]),
                gutters: Arc::new([]),
                asked: 1_024,
            }),
        };
        pages.finish(page, Vec::new());
    }

    #[test]
    fn memory_is_bounded_and_the_visible_pages_stay() {
        let archive = book();
        let mut pages = Pages::default();
        for page in 2..10 {
            start(&mut pages, &archive, &[want(page, 1_024, true)]);
            heavy(&mut pages, &archive, page, BUDGET / 4);
        }
        let kept: HashSet<usize> = pages.loaded.keys().map(|key| key.page).collect();
        assert_eq!(kept, HashSet::from([6, 7, 8, 9]), "the oldest go first");

        start(
            &mut pages,
            &archive,
            &[want(8, 1_024, true), want(9, 1_024, true)],
        );
        heavy(&mut pages, &archive, 8, BUDGET);
        heavy(&mut pages, &archive, 9, BUDGET);
        assert_eq!(pages.loaded.len(), 2, "both are on the screen");
    }

    #[test]
    fn what_would_not_fit_is_not_loaded_ahead() {
        let archive = book();
        // 6 000 by 9 000 pixels is 206 MB.
        let count = |wanted: &[Wanted]| start(&mut Pages::default(), &archive, wanted).len();
        assert_eq!(count(&[want(2, 6_000, true), want(3, 6_000, false)]), 1);
        assert_eq!(count(&[want(4, 6_000, true), want(5, 6_000, true)]), 2);
    }
}
