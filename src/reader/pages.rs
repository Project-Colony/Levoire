//! The decoded pages: which to load, and which to forget.
//!
//! A page can be fifteen screens long. It is reduced once, but only the part near
//! the window keeps its pixels, and the rest is decoded again when the reader
//! comes near it.

use super::Wanted;
use crate::archive::Archive;
use crate::pdf::{Link, Pdf};
use crate::picture::{Band, Margins, PageError, Shown};
use iced::advanced::image::{Allocation, Handle};
use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How much memory the decoded pages can take. The pages in the window are
/// kept whatever their size.
const BUDGET: u64 = 256 << 20;
/// A page up to this size is kept whole. A longer one is kept in part.
const WHOLE: u64 = 48 << 20;
/// How many pages are decoded at the same time. More would make the visible
/// ones wait for those that are not.
const JOBS: usize = 3;
/// The largest piece iced puts in one texture. It would cut larger ones by
/// itself, into pieces that do not end on whole pixels.
const TILE: u32 = 2_048;
/// A page with fewer pixels than its place on the screen is enlarged here, up to
/// this size. The graphics card does it less well, and without one iced leaves
/// lines between the pages.
/// shortcut: above it, those lines can show without a graphics card.
const LARGEST_ENLARGED: u64 = 64 << 20;
/// What is kept of a long page above and under the window, in heights of it.
const KEPT: Kept = Kept {
    above: 1.5,
    below: 4.0,
    step: TILE,
};
/// It is decoded again when less than this is left under the window, or above.
const NEEDED_BELOW: f64 = 1.5;
const NEEDED_ABOVE: f64 = 0.5;
/// The same for a page of a PDF. It is drawn at any width in a few milliseconds,
/// so less of it is kept, and it is sharp at every zoom.
const KEPT_DRAWN: Kept = Kept {
    above: 0.5,
    below: 1.5,
    step: 256,
};
const DRAWN_NEEDED: f64 = 0.25;
/// The most memory for what is kept of such a page.
const LARGEST_DRAWN: u64 = 192 << 20;

/// How much of a long page is kept.
#[derive(Clone, Copy)]
struct Kept {
    above: f64,
    below: f64,
    /// It starts and ends at multiples of this.
    step: u32,
}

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
    /// The rows that the tiles have. The others are too far from the window.
    pub rows: Range<u32>,
    pub tiles: Arc<[Tile]>,
    /// For the steps to stop between two drawings.
    pub bands: Arc<[Band]>,
    pub margins: Margins,
    /// Those of a PDF.
    pub links: Arc<[Link]>,
    /// The width of the page in its file. `None` when it can be drawn at any
    /// width.
    native: Option<u32>,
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
    pub(super) fn new(page: &Shown, native: Option<u32>) -> Self {
        let cuts = |from: u32, to: u32| {
            // The same places whatever part of the page this is.
            (from / TILE * TILE..to)
                .step_by(TILE as usize)
                .map(move |start| (start.max(from), (start + TILE).min(to)))
        };
        let tiles = cuts(page.rows.start, page.rows.end)
            .flat_map(|down| cuts(0, page.width).map(move |across| (across, down)))
            .map(|((left, right), (top, bottom))| {
                let (width, height) = (right - left, bottom - top);
                let above = top - page.rows.start;
                Tile {
                    handle: Handle::from_rgba(
                        width,
                        height,
                        cut(&page.pixels, left, above, width, height),
                    ),
                    x: left,
                    y: top,
                    width,
                    height,
                }
            })
            .collect();
        Self {
            width: page.width,
            height: page.height,
            rows: page.rows.clone(),
            tiles,
            bands: page.bands.as_slice().into(),
            margins: page.margins,
            links: Arc::default(),
            native,
        }
    }

    fn bytes(&self) -> u64 {
        4 * u64::from(self.width) * u64::from(self.rows.end - self.rows.start)
    }

    /// Whether the picture has the very width of its place, so that nothing resizes
    /// it again and blurs its small letters. And whether what is near the window is
    /// in it.
    fn suits(&self, want: &Wanted) -> bool {
        let around = match self.native {
            Some(_) => (NEEDED_ABOVE, NEEDED_BELOW),
            None => (DRAWN_NEEDED, DRAWN_NEEDED),
        };
        let needed = near_window(want, self.height, around);
        self.width == made_width(want, self.native)
            && self.rows.start <= needed.start
            && self.rows.end >= needed.end
    }
}

