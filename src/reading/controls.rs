//! What comes over the page from its edges, and leaves with the pointer.

use super::contents::contents;
use super::document::password_card;
use super::draw::{QUIET_WORDS, WORDS, failed_pages, page_view};
use super::{
    Action, FIELD, Message, Panel, Reader, Stage, Zoom, novel, words_about_next, words_at_end,
};
use crate::buttons::{self, Shown};
use crate::i18n::{t, t_with};
use crate::library::Library;
use crate::reader::{Direction, Fit, Mode, Reading};
use crate::wording;
use colony_ui::Typography;
use colony_ui::theme::Palette;
use iced::time::Instant;
use iced::widget::{
    Column, button, column, container, image, pin, row, scrollable, space, stack, text, text_input,
};
use iced::{Center, ContentFit, Element, Fill, Length, Padding};

const BACK: &str = "\u{f060}";
const LESS: &str = "\u{f068}";
const MORE: &str = "\u{f067}";
const PREVIOUS: &str = "\u{f053}";
const NEXT: &str = "\u{f054}";
const BOOKMARK: &str = "\u{f02e}";
const LIST: &str = "\u{f03a}";
const WHOLE_SCREEN: &str = "\u{f0293}";
const REMOVE: &str = "\u{f00d}";
const TWO_PAGES: &str = "\u{f05da}";
const SHIFT: &str = "\u{f0ec}";
const MARGINS: &str = "\u{f125}";
const PLAY: &str = "\u{f04b}";
const COVER: &str = "\u{f03e}";
const CONTENTS: &str = "\u{f02d}";
const FIND: &str = "\u{f002}";
const RETURN: &str = "\u{f0e2}";
const FORWARD: &str = "\u{f01e}";

/// The open book with what is over it.
pub fn view<'a>(
    reader: &'a Reader,
    library: &'a Library,
    typo: Typography,
    now: Instant,
) -> Element<'a, Message> {
    let page = page_view(reader, library, typo, now);
    if !reader.is_whole() || reader.whole.is_moving(now) {
        return page;
    }
    let mut layers = stack![page];
    if let Stage::Failed(error) = &reader.stage {
        let title = wording::full_name(reader.series(library), reader.book());
        let back = buttons::secondary(&typo, t("offer_shelves"), Message::Do(Action::Close));
        let card = failure(title, error.message(), &typo).push(
            row![retry(&typo), back]
                .spacing(10)
                .wrap()
                .vertical_spacing(8)
                .align_x(Center),
        );
        return layers
            .push(container(card).center(Fill).padding(24))
            .width(Fill)
            .height(Fill)
            .into();
    }
    if let Stage::Locked(locked) = &reader.stage {
        let title = wording::full_name(reader.series(library), reader.book());
        let card = password_card(title, locked, &typo);
        return layers
            .push(container(card).center(Fill).padding(24))
            .width(Fill)
            .height(Fill)
            .into();
    }
    for (bounds, number, error) in failed_pages(reader) {
        let title = t_with("reading_page", &[("page", &number.to_string())]);
        let words = failure(title, error.message(), &typo).push(retry(&typo));
        let words = container(words)
            .center(Fill)
            .padding(12)
            .clip(true)
            .width(bounds.width)
            .height(bounds.height);
        layers = layers.push(pin(words).x(bounds.x).y(bounds.y));
    }
    let shown = reader.controls.value(now);
    // Page by page, the line at the bottom can widen.
    let is_strip = reader.is_text() || reader.mode() == Some(Mode::Strip);
    let margin = match (shown > 0.0, is_strip) {
        (true, true) => 124.0,
        (true, false) => 138.0,
        (false, _) if reader.wide.is_there() && !is_strip => 78.0,
        (false, _) => 54.0,
    };
    if shown > 0.0 {
        layers = layers
            .push(top_bar(reader, library, &typo, shown))
            // Page by page, the wide line takes its place.
            .push((is_strip || !reader.wide.is_there()).then(|| bottom_bar(reader, &typo, shown)));
    }
    let mut messages = column![].spacing(8).align_x(Center);
    let mut margin = margin;
    if let Some(word) = &reader.word {
        messages = messages.push(word_card(word, reader.size.width, &typo));
    }
    if let Some(panel) = &reader.panel {
        let panel = self::panel(reader, panel, &typo);
        if reader.has_note_above() {
            let panel = container(panel).center_x(Fill).padding([54, 16]);
            layers = layers.push(panel);
        } else {
            messages = messages.push(panel);
        }
    } else {
        if let Some(proposal) = &reader.proposal {
            messages = messages.push(self::proposal(reader, library, proposal, &typo));
        }
        if reader.is_past_end() {
            // Page by page, what comes next has a page of its own, unless the question
            // about an image is there too.
            let is_alone = reader.proposal.is_none();
            let words = offer(reader, library, true, is_alone, &typo);
            if is_alone {
                layers = layers.push(container(words).center(Fill).padding(24));
            } else {
                messages = messages.push(words);
            }
        } else if let Some(forward) = reader.offer {
            // A strip leaves a space at its end: the offer is written there,
            // unless something else takes it.
            let is_free = shown == 0.0 && reader.proposal.is_none();
            let is_in_space = forward && is_strip && is_free && !reader.is_text();
            if is_in_space {
                margin = reader.size.height / 12.0;
            }
            messages = messages.push(offer(reader, library, forward, is_in_space, &typo));
        }
    }
    layers
        .push(at_the_bottom(messages.into(), margin))
        .width(Fill)
        .height(Fill)
        .into()
}

