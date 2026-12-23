//! Small pictures of all the pages of a book, for the line that shows the
//! progress. They are made after everything else and kept in the cache, in one
//! picture for each book.

use super::pages::Picture;
use crate::archive::Archive;
use crate::library::{SMALL_PAGES, write_to_cache};
use crate::pdf::Pdf;
use crate::picture::{Margins, Shown};
use iced::futures::Stream;
use iced::futures::channel::mpsc::{self, UnboundedSender};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{DynamicImage, Rgba, RgbaImage};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

/// The width of a small page: it is drawn 56 pixels wide, on a screen that can
/// double them.
const WIDTH: u32 = 112;
/// The height that stands for a page that cannot be read.
const USUAL_HEIGHT: u32 = 160;
/// The most rows of the picture that has them all: a JPEG has 65 535. In a book
/// with more, some pages are left out.
const MOST_ROWS: u32 = 60_000;
/// How long to wait when pages are being decoded for the window.
const TURN: Duration = Duration::from_millis(40);
/// How many books keep their small pages. One takes about half a megabyte.
const KEPT: usize = 200;

/// Some small pages, each with its number.
pub type SmallPages = Vec<(usize, Picture)>;

/// Gives the small pages as they come. `at_work` counts the pages being decoded
/// for the window, which go first. They are read from `cache` when they were
/// made before, and kept there. It all stops when the stream is dropped.
pub fn small_pages(
    archive: Archive,
    cache: Option<PathBuf>,
    at_work: Arc<AtomicUsize>,
) -> impl Stream<Item = SmallPages> {
    let (sender, receiver) = mpsc::unbounded();
    thread::spawn(move || {
        let plan = Plan::new(&archive);
        let kept = cache.as_deref().and_then(|cache| plan.read(cache));
        if let Some(kept) = kept {
            let _ = sender.unbounded_send(plan.cut(&kept));
            return;
        }
        if let Some(sheet) = plan.make(&archive, &sender, &at_work)
            && let Some(cache) = cache
            && let Err(error) = keep(sheet, &cache)
        {
            tracing::warn!("cannot save {}: {error}", cache.display());
        }
    });
    receiver
}

/// Where each page is on the sheet that has them all. It only depends on the
/// sizes of the pages, so a sheet made before is cut in the same places.
struct Plan {
    /// The number of the page, its first row and its height.
    pages: Vec<(usize, u32, u32)>,
    rows: u32,
}

impl Plan {
    fn new(archive: &Archive) -> Self {
        let height = |page| {
            archive.page_size(page).map_or(USUAL_HEIGHT, |size| {
                let height = f64::from(size.height) * f64::from(WIDTH) / f64::from(size.width);
                (height.round() as u32).clamp(1, MOST_ROWS)
            })
        };
        Self::of((0..archive.page_count()).map(height).collect())
    }

    fn of(heights: Vec<u32>) -> Self {
        let all: u64 = heights.iter().copied().map(u64::from).sum();
        let mut every = all.div_ceil(u64::from(MOST_ROWS)).max(1) as usize;
        loop {
            let mut rows = 0_u32;
            let pages: Vec<_> = heights
                .iter()
                .copied()
                .enumerate()
                .step_by(every)
                .map(|(page, height)| {
                    let start = rows;
                    rows = rows.saturating_add(height);
                    (page, start, height)
                })
                .collect();
            if rows <= MOST_ROWS || pages.len() == 1 {
                return Self { pages, rows };
            }
            every += 1;
        }
    }

    fn read(&self, cache: &Path) -> Option<RgbaImage> {
        let sheet = image::open(cache).ok()?.into_rgba8();
        (sheet.dimensions() == (WIDTH, self.rows)).then_some(sheet)
    }

    fn cut(&self, sheet: &RgbaImage) -> SmallPages {
        let pages = self.pages.iter();
        let cut = pages.map(|(page, start, height)| {
            let page_of_sheet = imageops::crop_imm(sheet, 0, *start, WIDTH, *height);
            (*page, picture_of(page_of_sheet.to_image()))
        });
        cut.collect()
    }

