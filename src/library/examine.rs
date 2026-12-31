//! Reading what the shelves show of one book: its title, how many pages it
//! has, its cover and the colour of its spine.

use super::{colour, natural};
use crate::archive::{self, Archive, BookError, ComicInfo, Opened, PageKey, unpack};
use crate::epub::Novel;
use crate::picture::{self, PageError, PageSize};
use image::RgbaImage;
use image::codecs::jpeg::JpegEncoder;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// A cover is drawn at most this large, with a screen that doubles pixels.
const COVER_WIDTH: u32 = 400;
/// The width over the height of a cover on its shelf. The rest of the page is
/// cut: a manhwa can start with a very long one and a volume with a double one.
const PROPORTION: f64 = 0.7;
/// From this height over width, a page has several drawings.
const LONG: f64 = 1.9;
/// How the name of the small pages of a book ends.
pub const SMALL_PAGES: &str = "-pages.jpg";
/// How many pages are tried until one can be decoded.
const TRIED_PAGES: usize = 3;

/// What the shelves show of a book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub pages: usize,
    /// The file is damaged, and lost some of its pages.
    pub is_partial: bool,
    pub title: Option<String>,
    pub number: Option<String>,
    pub volume: Option<String>,
    /// Whether a cover could be made.
    pub cover: bool,
    /// The colour of the spine, unless the cover has none.
    pub colour: Option<[u8; 3]>,
    /// For a novel, how many letters it has. Its `pages` are its chapters.
    pub letters: Option<u64>,
    pub author: Option<String>,
    /// The series that the file names, with its number in `volume`.
    pub series: Option<String>,
}

/// What one reading of the file gives, with the table of its pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Examined {
    pub facts: Facts,
    pub pages: Vec<PageKey>,
    /// See [`Archive::contents_key`].
    pub pages_key: u64,
}

/// The cover of a file, named after its contents: it is found again when the
/// file moves, and a file that changes gets a new one.
pub fn cover_path(covers: &Path, size: u64, fingerprint: u32) -> PathBuf {
    covers.join(format!("{size:x}-{fingerprint:08x}.jpg"))
}

/// The small pages of a book, next to its cover.
pub fn small_pages_path(cover: &Path) -> PathBuf {
    let name = cover.file_stem().unwrap_or_default().to_string_lossy();
    cover.with_file_name(format!("{name}{SMALL_PAGES}"))
}

/// Makes the cover of a series from a page of one of its books. `from` is the
/// line of a strip that is at the top of the window.
pub fn cover_from(
    book: &Path,
    page: usize,
    from: Option<f64>,
) -> Result<(Vec<u8>, Option<[u8; 3]>), PageError> {
    let failed = |error: BookError| PageError::Unreadable(error.message());
    let archive = Archive::open(book).map_err(failed)?;
    if page >= archive.page_count() {
        return Err(PageError::Damaged);
    }
    let picture = cover_of(&archive, page, from)?;
    let bytes = encode(&picture).map_err(|error| PageError::Unreadable(error.to_string()))?;
    Ok((bytes, colour::dominant(&picture)))
}

pub fn examine(book: &Path, cover: &Path) -> Result<Examined, BookError> {
    let _turn = archive::is_packed(book).then(unpack::turn);
    // One at a time: each has a process with memory of its own.
    let _alone = archive::is_document(book).then(|| {
        static ONE_DOCUMENT: Mutex<()> = Mutex::new(());
        ONE_DOCUMENT.lock().unwrap_or_else(PoisonError::into_inner)
    });
    let archive = match archive::open(book, None, &|| true)? {
        Opened::Pictures(archive) => archive,
        Opened::Text(novel) => return examine_novel(&novel, cover),
    };
    let info = archive.info();
    let picture = make_cover(&archive, &info)?;
    let colour = picture.as_ref().and_then(colour::dominant);
    let has_cover = picture.is_some();
    keep(picture, cover);

    Ok(Examined {
        pages_key: archive.contents_key(),
        facts: Facts {
            pages: archive.page_count(),
            is_partial: archive.is_partial(),
            title: info.title,
            number: info.number,
            volume: info.volume,
            cover: has_cover,
            colour,
            letters: None,
            author: None,
            series: None,
        },
        pages: archive.page_keys(),
    })
}