/// What went wrong, in the dark around the pages.
fn failure<'a>(title: String, reason: String, typo: &Typography) -> Column<'a, Message> {
    let title = text(title)
        .size(typo.sz(17))
        .font(typo.bold)
        .color(WORDS)
        .center();
    let reason = text(reason)
        .size(typo.sz(14))
        .font(typo.regular)
        .color(WORDS)
        .center();
    column![title, reason, space().height(4)]
        .spacing(10)
        .align_x(Center)
        .max_width(520.0 * typo.scale)
}

fn retry<'a>(typo: &Typography) -> Element<'a, Message> {
    buttons::primary(typo, t("reading_retry"), Message::Do(Action::Retry))
}

fn word_card<'a>(word: &'a super::Word, window: f32, typo: &Typography) -> Element<'a, Message> {
    let widest = 560.0 * typo.scale;
    // Beside long words, the button would have no room left.
    let is_long = word.button.as_ref().is_some_and(|(key, _)| {
        let lines = word.text.lines();
        let widths = lines.map(|line| wording::width(line, typo.sz(13), typo.regular));
        let words = widths.fold(0.0, f32::max);
        let button = wording::width(t(key), typo.sz(12), typo.regular) + 20.0;
        words + button + 14.0 + 28.0 > widest.min(window - 32.0)
    });
    let text = text(&word.text).size(typo.sz(13)).font(typo.regular);
    let button = word
        .button
        .as_ref()
        .map(|(key, action)| buttons::choice(typo, t(key), true, Message::Do(action.clone()), 1.0));
    let content: Element<'a, Message> = if is_long {
        column![text].push(button).spacing(8).into()
    } else {
        row![text].push(button).spacing(14).align_y(Center).into()
    };
    container(content)
        .padding([8, 14])
        .max_width(widest)
        .style(|_| buttons::card(1.0))
        .into()
}

pub(super) fn at_the_bottom<'a>(
    content: Element<'a, Message>,
    margin: f32,
) -> Element<'a, Message> {
    container(content)
        .align_x(Center)
        .align_bottom(Fill)
        .width(Fill)
        .padding(iced::Padding::from([12, 16]).bottom(margin))
        .into()
}

