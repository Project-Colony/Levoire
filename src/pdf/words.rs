//! The words of a page. A PDF only says where each letter goes, so the words and
//! the lines are made again from the distances between them.

use super::Text;
use hayro::hayro_interpret::font::{Glyph, GlyphRun, PositionedGlyph};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::hayro_syntax::page::Page;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, TransformExt, interpret_page,
};
use hayro::kurbo::{BezPath, Point, Rect, Vec2};

/// The most letters taken from a page.
const MOST: usize = 200_000;
/// The letters of a font have so many units in height.
const EM: f64 = 1000.0;

// All these are shares of the height of the letters.
/// The narrowest space between two words. That between two letters is smaller,
/// and that of a justified line can be quite small too.
const SPACE: f64 = 0.15;
/// A wider one is between two columns, or two cells of a table.
const COLUMN: f64 = 1.6;
/// An accent goes back over its letter. More than that is another line.
const BACK: f64 = 0.8;
/// How far a letter goes above and under the others of its line: a power, a mark.
const RAISED: f64 = 0.5;
/// Two letters this near to each other are one, made bolder.
const SAME: f64 = 0.12;
/// What is above and under the line where the letters stand.
const ABOVE: f64 = 0.8;
const UNDER: f64 = 0.22;

/// The words of a page, line by line, in the order in which they are written.
pub fn of<'a>(page: &Page<'a>, settings: &InterpreterSettings) -> Text {
    let (width, height) = page.render_dimensions();
    let bounds = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    let onto_page = page.initial_transform(true).to_kurbo();
    let cache = InterpreterCache::new();
    let mut context = Context::new(onto_page, bounds, &cache, page.xref(), settings.clone());
    let mut writer = Writer {
        bounds,
        ..Writer::default()
    };
    interpret_page(page, &mut context, &mut writer);
    writer.text
}

/// A letter on the page, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Letter {
    /// Where it starts, on the line where the letters stand.
    at: Point,
    /// How far it goes along this line.
    along: Vec2,
    /// How wide it is. The same, unless the lines go down.
    wide: Vec2,
    /// From the line to the top of the letters: its length is their height.
    up: Vec2,
}

#[derive(Default)]
struct Writer {
    bounds: Rect,
    text: Text,
    /// The last letter of the line under way.
    last: Option<Letter>,
    count: usize,
    /// The start of the last run, and its first words.
    run: Option<(Point, Vec<u32>)>,
}

impl Writer {
    fn write(&mut self, letter: Letter, words: &str) {
        let size = letter.up.hypot();
        let is_sound = size.is_finite() && size > 0.01 && letter.at.is_finite();
        if !is_sound || self.count >= MOST {
            return;
        }
        let is_space = words
            .chars()
            .all(|letter| letter.is_whitespace() || letter == '\u{a0}');
        match self.last.map(|last| gap(&last, &letter)) {
            None => {}
            Some(Gap::Line) => self.add('\n', None),
            Some(Gap::Space) if !is_space => self.add(' ', None),
            Some(_) => {}
        }
        self.last = Some(letter);
        if is_space {
            self.add(' ', None);
            return;
        }
        let place = self.place(&letter);
        for letter in words.chars().filter(|letter| !letter.is_control()) {
            self.add(letter, Some(place));
        }
    }

    fn add(&mut self, letter: char, place: Option<[u16; 4]>) {
        // One space is enough, and none at the end of a line.
        let ends_blank = self.text.text.ends_with([' ', '\n']);
        if letter == '\n' && self.text.text.ends_with(' ') {
            self.text.text.pop();
            self.text.places.pop();
        } else if letter.is_whitespace() && (ends_blank || self.text.text.is_empty()) {
            return;
        }
        self.text.text.push(letter);
        self.text.places.push(place.unwrap_or_default());
        self.count += 1;
    }

