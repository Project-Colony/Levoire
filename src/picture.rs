//! Decoding a page, at the size it is shown, within strict limits.

use crate::i18n::{t, t_with};
use fast_image_resize::{ResizeOptions, Resizer};
use image::metadata::Orientation;
use image::{
    DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits, RgbImage, RgbaImage,
};
use std::io::Cursor;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The most pixels in a page. A3 scanned at 600 dpi is 70 million, a whole
/// manhwa chapter in one picture around 80 million.
const MAX_PIXELS: u64 = 100_000_000;
/// The longest side.
const MAX_SIDE: u32 = 100_000;
/// The most memory a decoded page can take before it is reduced: 100 million
/// pixels in 8-bit RGBA, half as many in 16-bit.
const MAX_DECODED: u64 = 400_000_000;
/// Above this, only one page is decoded at a time in the whole program.
const LARGE: u64 = 100_000_000;
static ONE_LARGE_PAGE: Mutex<()> = Mutex::new(());

/// Why a page cannot be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageError {
    /// The data is cut, garbled or not an image.
    Damaged,
    /// Above one of the limits.
    TooLarge,
    /// An image or a compression that Levoire does not read.
    Unsupported,
    /// Protected by a password.
    Locked,
    /// The disk failed or is gone, with the system's reason.
    Unreadable(String),
    /// A page of a PDF that takes too long to draw, or too much memory.
    #[cfg_attr(not(target_os = "linux"), expect(dead_code))]
    Dangerous,
    /// The PDF has several of them, and is not read any more.
    Refused,
}

impl PageError {
    /// What to tell the user in place of the page, in the active language.
    pub fn message(&self) -> String {
        match self {
            Self::Damaged => t("page_damaged").to_string(),
            Self::TooLarge => t("page_too_large").to_string(),
            Self::Unsupported => t("page_unsupported").to_string(),
            Self::Locked => t("page_locked").to_string(),
            Self::Unreadable(reason) => t_with("page_unreadable", &[("reason", reason)]),
            Self::Dangerous => t("page_dangerous").to_string(),
            Self::Refused => t("book_dangerous").to_string(),
        }
    }
}

/// The size of a page in its file, turned the way it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSize {
    pub width: u32,
    pub height: u32,
}

/// Reads the size of a page without decoding it. `bytes` can be only the start
/// of the file, but then a failure means nothing.
pub fn size(bytes: &[u8]) -> Result<PageSize, PageError> {
    guarded(|| {
        let (_, _, size) = decoder(bytes)?;
        Ok(size)
    })
}

/// A decoded page, or some of its rows, at the size it is shown.
#[derive(Debug, Clone)]
pub struct Shown {
    /// The size of the whole page.
    pub width: u32,
    pub height: u32,
    /// The rows that `pixels` has.
    pub rows: Range<u32>,
    pub pixels: RgbaImage,
    pub bands: Vec<Band>,
    pub margins: Margins,
}

impl Shown {
    /// Whether one empty band is the whole page.
    pub fn is_of_one_colour(&self) -> bool {
        let first = self.bands.first();
        first.is_some_and(|band| band.start == 0.0 && band.end == 1.0)
    }
}

/// Decodes a page and reduces it to `width` pixels. A page already narrower
/// keeps its size: enlarging it here would only cost memory.
pub fn decode(bytes: &[u8], width: u32) -> Result<RgbaImage, PageError> {
    guarded(|| {
        let (page, _alone) = decoded(bytes)?;
        let (width, height) = shown_size(&page, width.min(page.width()), None);
        resized(&page, (width, height), 0..height)
    })
}

/// Decodes a page to show it `width` pixels wide, more or less than it has, with
/// what its drawing tells.
///
/// `height` is the one the page has on the screen, which can be a pixel off
/// the exact proportion. A picture of that very size needs no resampling to be
/// drawn, which would blur small letters.
///
/// `rows` chooses the rows to keep from the height of the whole page. They are
/// the same, to the pixel, as those of the page reduced at once.
pub fn show(
    bytes: &[u8],
    width: u32,
    height: u32,
    rows: impl FnOnce(u32) -> Range<u32>,
) -> Result<Shown, PageError> {
    guarded(|| {
        let (page, _alone) = decoded(bytes)?;
        let (width, height) = shown_size(&page, width, Some(height));
        let wanted = rows(height);
        let end = wanted.end.clamp(1, height);
        let rows = wanted.start.min(end - 1)..end;
        Ok(Shown {
            width,
            height,
            pixels: resized(&page, (width, height), rows.clone())?,
            rows,
            bands: empty_bands(&page, THINNEST_BAND),
            margins: margins(&page),
        })
    })
}

