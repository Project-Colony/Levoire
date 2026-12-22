//! The colour of a spine, taken from the cover.

use image::RgbaImage;

/// How many families of hues are told apart.
const HUES: usize = 24;
/// Under this difference between its strongest and weakest channel, a pixel is
/// a grey and has no hue worth counting.
const GREY: f32 = 0.12;
/// A cover with a smaller share of colour than this is a grey one.
const COLOURED_SHARE: f32 = 0.03;
/// White text on the spine has a contrast of at least 4.5.
const LIGHTEST: f32 = 1.05 / 4.5 - 0.05;
/// A black cover stays visible on a black theme.
const DARKEST: f32 = 0.02;

/// The colour that stands out on `cover`, made dark enough for white text.
pub fn dominant(cover: &RgbaImage) -> [u8; 3] {
    let mut families = [[0.0_f32; 4]; HUES];
    let mut all = [0.0_f32; 4];
    for pixel in cover.pixels() {
        let rgb = [0, 1, 2].map(|channel| f32::from(pixel.0[channel]) / 255.0);
        add(&mut all, rgb, 1.0);
        let (hue, chroma) = hue(rgb);
        if chroma > GREY {
            add(&mut families[hue], rgb, chroma);
        }
    }

    // A family is judged with its two neighbours, or a colour that sits
    // between two of them would lose to a weaker one.
    let around = |hue: usize| {
        [hue + HUES - 1, hue, hue + 1]
            .into_iter()
            .fold([0.0; 4], |sum, near| {
                std::array::from_fn(|index| sum[index] + families[near % HUES][index])
            })
    };
    let strongest = (0..HUES)
        .map(around)
        .max_by(|left, right| left[3].total_cmp(&right[3]))
        .unwrap_or_default();

    let chosen = if strongest[3] > all[3] * COLOURED_SHARE {
        strongest
    } else {
        all
    };
    let weight = chosen[3].max(f32::MIN_POSITIVE);
    legible([0, 1, 2].map(|channel| chosen[channel] / weight))
}

/// Sums colours, with their weight in the fourth place.
fn add(sum: &mut [f32; 4], rgb: [f32; 3], weight: f32) {
    for (channel, value) in rgb.into_iter().enumerate() {
        sum[channel] += value * weight;
    }
    sum[3] += weight;
}

fn hue([red, green, blue]: [f32; 3]) -> (usize, f32) {
    let strongest = red.max(green).max(blue);
    let chroma = strongest - red.min(green).min(blue);
    if chroma <= 0.0 {
        return (0, 0.0);
    }
    let sixth = if strongest == red {
        ((green - blue) / chroma).rem_euclid(6.0)
    } else if strongest == green {
        (blue - red) / chroma + 2.0
    } else {
        (red - green) / chroma + 4.0
    };
    ((sixth / 6.0 * HUES as f32) as usize % HUES, chroma)
}

/// Darkens or lightens a colour just enough, keeping its hue.
fn legible(colour: [f32; 3]) -> [u8; 3] {
    let linear = colour.map(|channel| {
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    let luminance = 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
    linear
        .map(|channel| {
            if luminance > LIGHTEST {
                channel * LIGHTEST / luminance
            } else if luminance < DARKEST {
                let white = (DARKEST - luminance) / (1.0 - luminance);
                channel + white * (1.0 - channel)
            } else {
                channel
            }
        })
        .map(|channel| {
            let encoded = if channel <= 0.003_130_8 {
                channel * 12.92
            } else {
                1.055 * channel.powf(1.0 / 2.4) - 0.055
            };
            // Rounded down, so that the limit still holds after the rounding.
            (encoded * 255.0) as u8
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn cover(colours: &[([u8; 3], u32)]) -> RgbaImage {
        let rows: Vec<[u8; 3]> = colours
            .iter()
            .flat_map(|(colour, rows)| vec![*colour; *rows as usize])
            .collect();
        RgbaImage::from_fn(10, rows.len() as u32, |_, y| {
            let [red, green, blue] = rows[y as usize];
            Rgba([red, green, blue, 255])
        })
    }

    #[test]
    fn a_colour_wins_over_a_larger_black_and_white_area() {
        let [red, green, blue] =
            dominant(&cover(&[([255; 3], 50), ([0; 3], 35), ([40, 90, 180], 15)]));
        assert!(blue > green && green > red, "{red} {green} {blue}");
        assert!(blue > 150);
    }

    #[test]
    fn a_grey_cover_gives_a_grey_spine() {
        let [red, green, blue] = dominant(&cover(&[([90; 3], 99), ([200, 0, 0], 1)]));
        assert!(red.abs_diff(green) < 12 && green.abs_diff(blue) < 12);
    }

    #[test]
    fn white_text_is_readable_on_every_spine_and_black_ones_show() {
        for colour in [
            [255, 255, 255],
            [255, 255, 0],
            [0, 255, 255],
            [217, 164, 65],
            [62, 144, 201],
            [0, 0, 0],
            [0, 0, 40],
        ] {
            let spine = dominant(&cover(&[(colour, 4)]));
            let linear = spine.map(|channel| {
                let channel = f32::from(channel) / 255.0;
                if channel <= 0.040_45 {
                    channel / 12.92
                } else {
                    ((channel + 0.055) / 1.055).powf(2.4)
                }
            });
            let luminance = 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
            assert!(1.05 / (luminance + 0.05) >= 4.5, "{colour:?}: {spine:?}");
            assert!(luminance > 0.015, "{colour:?}: {spine:?}");
        }
    }

    #[test]
    fn an_empty_picture_is_not_a_crash() {
        dominant(&RgbaImage::new(0, 0));
    }
}