    /// The part of the page that a letter takes.
    fn place(&self, letter: &Letter) -> [u16; 4] {
        let corners = [
            letter.at + letter.up * ABOVE,
            letter.at - letter.up * UNDER,
            letter.at + letter.wide + letter.up * ABOVE,
            letter.at + letter.wide - letter.up * UNDER,
        ];
        let start = Rect::from_points(corners[0], corners[1]);
        let area = corners
            .iter()
            .fold(start, |area, corner| area.union_pt(*corner));
        let share = |place: f64, whole: f64| (place / whole * 65_535.0).clamp(0.0, 65_535.0) as u16;
        [
            share(area.x0, self.bounds.width()),
            share(area.y0, self.bounds.height()),
            share(area.x1, self.bounds.width()),
            share(area.y1, self.bounds.height()),
        ]
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Gap {
    None,
    Space,
    Line,
}

/// What is between two letters that follow each other in the file.
fn gap(last: &Letter, next: &Letter) -> Gap {
    let size = last.up.hypot().max(next.up.hypot());
    let along = last.along.normalize();
    let turns = along.dot(next.along.normalize()) < 0.95;
    let step = next.at - (last.at + last.along);
    let ahead = step.dot(along) / size;
    let aside = step.cross(along).abs() / size;
    if turns || aside > RAISED || !(-BACK..COLUMN).contains(&ahead) {
        Gap::Line
    } else if ahead > SPACE {
        Gap::Space
    } else {
        Gap::None
    }
}

/// How wide a letter is, in units of its font.
fn width_of(glyph: &Glyph<'_>) -> f64 {
    let width = match glyph {
        Glyph::Outline(glyph) => glyph.advance_width(),
        Glyph::Type3(glyph) => glyph.advance_width(),
    };
    let width = width.map_or(EM / 2.0, f64::from);
    if width.is_finite() && width > 1.0 {
        width
    } else {
        EM / 2.0
    }
}

fn words_of(glyph: &PositionedGlyph<'_>) -> String {
    match glyph.as_unicode() {
        Some(BfString::Char(letter)) => letter.to_string(),
        Some(BfString::String(words)) => words,
        None => '\u{fffd}'.to_string(),
    }
}

impl<'a> Device<'a> for Writer {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let is_down = run.writing_mode() == WritingMode::Vertical;
        let letters: Vec<(Letter, &PositionedGlyph<'_>)> = run
            .glyphs()
            .iter()
            .map(|glyph| {
                let place = props.transform * glyph.transform();
                let start = place * Point::ZERO;
                let wide = place * Point::new(width_of(glyph), 0.0) - start;
                let letter = Letter {
                    at: start,
                    along: if is_down {
                        place * Point::new(0.0, -EM) - start
                    } else {
                        wide
                    },
                    wide,
                    up: place * Point::new(0.0, EM) - start,
                };
                (letter, glyph)
            })
            .collect();
        let Some((first, _)) = letters.first() else {
            return;
        };
        // Written twice at the same place: filled then outlined, or made bolder.
        let codes: Vec<u32> = letters.iter().map(|(_, glyph)| glyph.char_code()).collect();
        let near = first.up.hypot() * SAME;
        let is_again = self
            .run
            .as_ref()
            .is_some_and(|(at, known)| at.distance(first.at) < near && *known == codes);
        self.run = Some((first.at, codes));
        if is_again {
            return;
        }
        for (letter, glyph) in &letters {
            self.write(*letter, &words_of(glyph));
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter(x: f64, y: f64) -> Letter {
        Letter {
            at: Point::new(x, y),
            along: Vec2::new(5.0, 0.0),
            wide: Vec2::new(5.0, 0.0),
            up: Vec2::new(0.0, -10.0),
        }
    }

    #[test]
    fn the_distances_make_the_words_and_the_lines() {
        let first = letter(0.0, 0.0);
        let after = |x: f64, y: f64| gap(&first, &letter(x, y));
        assert_eq!(after(5.0, 0.0), Gap::None);
        assert_eq!(after(4.0, 0.0), Gap::None, "nearer than usual");
        assert_eq!(after(5.8, -4.0), Gap::None, "a power");
        assert_eq!(after(7.5, 0.0), Gap::Space);
        assert_eq!(after(40.0, 0.0), Gap::Line, "another column");
        assert_eq!(after(0.0, 12.0), Gap::Line);
        assert_eq!(after(-30.0, 0.0), Gap::Line);
        let turned = Letter {
            along: Vec2::new(0.0, 5.0),
            ..letter(5.0, 0.0)
        };
        assert_eq!(gap(&first, &turned), Gap::Line);
    }

    #[test]
    fn spaces_are_written_once() {
        let mut writer = Writer {
            bounds: Rect::new(0.0, 0.0, 100.0, 100.0),
            ..Writer::default()
        };
        for (x, y, words) in [
            (0.0, 10.0, "a"),
            (5.0, 10.0, " "),
            (12.0, 10.0, "ﬁ"),
            (17.0, 10.0, " "),
            (0.0, 30.0, "b"),
        ] {
            writer.write(letter(x, y), words);
        }
        writer.write(letter(f64::NAN, 0.0), "x");
        assert_eq!(writer.text.text, "a ﬁ\nb");
        assert_eq!(writer.text.places.len(), writer.text.text.chars().count());
        // From 0 to 5 across, and from 22 to 32.2 down.
        assert_eq!(writer.text.places[4], [0, 14_417, 3_276, 21_102]);
    }
}