/// The first and the last row of a page, in greys, to tell whether a drawing
/// goes on from a page to the next.
pub fn edges(bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>), PageError> {
    guarded(|| {
        let (page, _alone) = decoded(bytes)?;
        let grey = |row: u32| {
            let row = page.crop_imm(0, row, page.width(), 1).into_rgb8();
            let greys = row.pixels().map(|pixel| {
                let [red, green, blue] = pixel.0.map(u32::from);
                ((3 * red + 6 * green + blue) / 10) as u8
            });
            greys.collect()
        };
        Ok((grey(0), grey(page.height() - 1)))
    })
}

/// A decoder that panics on a hostile file only loses that page.
fn guarded<T>(work: impl FnOnce() -> Result<T, PageError>) -> Result<T, PageError> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(PageError::Damaged))
}

/// The pixels of a page the way they are shown, in 8-bit greys or colours. The
/// second value keeps the other large pages waiting.
fn decoded(bytes: &[u8]) -> Result<(DynamicImage, Option<MutexGuard<'static, ()>>), PageError> {
    let (decoder, orientation, _) = decoder(bytes)?;
    let alone = (decoder.total_bytes() > LARGE).then(|| {
        ONE_LARGE_PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    });
    let mut page = DynamicImage::from_decoder(decoder).map_err(page_error)?;
    page.apply_orientation(orientation);
    let page = match page {
        page @ (DynamicImage::ImageLuma8(_) | DynamicImage::ImageRgb8(_)) => page,
        page if page.color().has_alpha() => on_white(&page.into_rgba8()).into(),
        page if page.color().has_color() => page.into_rgb8().into(),
        page => page.into_luma8().into(),
    };
    Ok((page, alone))
}

/// How many rows of the page the filter looks at on each side of one.
const FILTER: f64 = 3.0;

/// Some rows of a page resized to `width` by `height`.
fn resized(
    page: &DynamicImage,
    (width, height): (u32, u32),
    rows: Range<u32>,
) -> Result<RgbaImage, PageError> {
    let kept = rows.end - rows.start;
    if (width, height) == (page.width(), page.height()) {
        return Ok(page.crop_imm(0, rows.start, width, kept).into_rgba8());
    }
    let step = f64::from(page.height()) / f64::from(height);
    let around = (FILTER / step.min(1.0)).ceil() as u32 + 1;
    let start = rows.start.saturating_sub(around);
    let end = (rows.end + around).min(height);
    let from = f64::from(start) * step;
    let length = (f64::from(end - start) * step).min(f64::from(page.height()) - from);
    let options = ResizeOptions::new().crop(0.0, from, f64::from(page.width()), length);
    let mut small = DynamicImage::new(width, end - start, page.color());
    Resizer::new()
        .resize(page, &mut small, &options)
        .map_err(|_| PageError::Unsupported)?;
    if start == rows.start && end == rows.end {
        return Ok(small.into_rgba8());
    }
    let above = rows.start - start;
    Ok(small.crop_imm(0, above, width, kept).into_rgba8())
}

fn decoder(bytes: &[u8]) -> Result<(impl ImageDecoder + '_, Orientation, PageSize), PageError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| PageError::Damaged)?;
    let Some(format) = reader.format() else {
        return Err(PageError::Damaged);
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);

    let mut decoder = reader.into_decoder().map_err(page_error)?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err(PageError::Damaged);
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS || decoder.total_bytes() > MAX_DECODED {
        return Err(PageError::TooLarge);
    }

    // Only JPEG keeps its orientation before the pixels. The other formats can
    // have it at the end, which would give one size from the start of the file
    // and another from the whole of it.
    let orientation = if format == ImageFormat::Jpeg {
        decoder.orientation().map_err(page_error)?
    } else {
        Orientation::NoTransforms
    };
    let stored = PageSize { width, height };
    let size = if is_quarter_turn(orientation) {
        turned(stored)
    } else {
        stored
    };
    Ok((decoder, orientation, size))
}