/// The rows of a page near the window, in a picture of it so high. A page out of
/// the window has at least those on its side.
fn near_window(want: &Wanted, height: u32, (above, below): (f64, f64)) -> Range<u32> {
    let scale = f64::from(height) / f64::from(want.height.max(1));
    let (top, bottom) = (want.window.0 as f64 * scale, want.window.1 as f64 * scale);
    let view = bottom - top;
    let last = f64::from(height) - 1.0;
    let start = (top - above * view).clamp(0.0, last).floor();
    let end = (bottom + below * view).clamp(start + 1.0, last + 1.0);
    start as u32..end.ceil() as u32
}

/// The width a page is made at, from the one it has in its file. It is the same
/// wherever the window is, or the page would be decoded again, and change, while it
/// scrolls.
fn made_width(want: &Wanted, native: Option<u32>) -> u32 {
    let Some(native) = native else {
        return drawn_width(want);
    };
    if want.width <= native {
        return want.width.max(1);
    }
    // The most that `kept_rows` keeps.
    let view = (want.window.1 - want.window.0).max(0) as f64;
    let kept = (view * (KEPT.above + 1.0 + KEPT.below)) as u64 + 2 * u64::from(TILE);
    let bytes = 4 * u64::from(want.width) * kept.min(u64::from(want.height));
    if bytes <= LARGEST_ENLARGED {
        want.width
    } else {
        native
    }
}

/// The same for a page of a PDF: the one of its place, unless it would take too
/// much memory on a large screen with a large zoom.
fn drawn_width(want: &Wanted) -> u32 {
    let view = (want.window.1 - want.window.0).max(0) as f64;
    let share = (view * (KEPT_DRAWN.above + 1.0 + KEPT_DRAWN.below)
        / f64::from(want.height.max(1)))
    .min(1.0);
    let ratio = f64::from(want.height) / f64::from(want.width.max(1));
    let most = (LARGEST_DRAWN as f64 / 4.0 / share / ratio).sqrt();
    want.width
        .clamp(1, (most as u32).clamp(1, u32::from(u16::MAX)))
}

/// What a job keeps of a page `width` by `height`: whole tiles, so that two parts
/// of a page always meet at the same places.
fn kept_rows(want: &Wanted, (width, height): (u32, u32), kept: Kept) -> Range<u32> {
    if 4 * u64::from(width) * u64::from(height) <= WHOLE {
        return 0..height;
    }
    let rows = near_window(want, height, (kept.above, kept.below));
    rows.start / kept.step * kept.step..rows.end.next_multiple_of(kept.step).min(height)
}

fn kept_of(archive: &Archive) -> Kept {
    if archive.pdf().is_some() {
        KEPT_DRAWN
    } else {
        KEPT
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

impl Key {
    fn new(archive: &Archive, page: usize) -> Self {
        Self {
            book: archive.id(),
            page,
        }
    }
}

#[derive(Debug, Default)]
pub struct Pages {
    loaded: HashMap<Key, Loaded>,
    loading: HashSet<Key>,
    /// The pages asked for last, without those over the budget.
    wanted: HashSet<Key>,
    clock: u64,
    /// How many are being decoded, for the work that can wait.
    at_work: Arc<AtomicUsize>,
}

#[derive(Debug)]
struct Loaded {
    /// The version of the file that it comes from. An old page shows until the new
    /// one is there.
    version: u32,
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
    /// Held until the page is there.
    _at_work: Arc<AtWork>,
}

/// Counts a job while it lasts.
#[derive(Debug)]
struct AtWork(Arc<AtomicUsize>);

impl AtWork {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count.clone())
    }
}

impl Drop for AtWork {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The end of a [`PageJob`], to give to [`Pages::finish`].
#[derive(Debug, Clone)]
pub struct LoadedPage {
    key: Key,
    version: u32,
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

    pub fn error(&self) -> Option<&PageError> {
        self.result.as_ref().err()
    }

    /// The page, to send its tiles to the graphics card before it is shown.
    pub fn picture(&self) -> Option<&Picture> {
        self.result.as_ref().ok()
    }
}

impl Pages {
    pub fn state(&self, archive: &Archive, page: usize) -> PageState<'_> {
        let key = Key::new(archive, page);
        match self.loaded.get(&key).map(|loaded| &loaded.page) {
            None => PageState::Loading,
            Some(Ok(picture)) => PageState::Ready(picture),
            Some(Err(error)) => PageState::Failed(error),
        }
    }

