use super::layout::{Layout, Setting, lay_out};
use super::{COLUMNS, Choice, Goal, LINES, OpenNovel};
use crate::epub::tests::novel;
use crate::epub::{Novel, Spot};
use std::sync::Arc;

/// The same numbers each time, spread enough for a test.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963);
        (self.0 >> 33) as usize % most
    }
}

fn setting(width: f32, choice: Choice) -> Setting {
    Setting::new(width, 600.0, choice, 18.0 * choice.size)
}

fn laid(novel: &Novel, chapter: usize, setting: Setting) -> Layout {
    lay_out(&novel.chapters[chapter], setting, &|_| None, &|| true).unwrap()
}

/// A chapter with paragraphs of all lengths, and something of everything.
fn long(paragraphs: usize) -> String {
    let mut body = String::from("<h1>Un</h1>");
    for number in 0..paragraphs {
        let words = "La pluie tombait sur les toits de la ville. ".repeat(number % 7 + 1);
        body += &format!("<p>{number} {words}<a href='#n'>{number}</a></p>");
        match number % 15 {
            3 => body += "<hr/>",
            5 => body += "<ul><li>Un</li><li>Deux points<br/>sur deux lignes</li></ul>",
            7 => {
                body +=
                    "<blockquote><p>Une citation un peu longue, sur deux lignes.</p></blockquote>"
            }
            9 => body += "<img src='x.png'/>",
            11 => body += "<pre>  a\n\n  b</pre>",
            13 => body += "<h2>Suite</h2>",
            _ => {}
        }
    }
    body
}

#[test]
fn the_lines_of_a_chapter_follow_each_other() {
    let novel = novel(&[&long(60)]);
    for width in [120.0, 333.0, 640.0] {
        let layout = laid(&novel, 0, setting(width, Choice::default()));
        let mut end = 0.0;
        for (index, placed) in layout.blocks.iter().enumerate() {
            assert!(placed.top >= end, "block {index}");
            assert!(
                placed.x >= 0.0 && placed.x + placed.width <= width + 0.5,
                "block {index}"
            );
            let mut before = None;
            for line in &placed.lines {
                assert!(
                    before.is_none_or(|start| start < line.start),
                    "block {index}"
                );
                before = Some(line.start);
            }
            end = placed.top + placed.height;
        }
        assert_eq!(layout.height, end);
    }
}

/// Each place is on the line that says it, and the line is found from above.
#[test]
fn a_place_and_its_line_go_together() {
    let novel = novel(&[&long(60)]);
    let layout = laid(&novel, 0, setting(300.0, Choice::default()));
    let mut y = 0.0;
    let mut count = 0;
    while let Some(row) = layout.row_after(y) {
        assert_eq!(layout.row_of(row.block, row.start), Some(row));
        assert_eq!(layout.row_from(row.top), Some(row));
        y = row.bottom;
        count += 1;
    }
    assert!(count > 200);
    assert_eq!(layout.row_from(y), None);
}

#[test]
fn the_letters_of_a_part_are_where_a_point_finds_them() {
    let novel = novel(&[
        "<p>Avant</p><p>Un <b>mot</b> et la suite du texte, plus long qu'une ligne.<br/>Fin</p>",
    ]);
    let layout = laid(&novel, 0, setting(180.0, Choice::default()));
    let chapter = &novel.chapters[0];
    let letters = layout.letters(chapter, 1);
    let text = &chapter.blocks[1].text;
    for words in ["Un", "mot", "suite", "Fin"] {
        let start = text.find(words).unwrap();
        let parts = letters.parts(start..start + words.len());
        assert_eq!(parts.len(), 1, "{words}");
        let part = parts[0];
        let found = letters.at(part.x + 1.0, part.top + 3.0);
        assert_eq!(found, Some(start), "{words}");
    }
    assert!(
        letters.parts(0..text.len()).len() >= 3,
        "a part for each line"
    );
    assert_eq!(letters.at(-5.0, 3.0), None);
}

/// The reader stays on the same words, whatever the size of the window and of the
/// letters was meanwhile.
#[test]
fn two_hundred_changes_of_size_leave_the_place_where_it_was() {
    let novel = Arc::new(novel(&[&long(20)]));
    let mut dice = Dice(7);
    let mut open = OpenNovel::new(novel.clone(), Spot::default(), 0);
    let usual = Arc::new(laid(&novel, 0, setting(500.0, Choice::default())));
    open.layouts.insert(0, usual.clone());
    open.goal = Goal::Top;
    open.settle(600.0);
    open.scroll = 1_345.0;
    open.note_place();
    let (spot, scroll) = (open.spot, open.scroll);

    for _ in 0..200 {
        let choice = Choice {
            size: 0.6 + dice.roll(20) as f32 / 10.0,
            line: LINES[dice.roll(LINES.len())],
            column: COLUMNS[dice.roll(COLUMNS.len())],
            is_justified: Some(dice.roll(2) == 0),
            is_serif: dice.roll(2) == 0,
        };
        let layout = laid(&novel, 0, setting(80.0 + dice.roll(700) as f32, choice));
        let row = layout.row_of(spot.block, spot.at).unwrap();
        open.layouts.insert(0, Arc::new(layout));
        open.settle(600.0);
        assert_eq!(open.spot, spot);
        assert!(row.top <= open.scroll + 0.5 && open.scroll < row.bottom);
    }
    open.layouts.insert(0, usual);
    open.settle(600.0);
    assert!((open.scroll - scroll).abs() < 1.0);
}

#[test]
fn a_choice_out_of_reason_is_brought_back() {
    let odd = Choice {
        size: f32::NAN,
        line: 40.0,
        column: -3.0,
        ..Choice::default()
    };
    assert_eq!(odd.sound(), Choice::default());
    let huge = Choice {
        size: 90.0,
        ..Choice::default()
    };
    assert_eq!(huge.sound().size, super::SIZES.1);
}

/// A chapter of two million letters does not take the memory with it, and can be
/// given up.
#[test]
fn a_very_long_chapter_is_laid_out_and_can_be_given_up() {
    let words = format!("<p>{}</p>", "La pluie tombait sur la ville. ".repeat(20));
    let novel = novel(&[&words.repeat(300)]);
    let layout = laid(&novel, 0, setting(500.0, Choice::default()));
    assert!(layout.blocks.len() == 300 && layout.height > 60_000.0);
    let left = std::cell::Cell::new(5);
    let is_wanted = || left.replace(left.get().max(1) - 1) > 0;
    let setting = setting(500.0, Choice::default());
    assert!(lay_out(&novel.chapters[0], setting, &|_| None, &is_wanted).is_none());
}