fn is_quarter_turn(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

fn turned(size: PageSize) -> PageSize {
    PageSize {
        width: size.height,
        height: size.width,
    }
}

/// The size of a page resized to `width`. `height` is the one it has on the
/// screen.
fn shown_size(page: &DynamicImage, width: u32, height: Option<u32>) -> (u32, u32) {
    let full = (page.width(), page.height());
    if width == full.0 {
        return full;
    }
    let width = width.max(1);
    let exact = f64::from(full.1) * f64::from(width) / f64::from(full.0);
    let exact = (exact.round() as u32).max(1);
    let height = height.filter(|height| height.abs_diff(exact) == 1);
    (width, height.unwrap_or(exact).max(1))
}

/// Line art saved without a background would vanish on a dark one, so the
/// transparent parts of a page become paper.
fn on_white(page: &RgbaImage) -> RgbImage {
    let mut opaque = RgbImage::new(page.width(), page.height());
    for (pixel, seen) in opaque.pixels_mut().zip(page.pixels()) {
        let [red, green, blue, alpha] = seen.0;
        let blend = |channel: u8| {
            let (channel, alpha) = (u32::from(channel), u32::from(alpha));
            ((channel * alpha + 255 * (255 - alpha) + 127) / 255) as u8
        };
        pixel.0 = [blend(red), blend(green), blend(blue)];
    }
    opaque
}

/// How different the pixels of an empty row can be: the noise of a JPEG.
const NOISE: u8 = 14;
/// The thinnest space between two drawings, in pixels of the file. One that
/// touches the edge of a page can be thinner: the next page can have the rest.
pub const THINNEST_BAND: u32 = 12;

/// An empty band that crosses a page from side to side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    /// Where it starts and ends, as shares of the height of the page.
    pub start: f32,
    pub end: f32,
    /// How many rows it has in the file.
    pub rows: u32,
    pub colour: [u8; 3],
}

/// The empty borders of a page, as shares of its width and of its height.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Margins {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// The colours met in a part of a page.
#[derive(Clone, Copy)]
struct Colours {
    least: [u8; 3],
    most: [u8; 3],
}

impl Colours {
    const NONE: Self = Self {
        least: [u8::MAX; 3],
        most: [u8::MIN; 3],
    };

    fn add(&mut self, pixel: &[u8]) {
        for channel in 0..3 {
            // A page in greys has one channel.
            let value = pixel[channel.min(pixel.len() - 1)];
            self.least[channel] = self.least[channel].min(value);
            self.most[channel] = self.most[channel].max(value);
        }
    }

    /// The colour, when there is only one.
    fn single(&self) -> Option<[u8; 3]> {
        let is_single =
            (0..3).all(|channel| self.most[channel].saturating_sub(self.least[channel]) <= NOISE);
        is_single.then(|| [0, 1, 2].map(|channel| self.least[channel].midpoint(self.most[channel])))
    }
}

pub fn is_near(left: [u8; 3], right: [u8; 3]) -> bool {
    (0..3).all(|channel| left[channel].abs_diff(right[channel]) <= NOISE)
}

/// The pixels of a page of [`decoded`], with the length of a row and of a pixel
/// in bytes.
fn pixels(page: &DynamicImage) -> (&[u8], usize, usize) {
    let pixel = usize::from(page.color().bytes_per_pixel());
    (page.as_bytes(), page.width() as usize * pixel, pixel)
}

/// The colour of a row that has a single one. One pixel in four is enough: a line
/// of a drawing that crosses a row is wider than that once it touches it.
fn colour_of_row(row: &[u8], pixel: usize) -> Option<[u8; 3]> {
    let mut colours = Colours::NONE;
    for seen in row.chunks_exact(pixel).step_by(4) {
        colours.add(seen);
    }
    colours.single()
}

/// The empty bands that cross a page, with at least `thinnest` rows.
pub fn empty_bands(page: &DynamicImage, thinnest: u32) -> Vec<Band> {
    let (bytes, row, pixel) = pixels(page);
    let height = page.height();
    let mut bands = Vec::new();
    // The first row of the band, and its colour.
    let mut open: Option<(u32, [u8; 3])> = None;
    let colours = bytes.chunks_exact(row).map(|row| colour_of_row(row, pixel));
    for (number, colour) in (0..).zip(colours.chain([None])) {
        if let (Some((_, band)), Some(colour)) = (open, colour)
            && is_near(band, colour)
        {
            continue;
        }
        if let Some((start, colour)) = open.take() {
            let rows = number - start;
            if rows >= thinnest || start == 0 || number == height {
                let share = |row: u32| row as f32 / height as f32;
                bands.push(Band {
                    start: share(start),
                    end: share(number),
                    rows,
                    colour,
                });
            }
        }
        open = colour.map(|colour| (number, colour));
    }
    bands
}