    /// Makes the pages one by one, and gives them all together at the end.
    /// `None` when nobody waits for them any more.
    fn make(
        &self,
        archive: &Archive,
        sender: &UnboundedSender<SmallPages>,
        at_work: &AtomicUsize,
    ) -> Option<RgbaImage> {
        // A page that cannot be read stays grey.
        let mut sheet = RgbaImage::from_pixel(WIDTH, self.rows, Rgba([40, 44, 50, 255]));
        for (page, start, height) in &self.pages {
            while at_work.load(Ordering::Relaxed) > 0 {
                if sender.is_closed() {
                    return None;
                }
                thread::sleep(TURN);
            }
            if archive.pdf().is_some_and(Pdf::is_fragile) {
                break;
            }
            let Ok(small) = archive.page_picture(*page, WIDTH) else {
                continue;
            };
            // The page can have fewer pixels than this.
            let small = if small.dimensions() == (WIDTH, *height) {
                small
            } else {
                imageops::resize(&small, WIDTH, *height, FilterType::Triangle)
            };
            imageops::replace(&mut sheet, &small, 0, i64::from(*start));
            let page = vec![(*page, picture_of(small))];
            if sender.unbounded_send(page).is_err() {
                return None;
            }
        }
        Some(sheet)
    }
}

fn picture_of(page: RgbaImage) -> Picture {
    let (width, height) = page.dimensions();
    let page = Shown {
        width,
        height,
        rows: 0..height,
        pixels: page,
        bands: Vec::new(),
        margins: Margins::default(),
    };
    Picture::new(&page, Some(width))
}

fn keep(sheet: RgbaImage, cache: &Path) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 75)
        .encode_image(&DynamicImage::from(sheet).into_rgb8())
        .map_err(std::io::Error::other)?;
    write_to_cache(cache, &bytes)?;
    if let Some(folder) = cache.parent() {
        forget_oldest(folder, KEPT);
    }
    Ok(())
}

/// Deletes the small pages of the books read long ago.
fn forget_oldest(folder: &Path, kept: usize) {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<(SystemTime, PathBuf)> = files
        .filter(|file| file.file_name().to_string_lossy().ends_with(SMALL_PAGES))
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    files.sort();
    let many = files.len().saturating_sub(kept);
    for (_, file) in files.into_iter().take(many) {
        if let Err(error) = fs::remove_file(&file) {
            tracing::warn!("cannot delete {}: {error}", file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::Cbz;
    use crate::picture::tests::page;
    use iced::futures::StreamExt;
    use iced::futures::executor::block_on;
    use image::ImageFormat;

    fn made(archive: &Archive, cache: &Path) -> Vec<(usize, u32, u32)> {
        let idle = Arc::new(AtomicUsize::new(0));
        let pages = small_pages(archive.clone(), Some(cache.into()), idle).concat();
        let pages = block_on(pages).into_iter();
        pages
            .map(|(number, page)| (number, page.width, page.height))
            .collect()
    }

    #[test]
    fn small_pages_are_made_once_and_kept() {
        let folder = tempfile::tempdir().unwrap();
        let book = Cbz::new()
            .file("1.png", page(224, 300, ImageFormat::Png))
            .file("2.png", "broken")
            .file("3.png", page(60, 90, ImageFormat::Png))
            .save(&folder.path().join("a.cbz"));
        let archive = Archive::open(&book).unwrap();
        let cache = folder.path().join(format!("a{SMALL_PAGES}"));

        let first = made(&archive, &cache);
        assert_eq!(first, [(0, 112, 150), (2, 112, 168)]);
        assert_eq!(image::image_dimensions(&cache).unwrap(), (112, 478));
        // From the cache, with a grey page in the place of the broken one.
        let again = made(&archive, &cache);
        assert_eq!(again, [(0, 112, 150), (1, 112, 160), (2, 112, 168)]);

        // Something else has this name: it is made again.
        fs::write(&cache, "not a picture").unwrap();
        assert_eq!(made(&archive, &cache), first);
    }

    #[test]
    fn a_very_long_book_leaves_pages_out() {
        let plan = Plan::of(vec![168; 200]);
        assert_eq!((plan.pages.len(), plan.rows), (200, 33_600));
        let plan = Plan::of(vec![2_100; 300]);
        assert!(plan.rows <= MOST_ROWS && plan.pages.len() >= 25);
        assert_eq!(plan.pages[1].1, 2_100);
        let plan = Plan::of(vec![50_000, 50_000, 20]);
        assert!(plan.rows <= MOST_ROWS);
    }

    #[test]
    fn the_cache_keeps_the_last_ones_only() {
        let folder = tempfile::tempdir().unwrap();
        let day = |number: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(number * 86_400);
        for number in 1..=5 {
            let path = folder.path().join(format!("{number}{SMALL_PAGES}"));
            fs::write(&path, "x").unwrap();
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(day(number)).unwrap();
        }
        fs::write(folder.path().join("cover.jpg"), "x").unwrap();
        forget_oldest(folder.path(), 2);
        let mut left: Vec<String> = fs::read_dir(folder.path())
            .unwrap()
            .map(|file| file.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["4-pages.jpg", "5-pages.jpg", "cover.jpg"]);
    }
}