fn top_bar<'a>(
    reader: &'a Reader,
    library: &'a Library,
    typo: &Typography,
    shown: Shown,
) -> Element<'a, Message> {
    let back = buttons::glyph_and_word(
        typo,
        BACK,
        t("reading_back"),
        Message::Do(Action::Close),
        shown,
    );
    let (book, _) = reader.chapter_in_the_middle();
    let name = wording::full_name(reader.series(library), book);
    // Around the name: the way back, the two arrows and the edges.
    let around = if reader.is_text() {
        let arrows = [false, true].map(|forward| reader.next_to(reader.book.id, library, forward));
        let arrows = arrows.iter().filter(|next| next.book.is_some()).count();
        165.0 + 45.0 * arrows as f32
    } else {
        290.0
    };
    let taken = around + if reader.is_secret() { 100.0 } else { 0.0 };
    let room = (reader.size.width - taken * typo.scale).max(80.0);
    let fits = |name: &String| wording::width(name, typo.sz(13), typo.bold) <= room;
    // The number says more than the start of the name of the series.
    let title = [name.clone(), wording::name(book), wording::short_name(book)]
        .into_iter()
        .find(fits)
        .unwrap_or_else(|| wording::fitted(&name, typo.sz(13), typo.bold, room));
    // Where the reader is in a novel, in the room that is left.
    let part = reader.part_of_novel().and_then(|part| {
        let left = room - wording::width(&title, typo.sz(13), typo.bold) - 10.0;
        let part = wording::fitted(part, typo.sz(12), typo.regular, left);
        (left > 40.0 * typo.scale).then(|| {
            text(part)
                .size(typo.sz(12))
                .font(typo.regular)
                .color(Palette::TEXT_MUTED().scale_alpha(shown))
        })
    });
    let title = text(title).size(typo.sz(13)).font(typo.bold);
    let chapter = |forward, glyph, name, key| {
        let next = reader.next_to(reader.book.id, library, forward);
        let is_there = next.book.is_some();
        let go = Message::Do(Action::Chapter(forward));
        is_there.then(|| buttons::glyph(typo, glyph, with_key(name, t(key)), false, go, shown))
    };
    let bar = row![back]
        .push(chapter(
            false,
            PREVIOUS,
            "control_previous",
            "key_chapter_before",
        ))
        .push(title)
        .push(part)
        .push(reader.is_secret().then(|| {
            text(t("secret_reading"))
                .size(typo.sz(12))
                .font(typo.regular)
                .color(Palette::TEXT_MUTED().scale_alpha(shown))
        }))
        .push(chapter(true, NEXT, "control_next", "key_chapter_after"))
        .push(space().width(6))
        .spacing(10)
        .align_y(Center);
    container(
        container(bar)
            .padding(5)
            .style(move |_| buttons::card(shown)),
    )
    .padding(14)
    .into()
}

/// The name of a button with the key that does the same: "Two pages (T)".
pub(super) fn with_key(name: &str, key: &str) -> String {
    format!("{} ({key})", t(name))
}

