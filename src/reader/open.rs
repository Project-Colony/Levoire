//! Opening a book and learning the size of its pages, off the window's thread.

use super::{Direction, Mode};
use crate::archive::{Archive, BookError};
use crate::picture::{self, PageError, PageSize};
use iced::futures::Stream;
use iced::futures::channel::mpsc;
use std::path::PathBuf;
use std::thread;

/// How many pages are looked at to choose the mode.
const SAMPLED_PAGES: usize = 12;
/// Sizes are sent in groups: each one makes the window lay the pages out again.
const GROUP: usize = 32;
/// The proportion, height over width, from which a page is part of a strip. A
/// printed page is around 1.5.
const LONG_PAGE: f64 = 1.9;

/// A book ready to be read.
#[derive(Debug, Clone)]
pub struct OpenBook {
    pub archive: Archive,
    /// What the shape of the pages suggests. The user's choice for the series
    /// comes first.
    pub mode: Mode,
    /// What `ComicInfo.xml` says, if it does.
    pub direction: Option<Direction>,
}

/// Opens a book, reads its description and guesses the mode.
pub async fn open(path: PathBuf) -> Result<OpenBook, BookError> {
    tokio::task::spawn_blocking(move || {
        let archive = Archive::open(&path)?;
        let direction = archive.info().direction;
        let mode = guess_mode(&sample(&archive));
        Ok(OpenBook {
            archive,
            mode,
            direction,
        })
    })
    .await
    // A panic in a decoder: the file is hostile or damaged.
    .unwrap_or(Err(BookError::Damaged))
}

/// The size of every page, in groups, starting with the page `first` where the
/// reader is. The reading of the file stops when the stream is dropped.
pub fn page_sizes(
    archive: Archive,
    first: usize,
) -> impl Stream<Item = Vec<(usize, Result<PageSize, PageError>)>> {
    let (sender, receiver) = mpsc::unbounded();
    let count = archive.page_count();
    let first = first.min(count);
    thread::spawn(move || {
        let pages: Vec<usize> = (first..count).chain(0..first).collect();
        for group in pages.chunks(GROUP) {
            let sizes = group
                .iter()
                .map(|page| (*page, page_size(&archive, *page)))
                .collect();
            if sender.unbounded_send(sizes).is_err() {
                return;
            }
        }
    });
    receiver
}

fn page_size(archive: &Archive, page: usize) -> Result<PageSize, PageError> {
    let size = archive
        .page_head(page)
        .and_then(|head| picture::size(&head));
    match size {
        // The start was not enough: the size comes after a long description.
        Err(PageError::Damaged) => archive.page(page).and_then(|bytes| picture::size(&bytes)),
        size => size,
    }
}

/// Sizes of pages spread over the book. The first and last ones are often
/// covers or credits of another shape, so they are left out when there are
/// enough others.
fn sample(archive: &Archive) -> Vec<PageSize> {
    let count = archive.page_count();
    let pages = if count > 4 { 1..count - 1 } else { 0..count };
    let step = pages.len().div_ceil(SAMPLED_PAGES).max(1);
    pages
        .step_by(step)
        .filter_map(|page| page_size(archive, page).ok())
        .collect()
}

/// A manhwa is cut into pictures that are very long, or that have one width
/// and all sorts of heights. The pages of a printed book look alike.
fn guess_mode(sizes: &[PageSize]) -> Mode {
    if sizes.is_empty() {
        return Mode::Page;
    }
    let ratio = |size: &PageSize| f64::from(size.height) / f64::from(size.width);
    let mut ratios: Vec<f64> = sizes.iter().map(ratio).collect();
    ratios.sort_by(f64::total_cmp);
    let (shortest, longest) = (ratios[0], ratios[ratios.len() - 1]);

    let widths = || sizes.iter().map(|size| f64::from(size.width));
    let one_width = widths().fold(0.0, f64::max) <= widths().fold(f64::MAX, f64::min) * 1.02;
    let uneven = sizes.len() >= 4 && one_width && longest >= shortest * 1.5;

    if ratios[ratios.len() / 2] >= LONG_PAGE || uneven {
        Mode::Strip
    } else {
        Mode::Page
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

    fn guess(sizes: &[(u32, u32)]) -> Mode {
        let sizes: Vec<_> = sizes
            .iter()
            .map(|(width, height)| PageSize {
                width: *width,
                height: *height,
            })
            .collect();
        guess_mode(&sizes)
    }

    #[test]
    fn the_shape_of_the_pages_gives_the_mode() {
        assert_eq!(guess(&[(800, 12_000)]), Mode::Strip);
        assert_eq!(guess(&[(720, 1_600); 6]), Mode::Strip);
        assert_eq!(
            guess(&[(800, 1_200), (800, 640), (800, 1_280), (800, 900)]),
            Mode::Strip,
            "one width, uneven heights"
        );

        assert_eq!(guess(&[(1_000, 1_500); 6]), Mode::Page);
        assert_eq!(
            guess(&[
                (1_000, 1_500),
                (2_000, 1_500),
                (1_000, 1_500),
                (1_010, 1_500)
            ]),
            Mode::Page,
            "a double page"
        );
        assert_eq!(guess(&[]), Mode::Page);
    }

    #[test]
    fn a_book_opens_with_its_mode_and_direction() {
        let folder = tempfile::tempdir().unwrap();
        let strip = page(40, 400, ImageFormat::Png);
        let path = Cbz::new()
            .file(
                "ComicInfo.xml",
                "<ComicInfo><Manga>YesAndRightToLeft</Manga></ComicInfo>",
            )
            .file("1.png", strip.clone())
            .file("2.png", strip)
            .save(&folder.path().join("a.cbz"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();

        let book = runtime.block_on(open(path)).unwrap();
        assert_eq!(book.mode, Mode::Strip);
        assert_eq!(book.direction, Some(Direction::RightToLeft));

        let missing = runtime.block_on(open(folder.path().join("none.cbz")));
        assert_eq!(missing.unwrap_err(), BookError::Missing);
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

        let groups: Vec<_> = block_on(page_sizes(archive, 30).collect());
        assert_eq!(groups.len(), 2);
        let sizes: Vec<_> = groups.into_iter().flatten().collect();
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
    }
}
