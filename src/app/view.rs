//! What each screen is made of.

use super::{App, Message, Notice, SEARCH, SheetAction};
use crate::NAME;
use crate::archive::EXTENSIONS;
use crate::buttons;
use crate::i18n::t;
use crate::preferences;
use crate::reading;
use crate::shelves::{BOARD, BOARD_MARGIN, BOARD_SHADOW, HEADER_EDGE, shelves, wood};
use crate::tab_order::tab_order;
use crate::wording;
use colony_ui::Typography;
use colony_ui::fonts::glyph_font;
use colony_ui::theme::Palette;
use colony_ui::widgets;
use iced::advanced::widget::operation::{Operation, Scrollable, scrollable};
use iced::advanced::widget::{Id, operate};
use iced::widget::{
    button, column, container, mouse_area, opaque, row, space, stack, text, text_input,
};
use iced::{Border, Center, Color, Element, Fill, Padding, Rectangle, Task, Vector};

/// The name of the program and the search, above the first shelf.
const TOP: f32 = 20.0;
const NAME_SIZE: u16 = 22;

/// Below this width, for a text of the usual size, the search takes the place of
/// the name of the program.
const NARROW: f32 = 620.0;
/// What the trouble with the folders is written in, and the space around.
const TROUBLE_SIZE: u16 = 13;
const TROUBLE_PADDING: f32 = 10.0;

/// Where the first shelf starts.
pub fn header_height(app: &App) -> f32 {
    bar_height() + trouble_height(app).map_or(0.0, |(_, height)| height + 14.0)
}

/// The height of the name and the search.
fn bar_height() -> f32 {
    let name = colony_ui::sz(NAME_SIZE) * 1.3 + 8.0;
    (TOP + name + 15.4).round()
}

/// The folders that cannot be read, unless the user has seen it.
pub fn trouble(app: &App) -> Option<String> {
    let words = wording::troubles(app.library()).join("\n");
    let is_new = app.hidden_trouble.as_ref() != Some(&words);
    (!words.is_empty() && is_new && !app.library().is_empty()).then_some(words)
}

/// The words and the height of the card about it. A window too small for it only
/// has the words under the last shelf.
fn trouble_height(app: &App) -> Option<(String, f32)> {
    let words = trouble(app)?;
    let typo = wording::typography();
    let room = app.size.width - app.beside() - 2.0 * (BOARD_MARGIN + TROUBLE_PADDING + 2.0);
    let size = typo.sz(TROUBLE_SIZE);
    let text = wording::size_in(&words, size, typo.regular, room.max(60.0));
    let button = typo.sz(12) * 1.3 + 12.0;
    let height = (text.height + 8.0 + button + 2.0 * TROUBLE_PADDING).ceil();
    (height * 2.5 < app.size.height).then_some((words, height))
}

pub fn window(app: &App) -> Element<'_, Message> {
    let typo = wording::typography();
    if app.preferences_open {
        return over(app, preferences_page(app, &typo), &typo);
    }

    let width = app.reader_width();
    let mut screen = stack![].width(Fill).height(Fill);
    if width < app.size.width {
        let beside = app.beside();
        screen = screen.push(row![
            container(shelves_page(app, &typo)).width(Fill).height(Fill),
            space().width(beside),
        ]);
    }
    if let Some(reader) = &app.reader
        && width > 0.0
    {
        let page = reading::view(reader, app.library(), typo, app.now).map(Message::Reading);
        screen = screen.push(row![
            space().width(Fill),
            container(page).width(width).height(Fill),
        ]);
    }
    if let Some(sheet) = &app.sheet
        && let Some(sheet) = sheet.view(app.library(), &app.shelves, &typo, app.size)
    {
        screen = screen.push(modal(sheet));
    }
    over(app, screen.into(), &typo)
}

/// The last thing said, over any screen.
fn over<'a>(app: &'a App, screen: Element<'a, Message>, typo: &Typography) -> Element<'a, Message> {
    let notice = app.notice.as_ref().map(|notice| {
        // At the right: the links under the shelves are at the left.
        container(notice_card(notice, app.size.width, typo))
            .padding(16)
            .align_x(iced::Right)
            .align_bottom(Fill)
            .width(Fill)
    });
    tab_order(stack![screen].push(notice).width(Fill).height(Fill))
        .on_focus(Message::OnButton)
        .on_other_screen(app.preferences_open)
        .into()
}

