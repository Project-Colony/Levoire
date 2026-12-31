//! Where every line of a chapter is, for a width and a size of letters.
//!
//! The whole chapter is laid out once, away from the window, and only the places
//! of the lines are kept. The letters are placed again for the paragraphs that
//! show: a chapter of two million of them would fill the memory.

use super::fonts::{self, Face};
use crate::epub::{Align, Block, Chapter, Kind, Look};
use crate::picture::PageSize;
use cosmic_text::{Attrs, Buffer, Metrics, Shaping, Wrap};
use iced::Color;
use iced::advanced::graphics::text::{Version, cosmic_text, font_system};
use std::ops::Range;
use std::thread;
use std::time::{Duration, Instant};

/// Lines with fewer letters than this are not justified: there would be holes
/// between the words.
const JUSTIFIED: f32 = 25.0;
/// A picture leaves room for some words in the window.
const TALLEST_PICTURE: f32 = 0.82;

/// How long a layout takes the fonts, and how long it leaves them.
const WORK: Duration = Duration::from_millis(6);
const REST: Duration = Duration::from_millis(1);

/// All that changes the place of a line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub width: f32,
    /// The room for a picture: that of a screen of text.
    pub height: f32,
    /// The size of the letters, and of a line next to it.
    pub size: f32,
    pub line: f32,
    pub is_justified: bool,
    pub face: Face,
    pub link: Color,
    /// The fonts that are loaded: one that comes late changes the lines.
    pub fonts: Version,
}

impl Setting {
    /// With the fonts and the colours of now. The column is no wider than `room`.
    pub fn new(room: f32, height: f32, choice: super::Choice, size: f32) -> Self {
        let mut system = font_system()
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let face = Face::new(&mut system, choice.is_serif);
        let width = (choice.column * size * face.letter_width()).min(room);
        Self {
            width: width.round().max(1.0),
            height: height.round().max(1.0),
            size,
            line: choice.line,
            is_justified: choice.is_justified(),
            face,
            link: super::draw::link_color(),
            fonts: system.version(),
        }
    }

    fn line_height(&self) -> f32 {
        (self.size * self.line).round()
    }
}

#[derive(Debug)]
pub struct Layout {
    pub setting: Setting,
    pub blocks: Vec<Placed>,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub top: f32,
    pub height: f32,
    pub x: f32,
    pub width: f32,
    /// A picture is one line without words.
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    /// From the top of the block.
    pub top: f32,
    pub height: f32,
    /// The first byte of the block on it.
    pub start: usize,
}

/// How a block is written.
struct Dress {
    size: f32,
    line: f32,
    is_bold: bool,
    is_indented: bool,
    /// The least space before and after it.
    above: f32,
    below: f32,
    x: f32,
    width: f32,
}

fn dress(block: &Block, before: Option<&Block>, setting: &Setting) -> Dress {
    let em = setting.size;
    let line = setting.line_height();
    let step = (em * 1.7).min(setting.width / 12.0) * f32::from(block.steps);
    let mut dress = Dress {
        size: em,
        line,
        is_bold: false,
        is_indented: false,
        above: if block.has_gap { line } else { 0.0 },
        below: 0.0,
        x: step.round(),
        width: (setting.width - step * if block.is_quoted { 2.0 } else { 1.0 }).round(),
    };
    match &block.kind {
        Kind::Paragraph => {
            let is_with =
                |before: &Block| (before.steps, before.is_quoted) == (block.steps, block.is_quoted);
            let follows =
                before.is_some_and(|before| before.kind == Kind::Paragraph && is_with(before));
            let is_usual = block.align == Align::Usual;
            dress.is_indented = follows && is_usual && !block.has_gap;
            if !follows || !is_usual {
                dress.above = dress.above.max(em * 0.8);
            }
        }
        Kind::Heading(level) => {
            let larger = [1.6, 1.4, 1.2, 1.1, 1.0, 1.0][usize::from(level.clamp(&1, &6) - 1)];
            dress.size = em * larger;
            dress.line = (dress.size * 1.3).round();
            dress.is_bold = true;
            dress.above = em * 2.2;
            dress.below = em * 1.1;
        }
        Kind::Item(_) => dress.above = dress.above.max(em * 0.35),
        Kind::Picture { .. } => (dress.above, dress.below) = (em, em),
        Kind::Break => (dress.above, dress.below) = (em * 1.1, em * 1.1),
        Kind::Code => {
            dress.size = em * 0.85;
            dress.line = (dress.size * 1.45).round();
            (dress.above, dress.below) = (em * 0.8, em * 0.8);
        }
        Kind::Row => dress.above = dress.above.max(em * 0.4),
    }
    dress
}

/// How many bytes are written before the text of a block.
fn prefix(dress: &Dress, setting: &Setting) -> usize {
    if dress.is_indented {
        setting.face.indent().len()
    } else {
        0
    }
}