/// How many rows of one colour a page starts with.
pub fn empty_start(page: &RgbaImage) -> u32 {
    let mut first = None;
    let mut rows = page.as_raw().chunks_exact(page.width().max(1) as usize * 4);
    let is_drawn = |row: &[u8]| {
        let colour = colour_of_row(row, 4);
        colour.is_none_or(|colour| !is_near(colour, *first.get_or_insert(colour)))
    };
    let start = rows.position(is_drawn);
    start.map_or(page.height(), |row| row as u32)
}

/// The most that is cut on each side.
const WIDEST_MARGIN: f32 = 0.15;
/// A page that would lose more than this is left whole: it is a drawing alone on
/// a large sheet.
const MOST_CUT: f32 = 0.5;
/// What is left of the paper around the drawing.
const LEFT_OF_MARGIN: f32 = 0.01;

/// The borders of one colour around a page.
pub fn margins(page: &DynamicImage) -> Margins {
    let (bytes, row, pixel) = pixels(page);
    let (width, height) = (page.width() as usize, page.height() as usize);
    let most = |length: usize| (length as f32 * WIDEST_MARGIN) as usize;
    let count = |colours: &mut dyn Iterator<Item = Option<[u8; 3]>>| {
        let mut first = None;
        colours
            .take_while(|colour| {
                colour.is_some_and(|colour| is_near(colour, *first.get_or_insert(colour)))
            })
            .count()
    };
    let row_colour = |number: usize| colour_of_row(&bytes[number * row..][..row], pixel);
    let top = count(&mut (0..most(height)).map(row_colour));
    let bottom = count(&mut (0..most(height)).map(|number| row_colour(height - 1 - number)));
    let column_colour = |number: usize| {
        let mut colours = Colours::NONE;
        for line in (top..height - bottom).step_by(4) {
            colours.add(&bytes[line * row + number * pixel..][..pixel]);
        }
        colours.single()
    };
    let left = count(&mut (0..most(width)).map(column_colour));
    let right = count(&mut (0..most(width)).map(|number| column_colour(width - 1 - number)));

    let share = |count: usize, length: usize| count as f32 / length as f32;
    let cut = Margins {
        left: share(left, width),
        top: share(top, height),
        right: share(right, width),
        bottom: share(bottom, height),
    };
    if cut.width() * cut.height() < MOST_CUT {
        return Margins::default();
    }
    let less = |share: f32| (share - LEFT_OF_MARGIN).max(0.0);
    Margins {
        left: less(cut.left),
        top: less(cut.top),
        right: less(cut.right),
        bottom: less(cut.bottom),
    }
}

impl Margins {
    /// The share of the width of the page that is left without them.
    pub fn width(&self) -> f32 {
        1.0 - self.left - self.right
    }

    pub fn height(&self) -> f32 {
        1.0 - self.top - self.bottom
    }
}

