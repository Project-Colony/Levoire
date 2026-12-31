//! What comes over the page of a novel: its buttons, the search and the notes.

use super::links::Note;
use super::{Change, Choice, OpenNovel};
use crate::buttons::{self, Shown};
use crate::i18n::{t, t_with};
use crate::library::Bookmark;
use crate::reading::controls::{at_the_bottom, with_key};
use crate::reading::{Action, FIELD, Message, Panel, Reader};
use crate::wording;
use colony_ui::Typography;
use colony_ui::theme::Palette;
use iced::widget::{Column, column, container, row, scrollable, text, text_input};
use iced::{Center, Element, Fill, Font, Length, Padding};

const LESS: &str = "\u{f068}";
const MORE: &str = "\u{f067}";
const LINE_HEIGHT: &str = "\u{f034}";
const COLUMN: &str = "\u{f035}";
const JUSTIFIED: &str = "\u{f039}";
const LEFT: &str = "\u{f036}";
const FONT: &str = "\u{f031}";
const PLAY: &str = "\u{f04b}";
const FIND: &str = "\u{f002}";
const CONTENTS: &str = "\u{f02d}";
const BEFORE: &str = "\u{f053}";
const NEXT: &str = "\u{f054}";
const CLOSE: &str = "\u{f00d}";

/// What a change made, in a few words.
pub fn told(change: Change, choice: Choice) -> String {
    let rank = |value: f32, known: &[f32]| known.iter().position(|known| *known == value);
    match change {
        Change::Larger | Change::Smaller | Change::UsualSize => {
            let percent = format!("{:.0}", choice.size * 100.0);
            t_with("novel_size", &[("percent", &percent)])
        }
        Change::Line => {
            let rank = rank(choice.line, &super::LINES).unwrap_or(1);
            let keys = [
                "novel_line_1",
                "novel_line_2",
                "novel_line_3",
                "novel_line_4",
            ];
            t(keys[rank]).to_string()
        }
        Change::Column => {
            let rank = rank(choice.column, &super::COLUMNS).unwrap_or(1);
            t(["novel_column_1", "novel_column_2", "novel_column_3"][rank]).to_string()
        }
        Change::Justified if choice.is_justified() => t("novel_justified").to_string(),
        Change::Justified => t("novel_left").to_string(),
        Change::Serif if choice.is_serif => t("novel_serif").to_string(),
        Change::Serif => t("novel_window_font").to_string(),
    }
}

/// The buttons under the page.
pub fn bar<'a>(reader: &'a Reader, typo: &Typography, shown: Shown) -> Element<'a, Message> {
    let choice = reader.novel_choice();
    let glyph = |glyph, key: &str, name: &str, selected, action| {
        let name = with_key(name, key);
        buttons::glyph(typo, glyph, name, selected, Message::Do(action), shown)
    };
    let change = |drawing, key: &str, name: &str, selected, change| {
        glyph(drawing, key, name, selected, Action::Novel(change))
    };
    let percent = format!("{:.0}", choice.size * 100.0);
    let percent = t_with("novel_percent", &[("percent", &percent)]);
    let usual = Message::Do(Action::Novel(Change::UsualSize));
    let size = row![
        change(
            LESS,
            "Ctrl+-",
            "control_letters_smaller",
            false,
            Change::Smaller
        ),
        buttons::named(
            typo,
            buttons::choice(typo, &percent, false, usual, shown),
            with_key("control_letters_usual", "Ctrl+0"),
        ),
        change(
            MORE,
            "Ctrl++",
            "control_letters_larger",
            false,
            Change::Larger
        ),
    ]
    .spacing(2)
    .align_y(Center);
    let (align, name) = if choice.is_justified() {
        (JUSTIFIED, "control_left")
    } else {
        (LEFT, "control_justified")
    };
    let serif = if choice.is_serif {
        "control_window_font"
    } else {
        "control_serif"
    };
    let look = row![
        change(LINE_HEIGHT, "H", "control_line_height", false, Change::Line),
        change(COLUMN, "W", "control_column_width", false, Change::Column),
        change(align, "J", name, false, Change::Justified),
        change(FONT, "S", serif, false, Change::Serif),
        glyph(PLAY, "A", "control_steady", false, Action::Steady),
    ]
    .spacing(2)
    .align_y(Center);
    let place = buttons::choice(
        typo,
        &reader.page_numbers().unwrap_or_default(),
        matches!(reader.panel, Some(Panel::GoTo(_))),
        Message::Do(Action::Show(Panel::GoTo(String::new()))),
        shown,
    );
    let is_finding = matches!(reader.panel, Some(Panel::Find));
    let has_contents = reader
        .novel()
        .is_some_and(|open| !open.novel.contents.is_empty());
    let find = row![
        buttons::named(typo, place, with_key("control_go_to_percent", "G")),
        glyph(
            FIND,
            "Ctrl+F",
            "control_find",
            is_finding,
            Action::Show(Panel::Find)
        ),
    ]
    .push(has_contents.then(|| glyph(CONTENTS, "C", "control_contents", false, Action::Contents)))
    .spacing(2)
    .align_y(Center);
    let bar = row![size, look, find, reader.last_buttons(typo, shown)]
        .spacing(14)
        .align_y(Center);
    let bar = container(bar.wrap().vertical_spacing(4))
        .padding(6)
        .style(move |_| buttons::card(shown));
    at_the_bottom(bar.into(), 20.0)
}