fn bottom_bar<'a>(reader: &'a Reader, typo: &Typography, shown: Shown) -> Element<'a, Message> {
    if reader.is_text() {
        return novel::bar(reader, typo, shown);
    }
    let Some(reading) = reader.reading() else {
        return space().into();
    };
    let does = Message::Do;
    let choice = |label, selected, action, key| {
        let button = buttons::choice(typo, t(label), selected, does(action), shown);
        buttons::named(typo, button, t_with("control_press", &[("key", key)]))
    };
    let glyph = |glyph, name, selected, action| {
        buttons::glyph(typo, glyph, name, selected, does(action), shown)
    };
    let is_page = reading.mode() == Mode::Page;

    let mode = row![
        choice("control_pages", is_page, Action::SetMode(Mode::Page), "L"),
        choice("control_strip", !is_page, Action::SetMode(Mode::Strip), "L"),
    ]
    .spacing(2);
    let whole = if is_page {
        "control_whole_page"
    } else {
        "control_column"
    };
    let fit = row![
        choice(
            whole,
            reading.fit() == Fit::Page,
            Action::SetFit(Fit::Page),
            "W"
        ),
        choice(
            "control_width",
            reading.fit() == Fit::Width,
            Action::SetFit(Fit::Width),
            "W"
        ),
    ]
    .spacing(2);
    let percent = format!("{:.0}", reading.zoom() * 100.0);
    let percent = t_with("novel_percent", &[("percent", &percent)]);
    let usual = does(Action::Zoom(Zoom::Usual));
    let usual_name = with_key("control_usual", "Ctrl+0");
    let zoom = row![
        glyph(
            LESS,
            with_key("control_smaller", "Ctrl+-"),
            false,
            Action::Zoom(Zoom::Out)
        ),
        buttons::named(
            typo,
            buttons::choice(typo, &percent, false, usual, shown),
            format!("{usual_name}\n{}", t("control_loupe")),
        ),
        glyph(
            MORE,
            with_key("control_larger", "Ctrl++"),
            false,
            Action::Zoom(Zoom::In)
        ),
    ]
    .spacing(2)
    .align_y(Center);
    let toward = |label, direction| {
        let is_chosen = reading.direction() == direction;
        choice(label, is_chosen, Action::SetDirection(direction), "D")
    };
    let direction = is_page.then(|| {
        row![
            toward("control_left_to_right", Direction::LeftToRight),
            toward("control_right_to_left", Direction::RightToLeft),
        ]
        .spacing(2)
    });
    // How the pages of a book, or a strip, are shown.
    let more = if is_page {
        let two = reader.choice.pairs;
        let shift = glyph(
            SHIFT,
            with_key("control_shift", "P"),
            reader.book.is_shifted,
            Action::ShiftPairs,
        );
        let name = with_key("control_two", "T");
        row![glyph(TWO_PAGES, name, two, Action::TogglePairs)]
            .push((two && reading.has_pairs()).then_some(shift))
            .push(glyph(
                MARGINS,
                with_key("control_margins", "M"),
                reader.choice.margins,
                Action::ToggleMargins,
            ))
    } else {
        let name = with_key("control_steady", "A");
        let name = format!("{name}\n{}", t("control_glide"));
        row![glyph(PLAY, name, false, Action::Steady)]
    };
    let numbers = buttons::choice(
        typo,
        &reader.page_numbers().unwrap_or_default(),
        matches!(reader.panel, Some(Panel::GoTo(_))),
        does(Action::Show(Panel::GoTo(String::new()))),
        shown,
    );
    let contents = reader.has_contents().then(|| {
        let is_open = reader.panel == Some(Panel::Contents);
        let name = with_key("control_contents", "C");
        glyph(CONTENTS, name, is_open, Action::Contents)
    });
    let find = reader.is_document().then(|| {
        let is_open = reader.panel == Some(Panel::Find);
        let name = with_key("control_find", "Ctrl+F");
        glyph(FIND, name, is_open, Action::Show(Panel::Find))
    });
    let last = row![buttons::named(
        typo,
        numbers,
        with_key("control_go_to", "G")
    )]
    .push(contents)
    .push(find)
    .push(reader.last_buttons(typo, shown))
    .spacing(2)
    .align_y(Center);

    let bar = row![mode]
        .push(direction)
        .push(fit)
        .push(zoom)
        .push(more.spacing(2).align_y(Center))
        .push(last)
        .spacing(14)
        .align_y(Center);
    let bar = container(bar.wrap().vertical_spacing(4))
        .padding(6)
        .style(move |_| buttons::card(shown));
    // Over the line, wide or not.
    at_the_bottom(bar.into(), if is_page { 70.0 } else { 20.0 })
}

impl Reader {
    /// The buttons that a comic and a novel both have: the way back, the bookmarks
    /// and the whole screen.
    pub(super) fn last_buttons<'a>(&self, typo: &Typography, shown: Shown) -> Element<'a, Message> {
        let glyph = |glyph, name, selected, action| {
            buttons::glyph(typo, glyph, name, selected, Message::Do(action), shown)
        };
        // Only once there is somewhere to go.
        let way = |back, drawing, name, key| {
            let name = with_key(name, t(key));
            let can_go = self.history.can_go(back);
            can_go.then(|| glyph(drawing, name, false, Action::Return(back)))
        };
        let cover = t("control_cover").to_string();
        let cover = (!self.is_text()).then(|| glyph(COVER, cover, false, Action::UseAsCover));
        row![]
            .push(way(true, RETURN, "control_return", "key_backspace"))
            .push(way(false, FORWARD, "control_forward", "key_forward"))
            .push(glyph(
                BOOKMARK,
                with_key("control_bookmark", "Ctrl+D"),
                self.bookmark_here().is_some(),
                Action::ToggleBookmark,
            ))
            .push(glyph(
                LIST,
                with_key("control_bookmarks", "B"),
                self.panel == Some(Panel::Bookmarks),
                Action::Show(Panel::Bookmarks),
            ))
            .push(cover)
            .push(glyph(
                WHOLE_SCREEN,
                with_key("control_fullscreen", "F"),
                false,
                Action::Fullscreen,
            ))
            .spacing(2)
            .align_y(Center)
            .into()
    }
}