    /// Whether a page comes from the file as it was before.
    #[cfg(test)]
    pub fn is_old(&self, archive: &Archive, page: usize) -> bool {
        let loaded = self.loaded.get(&Key::new(archive, page));
        loaded.is_some_and(|loaded| loaded.version != archive.version())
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
            let rows = kept_rows(&want, (want.width, want.height), kept_of(archive));
            planned += 4 * u64::from(want.width) * u64::from(rows.end - rows.start);
            // Loading what will not fit would only push out the rest.
            if planned > BUDGET && !want.visible {
                break;
            }
            let key = Key::new(archive, want.page);
            self.wanted.insert(key);
            let suits = self.loaded.get_mut(&key).is_some_and(|loaded| {
                loaded.used = self.clock;
                let page = loaded.page.as_ref();
                loaded.version == archive.version()
                    && page.map_or(true, |picture| picture.suits(&want))
            });
            if !suits && self.loading.len() < JOBS && self.loading.insert(key) {
                jobs.push(PageJob {
                    archive: archive.clone(),
                    wanted: want,
                    _at_work: Arc::new(AtWork::new(&self.at_work)),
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
                version: loaded.version,
                page: loaded.result,
                _allocations: allocations,
                used: self.clock,
            },
        );
        self.forget();
    }

    /// How many pages are being decoded.
    pub fn at_work(&self) -> Arc<AtomicUsize> {
        self.at_work.clone()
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
        let key = Key::new(&self.archive, self.wanted.page);
        let version = self.archive.version();
        let result = tokio::task::spawn_blocking(move || self.decode())
            .await
            .unwrap_or(Err(PageError::Damaged));
        LoadedPage {
            key,
            version,
            result,
        }
    }

    fn decode(&self) -> Result<Picture, PageError> {
        let Wanted { page, height, .. } = self.wanted;
        let decode = || {
            let pdf = self.archive.pdf();
            let native = match pdf {
                Some(_) => None,
                None => Some(self.archive.page_size(page)?.width),
            };
            let width = made_width(&self.wanted, native);
            let kept = kept_of(&self.archive);
            let rows = |height| kept_rows(&self.wanted, (width, height), kept);
            // A narrower page has the same proportions.
            let height = if pdf.is_some() && width != self.wanted.width {
                let scale = f64::from(width) / f64::from(self.wanted.width);
                (f64::from(height) * scale).round().max(1.0) as u32
            } else {
                height
            };
            let shown = self.archive.show_page(page, width, height, rows)?;
            Ok(Picture {
                links: pdf.map(|pdf| links(pdf, page)).unwrap_or_default(),
                ..Picture::new(&shown, native)
            })
        };
        decode().inspect_err(|error| {
            let name = self.archive.page_name(page);
            tracing::warn!("page {name:?} cannot be shown: {error:?}");
        })
    }
}

/// A page without them can still be read.
fn links(pdf: &Pdf, page: usize) -> Arc<[Link]> {
    let links = pdf.links(page).inspect_err(|error| {
        tracing::info!("the links of page {} are not read: {error:?}", page + 1);
    });
    links.unwrap_or_default().into()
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
            window: (0, 100),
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
    fn a_page_is_decoded_again_when_its_place_has_another_size() {
        let archive = book();
        let mut pages = Pages::default();
        // The file is 60 wide.
        for (asked, jobs, shown) in [
            (30, 1, 30),
            (30, 0, 30),
            (25, 1, 25),
            (60, 1, 60),
            (150, 1, 150),
            (900, 1, 900),
            // Too much memory: the graphics card enlarges it.
            (9_000, 1, 60),
            (9_500, 0, 60),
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
        let whole = Shown {
            width: 3_000,
            height: 5_000,
            rows: 0..5_000,
            pixels: page,
            bands: Vec::new(),
            margins: Margins::default(),
        };
        let picture = Picture::new(&whole, Some(3_000));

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

    /// Puts a page of this size in the place of a decoded one.
    fn put(
        pages: &mut Pages,
        archive: &Archive,
        page: usize,
        (width, height): (u32, u32),
        rows: Range<u32>,
    ) {
        let picture = Picture {
            width,
            height,
            rows,
            tiles: Arc::new([]),
            bands: Arc::new([]),
            margins: Margins::default(),
            links: Arc::default(),
            native: Some(width),
        };
        let page = LoadedPage {
            key: Key {
                book: archive.id(),
                page,
            },
            version: 0,
            result: Ok(picture),
        };
        pages.finish(page, Vec::new());
    }

    /// Stands for a page that takes this much memory.
    fn heavy(pages: &mut Pages, archive: &Archive, page: usize, bytes: u64) {
        let height = (bytes / 4_096) as u32;
        put(pages, archive, page, (1_024, height), 0..height);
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
        // What is kept around the window is more than half of the budget.
        let count = |wanted: &[Wanted]| start(&mut Pages::default(), &archive, wanted).len();
        let wide = |page, visible| Wanted {
            window: (0, 2_000),
            ..want(page, 6_000, visible)
        };
        assert_eq!(count(&[wide(2, true), wide(3, false)]), 1);
        assert_eq!(count(&[wide(4, true), wide(5, true)]), 2);
    }

    fn long(from: i64) -> Wanted {
        Wanted {
            page: 0,
            width: 1_200,
            height: 60_000,
            visible: true,
            window: (from, from + 1_400),
        }
    }

    #[test]
    fn a_long_page_keeps_what_is_near_the_window() {
        assert_eq!(
            kept_rows(&want(0, 1_000, true), (1_000, 1_500), KEPT),
            0..1_500
        );
        assert_eq!(kept_rows(&long(0), (1_200, 60_000), KEPT), 0..8_192);
        assert_eq!(
            kept_rows(&long(30_000), (1_200, 60_000), KEPT),
            26_624..38_912
        );
        assert_eq!(
            kept_rows(&long(58_600), (1_200, 60_000), KEPT),
            55_296..60_000
        );
        // Still to come, or already left.
        assert_eq!(kept_rows(&long(-9_000), (1_200, 60_000), KEPT), 0..2_048);
        assert_eq!(
            kept_rows(&long(70_000), (1_200, 60_000), KEPT),
            59_392..60_000
        );
        // The file has half the pixels of the screen.
        assert_eq!(
            kept_rows(&long(30_000), (600, 30_000), KEPT),
            12_288..20_480
        );
    }

    #[test]
    fn a_long_page_is_decoded_again_when_its_kept_part_ends() {
        let mut pages = Pages::default();
        let archive = book();
        start(&mut pages, &archive, &[long(0)]);
        put(&mut pages, &archive, 0, (1_200, 60_000), 0..8_192);
        assert!(pages.loading.is_empty());
        assert!(start(&mut pages, &archive, &[long(4_000)]).is_empty());
        assert_eq!(start(&mut pages, &archive, &[long(5_000)]).len(), 1);
        // The old part stays while the new one comes.
        assert!(matches!(pages.state(&archive, 0), PageState::Ready(_)));
    }

    /// Its letters would change while it is read, and it would be decoded again.
    #[test]
    fn a_page_keeps_one_width_from_its_top_to_its_end() {
        for (width, native, view) in [
            (1_200, 800, 2_160),
            (2_560, 800, 1_440),
            (2_560, 1_600, 1_440),
            (1_200, 800, 1_440),
        ] {
            let height = 50 * width;
            let widths = (-view..i64::from(height)).step_by(100).map(|top| {
                let want = Wanted {
                    page: 0,
                    width,
                    height,
                    visible: true,
                    window: (top, top + view),
                };
                let made = made_width(&want, Some(native));
                let rows = kept_rows(&want, (made, height * made / width), KEPT);
                let bytes = 4 * u64::from(made) * u64::from(rows.end - rows.start);
                assert!(made == native || bytes <= LARGEST_ENLARGED, "at {top}");
                made
            });
            let widths: HashSet<u32> = widths.collect();
            assert_eq!(widths.len(), 1, "{width} from {native} on {view}");
        }
    }

    /// A chapter of 300 pages of 800 by 15 000, on a screen of 1 200 by 1 400.
    #[test]
    fn a_strip_of_very_long_pages_stays_in_its_memory() {
        let archive = book();
        let mut pages = Pages::default();
        for step in 0..5_000_i64 {
            let top = step * 1_300;
            let first = top / 22_500;
            let wanted: Vec<Wanted> = (first..first + 2)
                .map(|page| {
                    let above = top - page * 22_500;
                    Wanted {
                        page: page as usize,
                        width: 1_200,
                        height: 22_500,
                        visible: above > -1_400,
                        window: (above, above + 1_400),
                    }
                })
                .collect();
            for job in start(&mut pages, &archive, &wanted) {
                let rows = kept_rows(&job.wanted, (1_200, 22_500), KEPT);
                put(&mut pages, &archive, job.wanted.page, (1_200, 22_500), rows);
            }
            assert!(pages.bytes() <= BUDGET, "at {top}");
            for want in wanted.iter().filter(|want| want.visible) {
                let PageState::Ready(picture) = pages.state(&archive, want.page) else {
                    panic!("nothing for page {}", want.page);
                };
                assert!(picture.suits(want), "page {} at {top}", want.page);
            }
        }
    }
}
