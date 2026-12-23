//! The pages as pictures, whether the book has a file for each or draws them.

use super::Archive;
use crate::pdf::Pdf;
use crate::picture::{self, Band, Margins, PageError, PageSize, Shown, THINNEST_BAND};
use image::{DynamicImage, RgbaImage};
use std::ops::Range;

/// A page of a PDF has no pixels. Its size is told in tenths of a point.
const TENTHS: f32 = 10.0;
/// The width at which its empty lines are looked for.
const LOOKED_AT: u32 = 800;
/// Above this height, that costs more than it gives.
const TOO_HIGH: u32 = 24_000;
/// The space between two lines of text, at that width.
const BETWEEN_LINES: u32 = 3;

impl Archive {
    /// The size of a page before anything is enlarged.
    pub fn page_size(&self, page: usize) -> Result<PageSize, PageError> {
        if let Some(pdf) = self.pdf() {
            let (width, height) = pdf.size(page);
            let tenths = |side: f32| (side * TENTHS).round().max(1.0) as u32;
            return Ok(PageSize {
                width: tenths(width),
                height: tenths(height),
            });
        }
        let size = self.page_head(page).and_then(|head| picture::size(&head));
        match size {
            // The start was not enough: the size comes after a long description.
            Err(PageError::Damaged) => self.page(page).and_then(|bytes| picture::size(&bytes)),
            size => size,
        }
    }

    /// A whole page, `width` pixels wide or less.
    pub fn page_picture(&self, page: usize, width: u32) -> Result<RgbaImage, PageError> {
        match self.pdf() {
            Some(pdf) => whole(pdf, page, width),
            None => picture::decode(&self.page(page)?, width),
        }
    }

    /// Some rows of a page as it is on the screen: see [`picture::show`].
    pub fn show_page(
        &self,
        page: usize,
        width: u32,
        height: u32,
        rows: impl FnOnce(u32) -> Range<u32>,
    ) -> Result<Shown, PageError> {
        match self.pdf() {
            Some(pdf) => drawn(pdf, page, (width, height), rows(height)),
            None => picture::show(&self.page(page)?, width, height, rows),
        }
    }
}

fn whole(pdf: &Pdf, page: usize, width: u32) -> Result<RgbaImage, PageError> {
    let (page_width, page_height) = pdf.size(page);
    let height = (width as f32 * page_height / page_width).round().max(1.0) as u32;
    part(pdf, page, (width, height), 0..height)
}

fn part(
    pdf: &Pdf,
    page: usize,
    size: (u32, u32),
    rows: Range<u32>,
) -> Result<RgbaImage, PageError> {
    let count = rows.end - rows.start;
    let pixels = pdf.draw(page, size, rows)?;
    RgbaImage::from_raw(size.0, count, pixels).ok_or(PageError::Damaged)
}

fn drawn(
    pdf: &Pdf,
    page: usize,
    (width, height): (u32, u32),
    rows: Range<u32>,
) -> Result<Shown, PageError> {
    let pixels = part(pdf, page, (width, height), rows.clone())?;
    let (page_width, page_height) = pdf.size(page);
    let is_long = page_height / page_width * LOOKED_AT as f32 > TOO_HIGH as f32;
    let (bands, margins) = if is_long {
        (Vec::new(), Margins::default())
    } else {
        look(whole(pdf, page, LOOKED_AT)?.into())
    };
    Ok(Shown {
        width,
        height,
        rows,
        pixels,
        bands,
        margins,
    })
}

/// The empty lines of a page, so that a step never cuts a line of text, and its
/// margins.
fn look(page: DynamicImage) -> (Vec<Band>, Margins) {
    let page = DynamicImage::from(page.into_luma8());
    let bands = picture::empty_bands(&page, BETWEEN_LINES).into_iter();
    // A step only stops in a band that would do between two drawings.
    let as_between_drawings = |band: Band| Band {
        rows: band.rows * (THINNEST_BAND / BETWEEN_LINES),
        ..band
    };
    (
        bands.map(as_between_drawings).collect(),
        picture::margins(&page),
    )
}