fn panel<'a>(reader: &'a Reader, panel: &'a Panel, typo: &Typography) -> Element<'a, Message> {
    let title = |key: &str| text(t(key)).size(typo.sz(13)).font(typo.bold);
    let field = |hint: &str, value: &str, width: f32| {
        text_input(hint, value)
            .id(FIELD)
            .on_input(Message::Typed)
            .on_submit(Message::Submit)
            .size(typo.sz(13))
            .font(typo.regular)
            .padding([7, 10])
            .width(width * typo.scale)
            .style(buttons::field_style)
    };
    let content: Element<'a, Message> = match panel {
        Panel::GoTo(value) => {
            let count = reader.reading().map_or(0, Reading::page_count).to_string();
            let hint = t_with("panel_go_to_hint", &[("count", &count)]);
            let (name, hint) = if reader.is_text() {
                ("panel_go_to_percent", t("panel_percent_hint").to_string())
            } else {
                ("panel_go_to", hint)
            };
            row![title(name), field(&hint, value, 130.0)]
                .spacing(12)
                .align_y(Center)
                .into()
        }
        Panel::Note {
            note,
            bookmark,
            is_new,
            ..
        } => {
            let name = if *is_new {
                "panel_note"
            } else {
                "panel_old_note"
            };
            let line = row![title(name), field(t("panel_note_hint"), note, 260.0)]
                .spacing(12)
                .align_y(Center)
                .wrap()
                .vertical_spacing(8);
            let mut marks = reader.bookmarks.iter();
            let mark = marks.find(|mark| mark.id == *bookmark && !mark.sentence.is_empty());
            match mark {
                // Which words it is about, and the way back from a wrong click.
                Some(mark) => {
                    let (size, font) = (typo.sz(14), reader.novel_font().unwrap_or(typo.regular));
                    let width = (436.0 * typo.scale).min(reader.size.width - 60.0);
                    let words = wording::quoted(&mark.sentence);
                    let words = wording::fitted(&words, size, font, width * 2.7);
                    let sentence = text(words)
                        .size(size)
                        .font(font)
                        .color(Palette::TEXT_SECONDARY());
                    let remove = Message::Do(Action::RemoveBookmark(mark.id));
                    let remove =
                        buttons::choice(typo, t("panel_remove_bookmark"), false, remove, 1.0);
                    column![sentence, line, remove].spacing(10).into()
                }
                None => line.into(),
            }
        }
        Panel::Bookmarks => bookmarks(reader, typo),
        Panel::Contents => contents(reader, typo),
        Panel::Find => novel::find_card(reader, typo),
        Panel::FootNote(note) => novel::note_card(reader, note, typo),
    };
    let widest = if matches!(panel, Panel::FootNote(_)) {
        620.0
    } else {
        460.0
    };
    container(content)
        .padding(12)
        .max_width(widest * typo.scale)
        .style(|_| buttons::card(1.0))
        .into()
}

fn bookmarks<'a>(reader: &'a Reader, typo: &Typography) -> Element<'a, Message> {
    let quiet = |words: String| {
        text(words)
            .size(typo.sz(12))
            .font(typo.regular)
            .color(Palette::TEXT_MUTED())
    };
    if reader.bookmarks.is_empty() {
        return quiet(t("panel_no_bookmarks").to_string()).into();
    }
    let lines = reader.bookmarks.iter().map(|bookmark| {
        let position = bookmark.place.position;
        let page = (position.page + 1).to_string();
        let name = reader
            .told_place(position)
            .unwrap_or_else(|| t_with("reading_page", &[("page", &page)]));
        let mut words = column![text(name).size(typo.sz(13)).font(typo.regular)].spacing(2);
        if !bookmark.sentence.is_empty() {
            let sentence = wording::quoted(&bookmark.sentence);
            let sentence = text(sentence)
                .size(typo.sz(14))
                .font(reader.novel_font().unwrap_or(typo.regular))
                .color(Palette::TEXT_SECONDARY());
            words = words.push(sentence);
        }
        if !bookmark.note.is_empty() {
            words = words.push(quiet(bookmark.note.clone()));
        }
        let go = button(words.width(Fill))
            .on_press(Message::Do(Action::GoTo(position)))
            .padding([6, 10])
            .style(|_, status| button::Style {
                background: match status {
                    button::Status::Hovered | button::Status::Pressed => {
                        Some(Palette::BG_CARD_HOVER().into())
                    }
                    _ => None,
                },
                text_color: Palette::TEXT_PRIMARY(),
                border: iced::Border::default().rounded(8),
                ..button::Style::default()
            });
        let remove = buttons::glyph(
            typo,
            REMOVE,
            t("panel_remove_bookmark"),
            false,
            Message::Do(Action::RemoveBookmark(bookmark.id)),
            1.0,
        );
        row![go, remove].spacing(4).align_y(Center).into()
    });
    // The scrollbar is over the right edge.
    let list = Column::with_children(lines)
        .spacing(2)
        .padding(Padding::ZERO.right(12));
    let height = (reader.size.height * 0.5).max(80.0);
    let copy = reader.is_text().then(|| {
        let notes = Action::Copy(reader.notes_as_markdown());
        buttons::choice(typo, t("novel_copy_notes"), false, Message::Do(notes), 1.0)
    });
    let title = text(t("panel_bookmarks")).size(typo.sz(13)).font(typo.bold);
    column![
        row![
            container(title).padding(Padding::ZERO.left(10)),
            space().width(Fill)
        ]
        .push(copy)
        .align_y(Center),
        container(scrollable(list).height(Length::Shrink)).max_height(height),
    ]
    .spacing(8)
    .width(if reader.is_text() { 436.0 } else { 340.0 } * typo.scale)
    .into()
}

