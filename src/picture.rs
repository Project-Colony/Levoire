//! Decoding a page, at the size it is shown, within strict limits.

use crate::i18n::{t, t_with};
use fast_image_resize::{ResizeOptions, Resizer};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits, RgbaImage};
use std::io::Cursor;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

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
/// The most pixels kept once reduced, which is 160 MB.
/// shortcut: a page above this is shown a little less sharp than the screen
/// allows. Cut such pages into bands if single-picture chapters are common.
const MAX_SHOWN: f64 = 40_000_000.0;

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

/// Decodes a page and reduces it to `width` pixels. A page already narrower
/// keeps its size: enlarging it here would only cost memory.
///
/// `height` is the one the page has on the screen, which can be a pixel off
/// the exact proportion. A picture of that very size needs no resampling to be
/// drawn, which would blur small letters.
pub fn decode(bytes: &[u8], width: u32, height: Option<u32>) -> Result<RgbaImage, PageError> {
    guarded(|| decode_now(bytes, width, height))
}

/// A decoder that panics on a hostile file only loses that page.
fn guarded<T>(work: impl FnOnce() -> Result<T, PageError>) -> Result<T, PageError> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(PageError::Damaged))
}

fn decode_now(bytes: &[u8], width: u32, height: Option<u32>) -> Result<RgbaImage, PageError> {
    let (decoder, orientation, size) = decoder(bytes)?;

    let _alone = (decoder.total_bytes() > LARGE).then(|| {
        ONE_LARGE_PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    });
    let page = DynamicImage::from_decoder(decoder).map_err(page_error)?;

    let mut shown = shown_size(size, width);
    if let Some(height) = height
        && shown.width < size.width
        && shown.height.abs_diff(height) == 1
    {
        shown.height = height;
    }
    let target = if is_quarter_turn(orientation) {
        turned(shown)
    } else {
        shown
    };
    let mut page = if (target.width, target.height) == (page.width(), page.height()) {
        page
    } else {
        let mut reduced = DynamicImage::new(target.width, target.height, page.color());
        Resizer::new()
            .resize(&page, &mut reduced, &ResizeOptions::default())
            .map_err(|_| PageError::Unsupported)?;
        reduced
    };
    page.apply_orientation(orientation);
    Ok(on_white(page))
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

fn shown_size(size: PageSize, width: u32) -> PageSize {
    let (full_width, full_height) = (f64::from(size.width), f64::from(size.height));
    let wanted = f64::from(width.max(1)) / full_width;
    let largest = (MAX_SHOWN / (full_width * full_height)).sqrt();
    let scale = wanted.min(largest);
    if scale >= 1.0 {
        return size;
    }
    let reduced = |side: f64| ((side * scale).round() as u32).max(1);
    PageSize {
        width: reduced(full_width),
        height: reduced(full_height),
    }
}

/// Line art saved without a background would vanish on a dark one, so the
/// transparent parts of a page become paper.
fn on_white(page: DynamicImage) -> RgbaImage {
    let transparent = page.color().has_alpha();
    let mut page = page.into_rgba8();
    if transparent {
        for pixel in page.pixels_mut() {
            let [red, green, blue, alpha] = pixel.0;
            let blend = |channel: u8| {
                let (channel, alpha) = (u32::from(channel), u32::from(alpha));
                ((channel * alpha + 255 * (255 - alpha) + 127) / 255) as u8
            };
            pixel.0 = [blend(red), blend(green), blend(blue), 255];
        }
    }
    page
}

/// How different the pixels of an empty row can be: the noise of a JPEG.
const NOISE: u8 = 14;

/// Whether a row has a single colour. One pixel in four is enough: a line of
/// a drawing that crosses a row is wider than that once it touches it.
fn is_empty_row(row: &[u8]) -> bool {
    let mut least = [u8::MAX; 3];
    let mut most = [u8::MIN; 3];
    for pixel in row.as_chunks::<4>().0.iter().step_by(4) {
        for channel in 0..3 {
            least[channel] = least[channel].min(pixel[channel]);
            most[channel] = most[channel].max(pixel[channel]);
        }
    }
    (0..3).all(|channel| most[channel].saturating_sub(least[channel]) <= NOISE)
}

/// The empty bands that cross a page from side to side, as the rows where each
/// starts and ends. `thinnest` leaves out the space between two lines of text.
pub fn empty_bands(page: &RgbaImage, thinnest: u32) -> Vec<(u32, u32)> {
    let row_bytes = page.width() as usize * 4;
    if row_bytes == 0 {
        return Vec::new();
    }
    let mut bands = Vec::new();
    let mut start = None;
    let rows = page.as_raw().chunks_exact(row_bytes).map(is_empty_row);
    for (row, empty) in (0..).zip(rows.chain([false])) {
        match (empty, start) {
            (true, None) => start = Some(row),
            (false, Some(first)) => {
                if row - first >= thinnest {
                    bands.push((first, row));
                }
                start = None;
            }
            _ => {}
        }
    }
    bands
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

            let reduced = decode(&bytes, 40, None).unwrap();
            assert_eq!(reduced.dimensions(), (40, 60), "{format:?}");
            let Rgba([red, _, blue, alpha]) = *reduced.get_pixel(5, 30);
            assert!(red > 150 && blue < 80 && alpha == 255, "{format:?}");

            assert_eq!(decode(&bytes, 500, None).unwrap().dimensions(), (80, 120));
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
            assert_eq!(decode(&bytes, 800, None), Err(PageError::TooLarge));
        }
        assert!(size(&announced(800, 100_000)).is_ok(), "a whole chapter");
        assert_eq!(size(&announced(0, 10)), Err(PageError::Damaged));
    }

    #[test]
    fn a_broken_page_is_an_error_and_never_a_panic() {
        for format in [ImageFormat::Png, ImageFormat::WebP, ImageFormat::Gif] {
            let bytes = page(80, 120, format);
            let cut = &bytes[..bytes.len() * 2 / 3];
            assert_eq!(decode(cut, 80, None), Err(PageError::Damaged), "{format:?}");
        }
        for bytes in [&b""[..], b"not an image", b"\xff\xd8\xff\xe0cut"] {
            assert_eq!(decode(bytes, 80, None), Err(PageError::Damaged));
        }
        assert_eq!(
            decode(b"BM\0\0\0\0\0\0\0\0", 80, None),
            Err(PageError::Unsupported)
        );
    }

    #[test]
    fn a_page_gets_the_very_height_it_has_on_the_screen() {
        let bytes = page(80, 121, ImageFormat::Png);
        let height = |asked| decode(&bytes, 40, Some(asked)).unwrap().height();
        assert_eq!(decode(&bytes, 40, None).unwrap().height(), 61);
        assert_eq!(height(60), 60);
        assert_eq!(height(61), 61);
        assert_eq!(height(90), 61, "a guess made before the size was known");
        assert_eq!(decode(&bytes, 80, Some(120)).unwrap().height(), 121);
    }

    #[test]
    fn the_empty_bands_of_a_page_are_found() {
        let mut page = RgbaImage::from_pixel(40, 100, Rgba([250, 250, 250, 255]));
        for (x, y) in [(3, 20), (20, 50), (35, 55), (8, 58)] {
            for near in 0..4 {
                page.put_pixel(x + near, y, Rgba([0, 0, 0, 255]));
            }
        }
        page.put_pixel(4, 80, Rgba([245, 252, 240, 255]));
        assert_eq!(empty_bands(&page, 10), [(0, 20), (21, 50), (59, 100)]);
        assert!(empty_bands(&page, 200).is_empty());
        assert!(empty_bands(&RgbaImage::new(0, 0), 1).is_empty());
    }

    #[test]
    fn transparent_line_art_gets_a_paper_background() {
        let mut page = GrayAlphaImage::from_pixel(4, 4, LumaA([0, 0]));
        page.put_pixel(1, 1, LumaA([0, 255]));
        let shown = decode(&encode(page.into(), ImageFormat::Png), 4, None).unwrap();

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
        assert_eq!(decode(&bytes, 40, None).unwrap().dimensions(), (40, 80));
        assert_eq!(decode(&bytes, 20, None).unwrap().dimensions(), (20, 40));
    }

    #[test]
    fn a_very_long_page_stays_under_the_memory_limit() {
        let size = PageSize {
            width: 1_000,
            height: 90_000,
        };
        let shown = shown_size(size, 1_000);
        let pixels = u64::from(shown.width) * u64::from(shown.height);
        assert!(pixels <= 40_100_000, "{shown:?}");
        assert_eq!(shown_size(size, 300).width, 300);
    }
}