/// The field of the search with how many places it found.
pub fn find_card<'a>(reader: &'a Reader, typo: &Typography) -> Element<'a, Message> {
    let in_novel = reader.novel().and_then(OpenNovel::find);
    let in_novel = in_novel.map(|find| (find.query.as_str(), find.state(), find.matches.len()));
    let in_document = || {
        let find = reader.find()?;
        Some((find.query.as_str(), find.state(), find.found.len()))
    };
    let (query, state, count) = in_novel.or_else(in_document).unwrap_or_default();
    // Beside the count and the three buttons, or above them in a window without the
    // room for all.
    let beside = reader.size.width - 56.0 - 224.0 * typo.scale;
    let width = if beside > 110.0 * typo.scale {
        beside.min(230.0 * typo.scale)
    } else {
        (reader.size.width - 90.0).max(60.0)
    };
    let field = text_input(t("novel_find_hint"), query)
        .id(FIELD)
        .on_input(Message::Typed)
        .on_submit(Message::Submit)
        .size(typo.sz(13))
        .font(typo.regular)
        .padding([7, 10])
        .width(width)
        .style(buttons::field_style);
    let state = text(state)
        .size(typo.sz(12))
        .font(typo.regular)
        .color(Palette::TEXT_MUTED());
    let has_found = count > 0;
    let step = |glyph, name, key: &str, forward| {
        let go = Message::Do(Action::NextMatch(forward));
        buttons::glyph(typo, glyph, with_key(name, key), false, go, 1.0)
    };
    row![field, state]
        .push(has_found.then(|| step(BEFORE, "control_match_before", t("key_shift_f3"), false)))
        .push(has_found.then(|| step(NEXT, "control_match_next", "F3", true)))
        .push(close(typo, Action::Show(Panel::Find)))
        .spacing(8)
        .align_y(Center)
        .wrap()
        .vertical_spacing(4)
        .into()
}

fn close<'a>(typo: &Typography, action: Action) -> Element<'a, Message> {
    buttons::glyph(
        typo,
        CLOSE,
        t("action_close"),
        false,
        Message::Do(action),
        1.0,
    )
}

/// A note, with a way to its place.
pub fn note_card<'a>(
    reader: &'a Reader,
    note: &'a Note,
    typo: &Typography,
) -> Element<'a, Message> {
    let size = typo.sz(16) * reader.novel_choice().size.clamp(0.8, 1.4);
    let font = reader.novel_font().unwrap_or(typo.regular);
    let lines = note
        .paragraphs
        .iter()
        .map(|words| text(words).size(size).font(font).width(Fill).into());
    let words = Column::with_children(lines)
        .spacing(8)
        .padding(Padding::ZERO.right(12));
    let height = (reader.size.height * 0.4).max(80.0);
    let go = Action::GoToSpot(note.spot);
    column![
        container(scrollable(words).height(Length::Shrink)).max_height(height),
        row![
            buttons::choice(typo, t("novel_note_in_book"), false, Message::Do(go), 1.0),
            iced::widget::space().width(Fill),
            close(typo, Action::Show(Panel::FootNote(note.clone()))),
        ]
        .align_y(Center),
    ]
    .spacing(10)
    .into()
}

impl Reader {
    /// The name of the part that the reader is in, in the contents.
    pub(in crate::reading) fn part_of_novel(&self) -> Option<&str> {
        let open = self.novel()?;
        Some(&open.novel.entry_at(open.spot)?.title)
    }

    /// Where a place of the book is, in words: "Le départ, 12 %".
    pub fn told_place(&self, position: crate::reader::Position) -> Option<String> {
        let open = self.novel()?;
        let spot = open.novel.spot_at(position);
        let percent = wording::percent(open.novel.share(spot));
        Some(match open.novel.entry_at(spot) {
            Some(entry) => t_with(
                "novel_place",
                &[("part", &entry.title), ("percent", &percent)],
            ),
            None => t_with("novel_percent", &[("percent", &percent)]),
        })
    }

    /// The font of the text.
    pub fn novel_font(&self) -> Option<Font> {
        Some(self.novel()?.layout()?.setting.face.font())
    }

    /// All the bookmarks of the novel, to paste in a file.
    pub fn notes_as_markdown(&self) -> String {
        let name = self.novel().and_then(|open| open.novel.title.as_deref());
        let name = name.unwrap_or(&self.book.title);
        let author = self.book.author.as_deref();
        let marks = self.bookmarks.iter().map(|mark| {
            let place = self.told_place(mark.place.position);
            markdown_of(&place.unwrap_or_default(), mark)
        });
        let title = match author {
            Some(author) => format!("# {name}\n\n{author}\n"),
            None => format!("# {name}\n"),
        };
        title + &marks.collect::<String>()
    }
}

fn markdown_of(place: &str, mark: &Bookmark) -> String {
    let mut words = format!("\n## {place}\n");
    if !mark.sentence.is_empty() {
        words += &format!("\n> {}\n", mark.sentence);
    }
    if !mark.note.is_empty() {
        words += &format!("\n{}\n", mark.note);
    }
    words
}