fn keep(picture: Option<RgbaImage>, cover: &Path) {
    if let Some(picture) = picture
        && let Err(error) = save(&picture, cover)
    {
        // The next start sees that the file is missing and makes it again.
        tracing::warn!("cannot save the cover {}: {error}", cover.display());
    }
}

fn examine_novel(novel: &Novel, cover: &Path) -> Result<Examined, BookError> {
    let archive = &novel.archive;
    let picture = novel.cover.as_ref().map(|file| {
        let bytes = archive.picture(file)?;
        cut_cover(picture::size(&bytes)?, None, |width| {
            picture::decode(&bytes, width)
        })
    });
    let picture = match picture {
        Some(Ok(picture)) => Some(picture),
        Some(Err(PageError::Unreadable(reason))) => return Err(BookError::Unreadable(reason)),
        Some(Err(error)) => {
            tracing::info!("no cover from {:?}: {error:?}", novel.cover);
            None
        }
        None => None,
    };
    let colour = picture.as_ref().and_then(colour::dominant);
    let has_cover = picture.is_some();
    keep(picture, cover);
    let files = novel.chapters.iter().map(|chapter| &chapter.file);
    Ok(Examined {
        facts: Facts {
            pages: novel.chapters.len(),
            is_partial: novel.is_partial,
            title: novel.title.clone(),
            number: None,
            volume: novel.number.clone(),
            cover: has_cover,
            colour,
            letters: Some(novel.length()),
            author: novel.author.clone(),
            series: novel.series.clone(),
        },
        pages: files.map(|file| archive.file_key(file)).collect(),
        pages_key: archive.contents_key(),
    })
}

/// `None` when none of the first pages can be decoded. A disk that fails is an
/// error, so that the book is examined again later.
fn make_cover(archive: &Archive, info: &ComicInfo) -> Result<Option<RgbaImage>, BookError> {
    let count = archive.page_count();
    let marked = info.cover.filter(|page| *page < count);
    // The notice of a translation team is not a cover, when there is a choice.
    let (notices, first): (Vec<usize>, Vec<usize>) =
        (0..count.min(TRIED_PAGES)).partition(|page| is_notice(archive.page_name(*page)));
    for page in marked.into_iter().chain(first).chain(notices) {
        match cover_of(archive, page, None) {
            Ok(cover) => return Ok(Some(cover)),
            Err(PageError::Unreadable(reason)) => return Err(BookError::Unreadable(reason)),
            Err(PageError::Dangerous) => {
                tracing::warn!("no cover: page {} is dangerous", archive.page_name(page));
                break;
            }
            Err(error) => {
                tracing::info!("no cover from {}: {error:?}", archive.page_name(page));
            }
        }
    }
    Ok(None)
}

fn is_notice(name: &str) -> bool {
    let name = natural::fold(name);
    ["credit", "banner", "notice", "recruit"]
        .iter()
        .any(|word| name.contains(word))
}

fn cover_of(archive: &Archive, page: usize, from: Option<f64>) -> Result<RgbaImage, PageError> {
    let size = archive.page_size(page)?;
    if archive.pdf().is_some() && size.width > size.height {
        return Ok(cover_of_slide(&archive.page_picture(page, COVER_WIDTH)?));
    }
    cut_cover(size, from, |width| archive.page_picture(page, width))
}