/// A page that comes back in the chapters, and whether to skip it.
fn proposal<'a>(
    reader: &Reader,
    library: &Library,
    proposal: &super::Proposal,
    typo: &Typography,
) -> Element<'a, Message> {
    let count = proposal.repeat.books;
    let series = reader.series(library);
    let books = series.map_or_else(
        || count.to_string(),
        |series| wording::count_as(series, count),
    );
    let words = text(t_with("repeat_offer", &[("count", &books)]))
        .size(typo.sz(14))
        .font(typo.regular)
        .width(Length::Fixed(230.0 * typo.scale));
    let decide = |key, skips| {
        let decide = Message::Do(Action::DecideRepeat(skips));
        if skips {
            buttons::primary(typo, t(key), decide)
        } else {
            buttons::secondary(typo, t(key), decide)
        }
    };
    let answers = column![
        words,
        row![decide("repeat_skip", true), decide("repeat_keep", false)]
            .spacing(8)
            .wrap()
            .vertical_spacing(8),
    ]
    .spacing(12)
    .max_width(270.0 * typo.scale);
    let picture = image(proposal.picture.clone())
        .width(100)
        .height(140)
        .content_fit(ContentFit::Contain);
    container(row![picture, answers].spacing(16).align_y(Center))
        .padding(14)
        .style(|_| buttons::card(1.0))
        .into()
}

/// At one end of a book: what comes next. `is_in_space` writes it straight on
/// the dark, in the space at the end of a strip.
fn offer<'a>(
    reader: &'a Reader,
    library: &'a Library,
    forward: bool,
    is_in_space: bool,
    typo: &Typography,
) -> Element<'a, Message> {
    let words = |words: String| text(words).font(typo.regular).size(typo.sz(13)).center();
    let quiet = |line: String| {
        let color = is_in_space.then_some(QUIET_WORDS);
        words(line).color_maybe(color)
    };
    let next = reader.next_to(reader.book.id, library, forward);
    let book = next.book;
    let mut content = column![].spacing(10).align_x(Center);
    if forward && let Stage::Open(open) = &reader.stage {
        let is_read = open.chapters.current().is_read();
        content = content.push(quiet(words_at_end(&open.current, is_read)));
        let is_alone = reader.is_alone(library);
        let has_gap = next.left_out.is_some() || next.absent.is_some();
        let next = words_about_next(&open.current, &next, is_alone);
        if (book.is_none() || has_gap) && !next.is_empty() {
            let next = words(next);
            content = content.push(if is_in_space {
                next.size(typo.sz(18)).font(typo.bold).color(WORDS)
            } else {
                next
            });
        }
    }
    let button = match book {
        Some(book) => buttons::primary(
            typo,
            &t_with(
                if forward {
                    "offer_next"
                } else {
                    "offer_previous"
                },
                &[("chapter", &wording::lowercase_first(&wording::name(book)))],
            ),
            Message::Do(Action::Chapter(forward)),
        ),
        None => buttons::primary(typo, t("offer_shelves"), Message::Do(Action::Close)),
    };
    let content = container(content.push(button)).max_width(420.0 * typo.scale);
    if is_in_space {
        content.into()
    } else {
        content.padding(16).style(|_| buttons::card(1.0)).into()
    }
}