/// Places the letters of a block.
fn shaped(
    block: &Block,
    dress: &Dress,
    setting: &Setting,
    system: &mut cosmic_text::FontSystem,
) -> Buffer {
    let metrics = Metrics::new(dress.size, dress.line);
    let usual = setting.face.attributes(dress.is_bold, false);
    let attributes = |look: Look, is_link: bool| -> Attrs<'static> {
        let mut attributes = if look.code {
            fonts::code()
        } else {
            setting
                .face
                .attributes(dress.is_bold || look.bold, look.italic)
        };
        if look.small {
            attributes = attributes.metrics(Metrics::new(dress.size * 0.75, dress.line));
        }
        if is_link {
            let [r, g, b, a] = setting.link.into_rgba8();
            attributes = attributes.color(cosmic_text::Color::rgba(r, g, b, a));
        }
        attributes
    };
    let indent = dress
        .is_indented
        .then(|| (setting.face.indent(), usual.clone()));
    let runs = block.runs.iter().map(|run| {
        let words = &block.text[run.range.clone()];
        (words, attributes(run.look, run.link.is_some()))
    });
    let can_justify = setting.is_justified
        && dress.width > dress.size * JUSTIFIED
        && matches!(block.kind, Kind::Paragraph | Kind::Item(_));
    let align = match block.align {
        Align::Center => Some(cosmic_text::Align::Center),
        Align::Right => Some(cosmic_text::Align::Right),
        Align::Usual if matches!(block.kind, Kind::Break) => Some(cosmic_text::Align::Center),
        Align::Usual => can_justify.then_some(cosmic_text::Align::Justified),
    };
    let mut buffer = Buffer::new_empty(metrics);
    buffer.set_size(system, Some(dress.width), None);
    buffer.set_wrap(system, Wrap::WordOrGlyph);
    let spans = indent.into_iter().chain(runs);
    buffer.set_rich_text(system, spans, &usual, Shaping::Advanced, align);
    buffer
}

/// The place in the text of a block where each of its written lines starts: a
/// block can have several, cut by the author.
fn starts(text: &str) -> Vec<usize> {
    let cuts = text.match_indices('\n').map(|(at, _)| at + 1);
    std::iter::once(0).chain(cuts).collect()
}

fn lines(block: &Block, buffer: &Buffer, prefix: usize) -> Vec<Line> {
    let starts = starts(&block.text);
    let runs = buffer.layout_runs();
    runs.map(|run| {
        let first = run.glyphs.iter().map(|glyph| glyph.start).min();
        let before = if run.line_i == 0 { prefix } else { 0 };
        let start = starts.get(run.line_i).copied().unwrap_or(block.text.len());
        Line {
            top: run.line_top,
            height: run.line_height,
            start: start + first.unwrap_or(0).saturating_sub(before),
        }
    })
    .collect()
}

/// The size of a picture in the column. A small one, such as an ornament, is not
/// enlarged.
fn picture(size: Option<PageSize>, width: f32, setting: &Setting) -> (f32, f32) {
    let Some(size) = size.filter(|size| size.width > 0 && size.height > 0) else {
        return (width, setting.line_height() * 2.0);
    };
    let (natural, tall) = (size.width as f32, size.height as f32);
    let most = (setting.height * TALLEST_PICTURE).max(60.0);
    let scale = (width / natural).min(most / tall).min(1.0);
    (
        (natural * scale).round().max(1.0),
        (tall * scale).round().max(1.0),
    )
}

/// Lays a chapter out. It can take a second for the longest ones, and stops once
/// `is_wanted` says no. `size_of` gives the size of a picture.
pub fn lay_out(
    chapter: &Chapter,
    setting: Setting,
    size_of: &dyn Fn(&str) -> Option<PageSize>,
    is_wanted: &dyn Fn() -> bool,
) -> Option<Layout> {
    let mut blocks: Vec<Placed> = Vec::with_capacity(chapter.blocks.len());
    let mut since = Instant::now();
    let mut end = 0.0_f32;
    let mut below = 0.0;
    for (index, block) in chapter.blocks.iter().enumerate() {
        if !is_wanted() {
            return None;
        }
        // The window cannot write while the fonts are taken.
        if since.elapsed() > WORK {
            thread::sleep(REST);
            since = Instant::now();
        }
        let before = index.checked_sub(1).map(|index| &chapter.blocks[index]);
        let dress = dress(block, before, &setting);
        let space = if index == 0 {
            0.0
        } else {
            dress.above.max(below)
        };
        let top = (end + space).round();
        let mut placed = Placed {
            top,
            height: 0.0,
            x: dress.x,
            width: dress.width,
            lines: Vec::new(),
        };
        if let Kind::Picture { file, .. } = &block.kind {
            let (width, height) = picture(size_of(file), dress.width, &setting);
            placed.x = (dress.x + (dress.width - width) / 2.0).round();
            (placed.width, placed.height) = (width, height);
        } else {
            // For one paragraph at a time: the window writes with it too.
            let mut system = font_system()
                .write()
                .unwrap_or_else(|error| error.into_inner());
            let buffer = shaped(block, &dress, &setting, system.raw());
            drop(system);
            placed.lines = lines(block, &buffer, prefix(&dress, &setting));
            placed.height = placed.lines.iter().map(|line| line.height).sum();
        }
        if placed.lines.is_empty() {
            placed.height = placed.height.max(dress.line);
            placed.lines.push(Line {
                top: 0.0,
                height: placed.height,
                start: 0,
            });
        }
        end = placed.top + placed.height;
        below = dress.below;
        blocks.push(placed);
    }
    Some(Layout {
        setting,
        blocks,
        height: end,
    })
}