fn notice_card<'a>(notice: &'a Notice, window: f32, typo: &Typography) -> Element<'a, Message> {
    let is_bad = notice.is_bad;
    let words = text(&notice.words).size(typo.sz(13)).font(typo.regular);
    // Long words leave their place to the buttons.
    let button = notice.undo.map_or(0.0, |key| {
        wording::width(t(key), typo.sz(12), typo.regular) + 34.0
    });
    let room = (620.0 * typo.scale).min(window - 32.0) - 70.0 * typo.scale;
    // In a narrow window, the button goes under them.
    let is_beside = room - button > 200.0 * typo.scale;
    let words = container(words).max_width(if is_beside { room - button } else { room });
    let undo = notice
        .undo
        .map(|key| buttons::choice(typo, t(key), true, Message::Undo, 1.0));
    let said: Element<'a, Message> = if is_beside {
        row![words].push(undo).spacing(14).align_y(Center).into()
    } else {
        column![words].push(undo).spacing(8).into()
    };
    let content = row![said].spacing(14).align_y(Center).push(buttons::glyph(
        typo,
        "\u{f00d}",
        t("action_close"),
        false,
        Message::DismissNotice,
        1.0,
    ));
    container(content)
        .padding(Padding::from([8, 10]).left(16))
        .max_width(620.0 * typo.scale)
        .style(move |_| {
            let mut card = buttons::card(1.0);
            if is_bad {
                card.border.color = Palette::ERROR();
                card.border.width = 1.5;
            }
            card
        })
        .into()
}

fn modal(content: Element<'_, Message>) -> Element<'_, Message> {
    let shade = mouse_area(
        container(space())
            .width(Fill)
            .height(Fill)
            .style(|_| container::background(Color::from_rgba(0.0, 0.0, 0.0, 0.45))),
    )
    .on_press(Message::Sheet(SheetAction::Close));
    stack![
        opaque(shade),
        container(opaque(content))
            .center_x(Fill)
            .center_y(Fill)
            .padding(12),
    ]
    .into()
}

// The shelves.

fn shelves_page<'a>(app: &'a App, typo: &Typography) -> Element<'a, Message> {
    let library = app.library();
    let content = if library.is_empty() {
        empty_shelves(app, typo)
    } else {
        let has_keyboard = !app.is_on_button;
        shelves(&app.shelves, *typo, app.now, has_keyboard, Message::Shelves)
    };
    let mut top = column![header(app, typo)];
    if let Some((words, height)) = trouble_height(app) {
        top = top.push(trouble_card(words, height, typo));
    }
    // Above the books that scroll under it.
    let top = container(top)
        .width(Fill)
        .height(header_height(app) - HEADER_EDGE)
        .style(|_| container::background(Palette::BG_PRIMARY()));
    stack![content, top].into()
}

fn trouble_card<'a>(words: String, height: f32, typo: &Typography) -> Element<'a, Message> {
    let words = text(words)
        .size(typo.sz(TROUBLE_SIZE))
        .font(typo.regular)
        .width(Fill);
    let search = buttons::choice(
        typo,
        t("preferences_folder_search"),
        true,
        Message::Refresh,
        1.0,
    );
    let close = buttons::choice(typo, t("action_close"), false, Message::DismissTrouble, 1.0);
    let card = container(column![words, row![search, close].spacing(6)].spacing(8))
        .width(Fill)
        .height(height)
        .padding(TROUBLE_PADDING)
        .style(|_| {
            let mut card = buttons::card(1.0);
            card.border.color = Palette::WARNING();
            card.border.width = 1.5;
            card
        });
    container(card).padding([0.0, BOARD_MARGIN]).into()
}

fn header<'a>(app: &'a App, typo: &Typography) -> Element<'a, Message> {
    let is_searching = app.shelves.query().is_some() && !app.library().is_empty();
    let is_narrow = app.size.width - app.beside() < NARROW * typo.scale;
    if is_searching && is_narrow {
        return bar(search(app, typo));
    }
    let name = widgets::identity_button(
        typo,
        NAME,
        NAME_SIZE,
        app.preferences_open,
        Message::TogglePreferences,
    );
    let mut line = row![name].spacing(10).align_y(Center);
    if app.shelves.opened().is_some() {
        line = line.push(buttons::glyph_and_word(
            typo,
            "\u{f060}",
            t("shelves_all"),
            Message::AllShelves,
            1.0,
        ));
    } else if app.shelves.is_unbound() {
        line = line.push(buttons::glyph_and_word(
            typo,
            "\u{f060}",
            t("volume_close"),
            Message::CloseVolume,
            1.0,
        ));
    }
    line = line.push(space().width(Fill));
    if !app.library().is_empty() {
        line = line.push(search(app, typo));
    }
    bar(line.into())
}

fn bar(content: Element<'_, Message>) -> Element<'_, Message> {
    container(content)
        .width(Fill)
        .height(bar_height() - HEADER_EDGE)
        .padding(Padding {
            top: TOP,
            right: 40.0,
            bottom: 0.0,
            left: 22.0,
        })
        .into()
}

fn search<'a>(app: &'a App, typo: &Typography) -> Element<'a, Message> {
    let glyph = || text("\u{f0349}").size(typo.sz(24)).font(glyph_font());
    let Some(query) = app.shelves.query() else {
        return button(glyph())
            .on_press(Message::OpenSearch)
            .padding([2, 8])
            .style(|_, status| button::Style {
                background: match status {
                    button::Status::Hovered => Some(Palette::BG_CARD_HOVER().into()),
                    button::Status::Pressed => Some(Palette::BG_CARD_PRESSED().into()),
                    _ => None,
                },
                text_color: Palette::TEXT_MUTED(),
                border: Border::default().rounded(8),
                ..button::Style::default()
            })
            .into();
    };
    let field = text_input(t("search_hint"), query)
        .id(SEARCH)
        .on_input(Message::Search)
        .on_submit(Message::OpenFocused)
        .size(typo.sz(13))
        .font(typo.regular)
        .padding([7, 10])
        .style(buttons::field_style);
    let field = container(field).max_width(260.0 * typo.scale);
    let close = buttons::glyph(
        typo,
        "\u{f00d}",
        t("search_close"),
        false,
        Message::CloseSearch,
        1.0,
    );
    row![field, close].spacing(6).align_y(Center).into()
}