/// The first page of a presentation has its title from side to side: it is whole on
/// the cover, and its own colour goes on above and under it.
fn cover_of_slide(slide: &RgbaImage) -> RgbaImage {
    let (width, height) = slide.dimensions();
    let cover_height = (f64::from(width) / PROPORTION).round() as u32;
    let edge = *slide.get_pixel(width - 1, 0);
    let mut cover = RgbaImage::from_pixel(width, cover_height, edge);
    let top = cover_height.saturating_sub(height) / 3;
    image::imageops::replace(&mut cover, slide, 0, i64::from(top));
    cover
}

/// Cuts a cover out of a page: from this line on, or where it looks best.
/// `decoded` gives the page at a width.
fn cut_cover(
    size: PageSize,
    from: Option<f64>,
    decoded: impl FnOnce(u32) -> Result<RgbaImage, PageError>,
) -> Result<RgbaImage, PageError> {
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    let kept_width = width.min(height * PROPORTION);
    let page_width = (width * f64::from(COVER_WIDTH) / kept_width).ceil();
    let page = decoded(page_width as u32)?;

    let (width, height) = page.dimensions();
    let kept_width = width
        .min((f64::from(height) * PROPORTION).round() as u32)
        .max(1);
    let kept_height = height
        .min((f64::from(kept_width) / PROPORTION).round() as u32)
        .max(1);
    // The middle of a wide page.
    let left = (width - kept_width) / 2;
    // The first drawing of a long one, which can start with an empty space.
    let top = match picture::empty_start(&page) {
        _ if from.is_some() => {
            let line = from.unwrap_or_default().clamp(0.0, 1.0) * f64::from(height);
            (line as u32).min(height - kept_height)
        }
        start if start > 0 && height > kept_height => start.min(height - kept_height),
        _ if f64::from(height) > f64::from(width) * LONG => 0,
        _ => (height - kept_height) / 2,
    };
    Ok(image::imageops::crop_imm(&page, left, top, kept_width, kept_height).to_image())
}

fn save(picture: &RgbaImage, path: &Path) -> io::Result<()> {
    write(path, &encode(picture)?)
}

fn encode(picture: &RgbaImage) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let rgb = image::DynamicImage::ImageRgba8(picture.clone()).into_rgb8();
    JpegEncoder::new_with_quality(&mut bytes, 88)
        .encode_image(&rgb)
        .map_err(io::Error::other)?;
    Ok(bytes)
}