fn page_error(error: ImageError) -> PageError {
    match error {
        ImageError::Limits(_) => PageError::TooLarge,
        ImageError::Unsupported(_) => PageError::Unsupported,
        _ => PageError::Damaged,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use image::{GrayAlphaImage, LumaA, Rgb, RgbImage, Rgba};

    /// A page in `format`: the left half red, the right half blue.
    pub fn page(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let page = RgbImage::from_fn(width, height, |x, _| {
            if x < width / 2 {
                Rgb([200, 30, 30])
            } else {
                Rgb([30, 30, 200])
            }
        });
        encode(page.into(), format)
    }

    fn encode(page: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        page.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    /// A PNG whose header announces these dimensions, with no pixels behind.
    pub fn announced(width: u32, height: u32) -> Vec<u8> {
        let mut png = page(1, 1, ImageFormat::Png);
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let mut crc = !0_u32;
        for byte in &png[12..29] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        png[29..33].copy_from_slice(&(!crc).to_be_bytes());
        png
    }

    #[test]
    fn every_page_format_is_read_and_reduced() {
        for format in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::WebP,
            ImageFormat::Gif,
        ] {
            let bytes = page(80, 120, format);
            let full = PageSize {
                width: 80,
                height: 120,
            };
            assert_eq!(size(&bytes), Ok(full), "{format:?}");

            let reduced = decode(&bytes, 40).unwrap();
            assert_eq!(reduced.dimensions(), (40, 60), "{format:?}");
            let Rgba([red, _, blue, alpha]) = *reduced.get_pixel(5, 30);
            assert!(red > 150 && blue < 80 && alpha == 255, "{format:?}");

            assert_eq!(decode(&bytes, 500).unwrap().dimensions(), (80, 120));
            let larger = show(&bytes, 200, 300, |height| 0..height).unwrap();
            assert_eq!(larger.pixels.dimensions(), (200, 300));
        }
    }

    #[test]
    fn announced_dimensions_are_refused_before_any_memory_is_taken() {
        for (width, height) in [
            (100_001, 1),
            (1, 100_001),
            (20_000, 20_000),
            (u32::MAX >> 1, u32::MAX >> 1),
        ] {
            let bytes = announced(width, height);
            assert_eq!(size(&bytes), Err(PageError::TooLarge), "{width}x{height}");
            assert_eq!(decode(&bytes, 800), Err(PageError::TooLarge));
        }
        assert!(size(&announced(800, 100_000)).is_ok(), "a whole chapter");
        assert_eq!(size(&announced(0, 10)), Err(PageError::Damaged));
    }

    #[test]
    fn a_broken_page_is_an_error_and_never_a_panic() {
        for format in [ImageFormat::Png, ImageFormat::WebP, ImageFormat::Gif] {
            let bytes = page(80, 120, format);
            let cut = &bytes[..bytes.len() * 2 / 3];
            assert_eq!(decode(cut, 80), Err(PageError::Damaged), "{format:?}");
        }
        for bytes in [&b""[..], b"not an image", b"\xff\xd8\xff\xe0cut"] {
            assert_eq!(decode(bytes, 80), Err(PageError::Damaged));
        }
        assert_eq!(
            decode(b"BM\0\0\0\0\0\0\0\0", 80),
            Err(PageError::Unsupported)
        );
    }

    fn whole(bytes: &[u8], width: u32, height: u32) -> Shown {
        show(bytes, width, height, |height| 0..height).unwrap()
    }

    #[test]
    fn a_page_gets_the_very_height_it_has_on_the_screen() {
        let bytes = page(80, 121, ImageFormat::Png);
        assert_eq!(decode(&bytes, 40).unwrap().height(), 61);
        assert_eq!(whole(&bytes, 40, 60).height, 60);
        assert_eq!(whole(&bytes, 40, 61).height, 61);
        let guess = whole(&bytes, 40, 90).height;
        assert_eq!(guess, 61, "a guess made before the size was known");
        assert_eq!(whole(&bytes, 80, 120).height, 121);
    }

    /// Something in every pixel, as in a scan.
    fn drawing(width: u32, height: u32) -> RgbImage {
        RgbImage::from_fn(width, height, |x, y| {
            let wave = |by: u32| (((x * by) ^ (y * 7)) % 251) as u8;
            Rgb([wave(3), wave(5), wave(11)])
        })
    }

    /// The pieces of a very long page are reduced at different moments. A line
    /// between two of them would show.
    #[test]
    fn some_rows_of_a_page_are_those_of_the_whole_page() {
        let bytes = encode(drawing(90, 900).into(), ImageFormat::Png);
        for width in [31, 64, 89, 90, 130, 311] {
            let page = whole(&bytes, width, 0);
            for (start, end) in [(0, 40), (33, 90), (100, 300), (290, 9_000)] {
                let part = show(&bytes, width, 0, |_| start..end).unwrap();
                assert_eq!((part.width, part.height), (page.width, page.height));
                for (x, y, seen) in part.pixels.enumerate_pixels() {
                    let expected = page.pixels.get_pixel(x, part.rows.start + y);
                    for channel in 0..4 {
                        let apart = seen.0[channel].abs_diff(expected.0[channel]);
                        assert!(apart <= 1, "{width}: {x} {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_empty_bands_of_a_page_are_found() {
        let mut page = RgbImage::from_pixel(40, 100, Rgb([250; 3]));
        for (x, y) in [(3, 20), (20, 50), (35, 55), (8, 58)] {
            for near in 0..4 {
                page.put_pixel(x + near, y, Rgb([0; 3]));
            }
        }
        page.put_pixel(4, 80, Rgb([245, 252, 240]));
        let rows = |page: &RgbImage| -> Vec<(u32, u32)> {
            let bands = empty_bands(&page.clone().into(), THINNEST_BAND);
            let row = |share: f32| (share * page.height() as f32).round() as u32;
            let bands = bands.iter();
            bands.map(|band| (row(band.start), row(band.end))).collect()
        };
        assert_eq!(rows(&page), [(0, 20), (21, 50), (59, 100)]);

        // At the edges, the next page can have the rest of a thin one.
        let mut thin = drawing(40, 100);
        for (row, x) in [0, 1, 2, 50, 51, 99].into_iter().flat_map(|row| {
            let row_of = move |x| (row, x);
            (0..40).map(row_of)
        }) {
            thin.put_pixel(x, row, Rgb([9; 3]));
        }
        assert_eq!(rows(&thin), [(0, 3), (99, 100)]);

        // White, then black: two bands.
        let halves = RgbImage::from_fn(40, 100, |_, y| Rgb([if y < 40 { 255 } else { 0 }; 3]));
        let bands = empty_bands(&halves.into(), THINNEST_BAND);
        assert_eq!((bands[0].rows, bands[1].rows), (40, 60));
        assert_eq!((bands[0].colour, bands[1].colour), ([255; 3], [0; 3]));
    }

    /// Two drawings with a white space between them, saved as people do.
    #[test]
    fn the_noise_of_a_jpeg_does_not_hide_a_band() {
        for quality in [60, 80, 95] {
            let mut page = drawing(200, 600);
            for y in 250..300 {
                for x in 0..200 {
                    page.put_pixel(x, y, Rgb([255; 3]));
                }
            }
            let mut bytes = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
                .encode_image(&page)
                .unwrap();
            let bands = whole(&bytes, 100, 300).bands;
            assert_eq!(bands.len(), 1, "{quality}: {bands:?}");
            // The blocks of 8 pixels at its edges have some of the drawing.
            assert!((34..=50).contains(&bands[0].rows), "{quality}: {bands:?}");
        }
    }

    #[test]
    fn the_borders_of_a_page_are_measured_and_bounded() {
        let framed = |left: u32, top: u32, right: u32, bottom: u32| {
            let mut page = RgbImage::from_pixel(200, 300, Rgb([252; 3]));
            for (x, y, seen) in drawing(200, 300).enumerate_pixels() {
                if (left..200 - right).contains(&x) && (top..300 - bottom).contains(&y) {
                    page.put_pixel(x, y, *seen);
                }
            }
            margins(&page.into())
        };
        let cut = framed(20, 30, 10, 0);
        let near = |share: f32, expected: f32| (share - expected).abs() < 0.001;
        assert!(near(cut.left, 0.09) && near(cut.top, 0.09), "{cut:?}");
        assert!(near(cut.right, 0.04) && near(cut.bottom, 0.0), "{cut:?}");
        assert!(near(framed(90, 0, 0, 0).left, 0.14), "15 % at most");
        assert_eq!(
            framed(60, 90, 60, 90),
            Margins::default(),
            "a small drawing alone on a large page"
        );
        assert_eq!(framed(200, 0, 0, 0), Margins::default(), "an empty page");
    }

    #[test]
    fn the_edges_of_a_page_are_its_first_and_last_rows() {
        let shades = RgbImage::from_fn(9, 40, |_, y| Rgb([y as u8; 3]));
        let (first, last) = edges(&encode(shades.into(), ImageFormat::Png)).unwrap();
        assert_eq!((first, last), (vec![0; 9], vec![39; 9]));
    }

    #[test]
    fn transparent_line_art_gets_a_paper_background() {
        let mut page = GrayAlphaImage::from_pixel(4, 4, LumaA([0, 0]));
        page.put_pixel(1, 1, LumaA([0, 255]));
        let shown = decode(&encode(page.into(), ImageFormat::Png), 4).unwrap();

        assert_eq!(*shown.get_pixel(0, 0), Rgba([255, 255, 255, 255]));
        assert_eq!(*shown.get_pixel(1, 1), Rgba([0, 0, 0, 255]));
    }

    /// Orientation 6: the camera was turned a quarter.
    #[test]
    fn a_turned_jpeg_has_the_same_size_everywhere() {
        let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut bytes = page(80, 40, ImageFormat::Jpeg);
        let mut segment = vec![0xff, 0xe1, 0, exif.len() as u8 + 2];
        segment.extend_from_slice(exif);
        bytes.splice(2..2, segment);

        let upright = PageSize {
            width: 40,
            height: 80,
        };
        assert_eq!(size(&bytes), Ok(upright));
        assert_eq!(decode(&bytes, 40).unwrap().dimensions(), (40, 80));
        assert_eq!(decode(&bytes, 20).unwrap().dimensions(), (20, 40));
    }
}