/// A line with its block, and its place in the chapter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub block: usize,
    pub start: usize,
    pub top: f32,
    pub bottom: f32,
}

impl Layout {
    fn rows_of(&self, block: usize) -> impl DoubleEndedIterator<Item = Row> {
        let placed = &self.blocks[block];
        placed.lines.iter().map(move |line| Row {
            block,
            start: line.start,
            top: placed.top + line.top,
            bottom: placed.top + line.top + line.height,
        })
    }

    /// The first line that ends after this place.
    pub fn row_after(&self, y: f32) -> Option<Row> {
        let first = self
            .blocks
            .partition_point(|placed| placed.top + placed.height <= y);
        (first..self.blocks.len())
            .flat_map(|block| self.rows_of(block))
            .find(|row| row.bottom > y)
    }

    /// The first line that starts there or further.
    pub fn row_from(&self, y: f32) -> Option<Row> {
        let first = self
            .blocks
            .partition_point(|placed| placed.top + placed.height <= y);
        (first..self.blocks.len())
            .flat_map(|block| self.rows_of(block))
            .find(|row| row.top >= y)
    }

    /// The line with this place of a block.
    pub fn row_of(&self, block: usize, at: usize) -> Option<Row> {
        let block = block.min(self.blocks.len().checked_sub(1)?);
        let mut rows = self.rows_of(block);
        let first = rows.next();
        rows.rfind(|row| row.start <= at).or(first)
    }

    /// The blocks between two heights.
    pub fn between(&self, from: f32, to: f32) -> Range<usize> {
        let first = self
            .blocks
            .partition_point(|placed| placed.top + placed.height <= from);
        let last = self.blocks.partition_point(|placed| placed.top < to);
        first..last.max(first)
    }

    /// The letters of a block, to draw them.
    pub fn letters(&self, chapter: &Chapter, block: usize) -> Letters {
        let content = &chapter.blocks[block];
        let before = block.checked_sub(1).map(|index| &chapter.blocks[index]);
        let dress = dress(content, before, &self.setting);
        let mut system = font_system()
            .write()
            .unwrap_or_else(|error| error.into_inner());
        Letters {
            buffer: std::sync::Arc::new(shaped(content, &dress, &self.setting, system.raw())),
            prefix: prefix(&dress, &self.setting),
            starts: starts(&content.text),
            size: dress.size,
        }
    }
}

/// The letters of a block in their places.
#[derive(Debug, Clone)]
pub struct Letters {
    pub buffer: std::sync::Arc<Buffer>,
    prefix: usize,
    starts: Vec<usize>,
    pub size: f32,
}

/// A part of a line, from the corner of its block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub x: f32,
    pub width: f32,
    /// Where the letters stand.
    pub base: f32,
    pub top: f32,
    pub height: f32,
}

impl Letters {
    /// Where a part of the text is, a piece for each line.
    pub fn parts(&self, range: Range<usize>) -> Vec<Part> {
        let mut parts = Vec::new();
        for run in self.buffer.layout_runs() {
            let start = self.start_of(run.line_i);
            let glyphs = run.glyphs.iter().filter(|glyph| {
                let from = start + glyph.start as isize;
                let to = start + glyph.end as isize;
                from < range.end as isize && to > range.start as isize
            });
            let (from, to) = glyphs.fold((f32::MAX, f32::MIN), |(from, to), glyph| {
                (from.min(glyph.x), to.max(glyph.x + glyph.w))
            });
            if from < to {
                parts.push(Part {
                    x: from,
                    width: to - from,
                    base: run.line_y,
                    top: run.line_top,
                    height: run.line_height,
                });
            }
        }
        parts
    }

    /// The place in the text that is under a point of the block. `None` beside the
    /// letters.
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let mut runs = self.buffer.layout_runs();
        let run = runs.find(|run| (run.line_top..run.line_top + run.line_height).contains(&y))?;
        let mut glyphs = run.glyphs.iter();
        let glyph = glyphs.find(|glyph| (glyph.x..glyph.x + glyph.w).contains(&x))?;
        usize::try_from(self.start_of(run.line_i) + glyph.start as isize).ok()
    }

    /// The place in the text of the first letter of a written line. The space
    /// before the first one is not in the text.
    fn start_of(&self, line: usize) -> isize {
        let before = if line == 0 { self.prefix } else { 0 };
        let start = self.starts.get(line).copied().unwrap_or_default();
        start as isize - before as isize
    }
}