/// What to choose at the first start. It promises no PDF where none can be read.
fn first_words() -> &'static str {
    if EXTENSIONS.contains(&"pdf") {
        "empty_first_desc"
    } else {
        "empty_first_desc_without_pdf"
    }
}

/// Before there are books: what to do, standing on the first shelf.
fn empty_shelves<'a>(app: &'a App, typo: &Typography) -> Element<'a, Message> {
    let library = app.library();
    let has_folders = !app.prefs.folders.is_empty();
    let is_searching = has_folders && (!app.knows_library || library.searching);
    let (title, words) = if is_searching {
        ("empty_searching", "empty_searching_desc")
    } else if has_folders {
        ("empty_no_books", "empty_no_books_desc")
    } else {
        ("empty_first", first_words())
    };
    let line = |words: String| {
        text(words)
            .size(typo.sz(14))
            .font(typo.regular)
            .color(Palette::TEXT_MUTED())
    };
    let mut content = column![
        text(t(title))
            .size(typo.sz(20))
            .font(typo.bold)
            .color(Palette::TEXT_PRIMARY()),
        line(t(words).to_string()),
    ]
    .spacing(10)
    .max_width(620.0 * typo.scale);
    if !is_searching {
        let notes = wording::other_formats(library)
            .into_iter()
            .chain(wording::troubles(library));
        for note in notes {
            content = content.push(line(note));
        }
        if has_folders {
            content = content.push(line(t("empty_no_books_later").to_string()));
        }
        let label = if has_folders {
            "action_other_folder"
        } else {
            "action_pick_folder"
        };
        content = content.push(space().height(4)).push(
            row![
                buttons::primary(typo, t(label), Message::PickFolder),
                buttons::secondary(typo, t("action_pick_file"), Message::PickFile),
            ]
            .spacing(10)
            .wrap()
            .vertical_spacing(8),
        );
    }

    let content = container(content)
        .padding(Padding::from([0.0, BOARD_MARGIN + 16.0]))
        .align_bottom(iced::Shrink);
    let mut page = column![
        space().height(bar_height()),
        container(content)
            .height(iced::Shrink)
            .padding(Padding::ZERO.top(24.0)),
        space().height(24),
        board(),
    ];
    for _ in 0..6 {
        page = page
            .push(space().height(208.0 - BOARD - BOARD_SHADOW))
            .push(board());
    }
    container(page)
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(|_| container::background(Palette::BG_PRIMARY()))
        .into()
}

fn board<'a>() -> Element<'a, Message> {
    let part = |height: f32, color: Color| {
        container(space())
            .width(Fill)
            .height(height)
            .style(move |_| container::background(color))
    };
    let (board, shadow) = wood();
    container(column![part(BOARD, board), part(BOARD_SHADOW, shadow)])
        .padding(Padding::from([0.0, BOARD_MARGIN]))
        .into()
}

// Preferences.

fn preferences_page<'a>(app: &'a App, typo: &Typography) -> Element<'a, Message> {
    let name = widgets::identity_button(typo, NAME, NAME_SIZE, true, Message::TogglePreferences);
    let page = preferences::page(
        typo,
        &app.prefs,
        app.library(),
        &app.copies,
        &app.expanded,
        app.category,
        app.preferences_file(),
        app.size.width < NARROW * typo.scale,
    );
    column![
        container(name).padding(Padding {
            top: TOP,
            right: 0.0,
            bottom: 0.0,
            left: 22.0,
        }),
        // Under the name of the program.
        container(page).padding(Padding::ZERO.left(6)),
    ]
    .into()
}

/// Scrolls the content of Preferences. The page is made by colony-ui, and its
/// scrollable has no name to call it by.
pub fn scroll_preferences(distance: f32) -> Task<Message> {
    struct Scroll(f32);

    impl Operation for Scroll {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            _id: Option<&Id>,
            bounds: Rectangle,
            content: Rectangle,
            _translation: Vector,
            state: &mut dyn Scrollable,
        ) {
            let offset = scrollable::AbsoluteOffset { x: 0.0, y: self.0 };
            state.scroll_by(offset, bounds, content);
        }
    }

    operate(Scroll(distance)).discard()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Locale, t_in};

    #[test]
    fn the_first_words_name_the_formats_of_this_system() {
        for locale in [Locale::En, Locale::Fr] {
            let words = t_in(locale, first_words()).to_lowercase();
            for format in ["cbz", "cbr", "cb7", "cbt", "epub", "pdf"] {
                assert_eq!(words.contains(format), EXTENSIONS.contains(&format));
            }
        }
    }
}
