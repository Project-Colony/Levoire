//! The decoded pages of the open book: which to load, and which to forget.

use super::Wanted;
use crate::archive::Archive;
use crate::picture::{self, PageError};
use iced::widget::image::Handle;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

/// How much memory the decoded pages can take. The pages in the window are
/// kept whatever their size.
const BUDGET: u64 = 256 << 20;
/// How many pages are decoded at the same time. More would make the visible
/// ones wait for those that are not.
const JOBS: usize = 3;

/// What there is to show for a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageState<'a> {
    Loading,
    Ready(&'a Handle),
    Failed(&'a PageError),
}

#[derive(Debug)]
pub struct Pages {
    archive: Archive,
    /// Tells the pages of this book from those of the one read before, whose
    /// last pages can arrive late.
    session: u64,
    loaded: HashMap<usize, Loaded>,
    loading: HashSet<usize>,
    /// The pages asked for last, without those over the budget.
    wanted: HashSet<usize>,
    used: u64,
}

#[derive(Debug)]
struct Loaded {
    page: Result<Shown, PageError>,
    /// When it was last wanted.
    used: u64,
}

#[derive(Debug, Clone)]
struct Shown {
    handle: Handle,
    /// The width of the picture, and the one that was asked for.
    width: u32,
    asked: u32,
    bytes: u64,
}

impl Shown {
    /// Whether the picture is right for this width: neither blurred nor so
    /// large that the reduction by the graphics card shows.
    fn suits(&self, width: u32) -> bool {
        // Narrower than asked means that the file has no more pixels.
        let sharp = self.asked >= width || self.width < self.asked;
        sharp && self.width <= width.saturating_add(width / 2)
    }
}

/// The reading and decoding of one page, to run as a task.
#[derive(Debug, Clone)]
pub struct PageJob {
    archive: Archive,
    session: u64,
    page: usize,
    width: u32,
}

/// The end of a [`PageJob`], to give to [`Pages::finish`].
#[derive(Debug, Clone)]
pub struct LoadedPage {
    session: u64,
    page: usize,
    result: Result<Shown, PageError>,
}

impl Pages {
    pub fn new(archive: Archive) -> Self {
        static SESSIONS: AtomicU64 = AtomicU64::new(0);
        Self {
            archive,
            session: SESSIONS.fetch_add(1, Ordering::Relaxed),
            loaded: HashMap::new(),
            loading: HashSet::new(),
            wanted: HashSet::new(),
            used: 0,
        }
    }

    pub fn state(&self, page: usize) -> PageState<'_> {
        match self.loaded.get(&page) {
            None => PageState::Loading,
            Some(Loaded {
                page: Ok(shown), ..
            }) => PageState::Ready(&shown.handle),
            Some(Loaded {
                page: Err(error), ..
            }) => PageState::Failed(error),
        }
    }

    /// Takes the pages needed now, the most urgent first, and gives the jobs
    /// to start. To call after every move and every finished job.
    pub fn load(&mut self, wanted: &[Wanted]) -> Vec<PageJob> {
        self.used += 1;
        self.wanted.clear();
        let mut jobs = Vec::new();
        let mut planned = 0;
        for want in wanted {
            planned += 4 * u64::from(want.width) * u64::from(want.height);
            // Loading what will not fit would only push out the rest.
            if planned > BUDGET && !want.visible {
                break;
            }
            self.wanted.insert(want.page);
            let suits = self.loaded.get_mut(&want.page).is_some_and(|loaded| {
                loaded.used = self.used;
                loaded
                    .page
                    .as_ref()
                    .map_or(true, |shown| shown.suits(want.width))
            });
            if !suits && self.loading.len() < JOBS && self.loading.insert(want.page) {
                jobs.push(PageJob {
                    archive: self.archive.clone(),
                    session: self.session,
                    page: want.page,
                    width: want.width,
                });
            }
        }
        self.forget();
        jobs
    }

    pub fn finish(&mut self, loaded: LoadedPage) {
        if loaded.session != self.session {
            return;
        }
        self.loading.remove(&loaded.page);
        if let Err(error) = &loaded.result {
            let name = self.archive.page_name(loaded.page);
            tracing::warn!("page {name:?} cannot be shown: {error:?}");
        }
        self.loaded.insert(
            loaded.page,
            Loaded {
                page: loaded.result,
                used: self.used,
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
                .filter(|(page, loaded)| !self.wanted.contains(page) && loaded.page.is_ok())
                .min_by_key(|(_, loaded)| loaded.used)
                .map(|(page, _)| *page);
            let Some(oldest) = oldest else {
                break;
            };
            self.loaded.remove(&oldest);
        }
    }

    fn bytes(&self) -> u64 {
        self.loaded
            .values()
            .filter_map(|loaded| loaded.page.as_ref().ok())
            .map(|shown| shown.bytes)
            .sum()
    }
}

impl PageJob {
    /// Reads and decodes the page on a thread made for work that blocks.
    pub async fn run(self) -> LoadedPage {
        let (session, page) = (self.session, self.page);
        let result = tokio::task::spawn_blocking(move || self.decode())
            .await
            .unwrap_or(Err(PageError::Damaged));
        LoadedPage {
            session,
            page,
            result,
        }
    }

    fn decode(&self) -> Result<Shown, PageError> {
        let bytes = self.archive.page(self.page)?;
        let picture = picture::decode(&bytes, self.width)?;
        let (width, height) = picture.dimensions();
        let pixels = picture.into_raw();
        Ok(Shown {
            width,
            asked: self.width,
            bytes: pixels.len() as u64,
            handle: Handle::from_rgba(width, height, pixels),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::Cbz;
    use crate::picture::tests::page;
    use image::ImageFormat;

    fn book(folder: &tempfile::TempDir) -> Archive {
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

    /// Runs the jobs, and the ones that follow, to the end.
    fn load_all(pages: &mut Pages, wanted: &[Wanted]) -> usize {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut count = 0;
        loop {
            let jobs = pages.load(wanted);
            if jobs.is_empty() {
                return count;
            }
            for job in jobs {
                count += 1;
                pages.finish(runtime.block_on(job.run()));
            }
        }
    }

    fn width(pages: &Pages, page: usize) -> u32 {
        match pages.state(page) {
            PageState::Ready(Handle::Rgba { width, .. }) => *width,
            state => panic!("{state:?}"),
        }
    }

    #[test]
    fn pages_load_once_and_a_bad_one_only_fails_itself() {
        let folder = tempfile::tempdir().unwrap();
        let mut pages = Pages::new(book(&folder));
        let wanted = [want(0, 30, true), want(1, 30, true), want(2, 30, false)];

        assert_eq!(pages.load(&wanted).len(), 3);
        assert!(pages.load(&wanted).is_empty(), "already on their way");
        assert_eq!(pages.state(0), PageState::Loading);

        let mut pages = Pages::new(book(&folder));
        assert_eq!(load_all(&mut pages, &wanted), 3);
        assert_eq!(width(&pages, 0), 30);
        assert_eq!(pages.state(1), PageState::Failed(&PageError::Damaged));
        assert_eq!(load_all(&mut pages, &wanted), 0);

        pages.retry();
        assert_eq!(load_all(&mut pages, &wanted), 1);
    }

    #[test]
    fn only_a_few_pages_load_at_once_the_first_ones_first() {
        let folder = tempfile::tempdir().unwrap();
        let mut pages = Pages::new(book(&folder));
        let wanted: Vec<_> = (0..10).map(|page| want(page, 30, page == 0)).collect();
        let started: Vec<usize> = pages.load(&wanted).iter().map(|job| job.page).collect();
        assert_eq!(started, [0, 1, 2]);
    }

    #[test]
    fn a_page_is_decoded_again_only_when_its_size_no_longer_suits() {
        let folder = tempfile::tempdir().unwrap();
        let mut pages = Pages::new(book(&folder));
        assert_eq!(load_all(&mut pages, &[want(0, 30, true)]), 1);
        assert_eq!(
            load_all(&mut pages, &[want(0, 25, true)]),
            0,
            "close enough"
        );
        assert_eq!(load_all(&mut pages, &[want(0, 50, true)]), 1);
        assert_eq!(width(&pages, 0), 50);
        assert_eq!(load_all(&mut pages, &[want(0, 900, true)]), 1);
        assert_eq!(width(&pages, 0), 60, "all the pixels there are");
        assert_eq!(load_all(&mut pages, &[want(0, 2_000, true)]), 0);
        assert_eq!(load_all(&mut pages, &[want(0, 10, true)]), 1);
        assert_eq!(width(&pages, 0), 10);
    }

    #[test]
    fn a_late_page_of_the_previous_book_is_ignored() {
        let folder = tempfile::tempdir().unwrap();
        let mut before = Pages::new(book(&folder));
        let mut now = Pages::new(book(&folder));
        let job = before.load(&[want(0, 30, true)]).remove(0);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        now.finish(runtime.block_on(job.run()));
        assert_eq!(now.state(0), PageState::Loading);
    }

    /// Stands for a page that takes this much memory.
    fn heavy(pages: &mut Pages, page: usize, bytes: u64) {
        pages.finish(LoadedPage {
            session: pages.session,
            page,
            result: Ok(Shown {
                handle: Handle::from_rgba(1, 1, vec![0; 4]),
                width: 30,
                asked: 30,
                bytes,
            }),
        });
    }

    #[test]
    fn memory_is_bounded_and_the_visible_pages_stay() {
        let folder = tempfile::tempdir().unwrap();
        let mut pages = Pages::new(book(&folder));
        for page in 2..10 {
            pages.load(&[want(page, 30, true)]);
            heavy(&mut pages, page, BUDGET / 4);
        }
        assert!(pages.bytes() <= BUDGET);
        let kept: HashSet<usize> = pages.loaded.keys().copied().collect();
        assert_eq!(kept, HashSet::from([6, 7, 8, 9]), "the oldest go first");

        pages.load(&[want(8, 30, true), want(9, 30, true)]);
        heavy(&mut pages, 8, BUDGET);
        heavy(&mut pages, 9, BUDGET);
        assert_eq!(pages.loaded.len(), 2, "both are on the screen");
    }

    #[test]
    fn what_would_not_fit_is_not_loaded_ahead() {
        let folder = tempfile::tempdir().unwrap();
        let mut pages = Pages::new(book(&folder));
        // 6 000 by 9 000 pixels is 206 MB.
        let jobs = pages.load(&[want(2, 6_000, true), want(3, 6_000, false)]);
        assert_eq!(jobs.len(), 1);
        let jobs = pages.load(&[want(4, 6_000, true), want(5, 6_000, true)]);
        assert_eq!(jobs.len(), 2, "the window needs both");
    }
}