/// Writes a file of the cache. An interrupted write leaves no half of it: it has
/// another name first.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static WRITTEN: AtomicU64 = AtomicU64::new(0);

    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // Two copies of a book share a cover and can be examined at the same time.
    let turn = WRITTEN.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("{turn}.tmp"));
    let written = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::Cbz;
    use crate::picture::tests::page;
    use image::ImageFormat;

    fn cover_of(bytes: &[u8], from: Option<f64>) -> Result<RgbaImage, PageError> {
        cut_cover(picture::size(bytes)?, from, |width| {
            picture::decode(bytes, width)
        })
    }

    #[test]
    fn a_book_gives_its_facts_and_a_cover() {
        let folder = tempfile::tempdir().unwrap();
        let info = "<ComicInfo><Title>Le départ</Title><Number>4</Number></ComicInfo>";
        let book = Cbz::new()
            .file("ComicInfo.xml", info)
            .file("1.jpg", "broken")
            .file("2.jpg", page(800, 1200, ImageFormat::Jpeg))
            .save(&folder.path().join("a.cbz"));
        let cover = folder.path().join("covers").join("a.jpg");

        let Examined { facts, pages, .. } = examine(&book, &cover).unwrap();

        assert_eq!(facts.pages, 2);
        assert_eq!(pages[1].name, "2.jpg");
        assert_eq!(facts.title.as_deref(), Some("Le départ"));
        assert_eq!(facts.number.as_deref(), Some("4"));
        assert!(facts.cover, "the second page is the cover");
        assert!(facts.colour.is_some());
        assert_eq!(image::image_dimensions(&cover).unwrap(), (400, 571));
        assert_eq!(fs::read_dir(cover.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn the_cover_is_the_page_the_file_names() {
        let folder = tempfile::tempdir().unwrap();
        let info = "<ComicInfo><Pages><Page Image=\"1\" Type=\"FrontCover\"/></Pages></ComicInfo>";
        let book = Cbz::new()
            .file("ComicInfo.xml", info)
            .file("1.png", page(10, 14, ImageFormat::Png))
            .file("2.png", page(20, 28, ImageFormat::Png))
            .save(&folder.path().join("a.cbz"));
        let cover = folder.path().join("a.jpg");

        examine(&book, &cover).unwrap();
        assert_eq!(image::image_dimensions(&cover).unwrap(), (20, 28));
    }

    #[test]
    fn a_notice_is_a_cover_only_when_there_is_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let cover = folder.path().join("a.jpg");
        let notice = || Cbz::new().file("00 Crédits.png", page(10, 14, ImageFormat::Png));
        let path = folder.path().join("a.cbz");

        examine(&notice().save(&path), &cover).unwrap();
        assert_eq!(image::image_dimensions(&cover).unwrap(), (10, 14));
        let book = notice().file("01.png", page(20, 28, ImageFormat::Png));
        examine(&book.save(&path), &cover).unwrap();
        assert_eq!(image::image_dimensions(&cover).unwrap(), (20, 28));
    }

    #[test]
    fn the_cover_of_a_strip_skips_the_empty_space_above_the_drawing() {
        let strip = RgbaImage::from_fn(100, 2_000, |x, y| {
            let drawn = y >= 700 && x % 40 < 20;
            image::Rgba(if drawn { [0, 0, 0, 255] } else { [255; 4] })
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        strip.write_to(&mut bytes, ImageFormat::Png).unwrap();
        let bytes = bytes.into_inner();
        let cover = cover_of(&bytes, None).unwrap();
        assert_eq!(cover.get_pixel(1, 0).0, [0, 0, 0, 255]);
        // The reader chose another line.
        let cover = cover_of(&bytes, Some(0.3)).unwrap();
        assert_eq!(cover.get_pixel(1, 90).0, [255; 4]);
        assert_eq!(cover.get_pixel(1, 110).0, [0, 0, 0, 255]);
        assert_eq!(cover_of(&bytes, Some(1.0)).unwrap().height(), 143);
    }

    #[test]
    fn a_slide_is_whole_on_its_cover() {
        let slide = RgbaImage::from_fn(400, 225, |x, _| {
            image::Rgba(if x < 20 {
                [9, 9, 9, 255]
            } else {
                [200, 100, 50, 255]
            })
        });
        let cover = cover_of_slide(&slide);
        assert_eq!(cover.dimensions(), (400, 571));
        assert_eq!(cover.get_pixel(5, 0).0, [200, 100, 50, 255]);
        assert_eq!(cover.get_pixel(5, 200).0, [9, 9, 9, 255]);
        assert_eq!(cover.get_pixel(5, 500).0, [200, 100, 50, 255]);
    }

    #[test]
    fn a_book_without_a_readable_page_has_no_cover() {
        let folder = tempfile::tempdir().unwrap();
        let book = Cbz::new()
            .file("1.jpg", "broken")
            .save(&folder.path().join("a.cbz"));
        let cover = folder.path().join("a.jpg");

        assert!(!examine(&book, &cover).unwrap().facts.cover);
        assert!(!cover.exists());
    }

    #[test]
    fn very_long_and_very_wide_pages_are_cropped() {
        let cover = |width, height| {
            cover_of(&page(width, height, ImageFormat::Png), None)
                .unwrap()
                .dimensions()
        };
        assert_eq!(cover(800, 9000), (400, 571));
        assert_eq!(cover(3000, 2000), (400, 571));
        assert_eq!(cover(70, 100), (70, 100), "a small page is not enlarged");
    }
}
