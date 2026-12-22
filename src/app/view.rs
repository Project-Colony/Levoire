//! What each screen is made of.

use super::{App, Message, Notice, SEARCH, SheetAction};
use crate::NAME;
use crate::buttons;
use crate::i18n::{t, t_with};
use crate::library::Library;
use crate::preferences;
use crate::reading;
use crate::shelves::{BOARD, BOARD_MARGIN, BOARD_SHADOW, legend, shelves, wood};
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

/// Where the first shelf starts.
pub fn header_height() -> f32 {
    let name = colony_ui::sz(NAME_SIZE) * 1.3 + 8.0;
    (TOP + name + 15.4).round()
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
        container(notice_card(notice, typo))
            .padding(16)
            .align_x(Center)
            .align_bottom(Fill)
            .width(Fill)
    });
    tab_order(stack![screen].push(notice).width(Fill).height(Fill)).into()
}

fn notice_card<'a>(notice: &'a Notice, typo: &Typography) -> Element<'a, Message> {
    let is_bad = notice.is_bad;
    let words = text(&notice.words).size(typo.sz(13)).font(typo.regular);
    let mut content = row![words].spacing(14).align_y(Center);
    if notice.can_undo {
        content = content.push(buttons::choice(typo, t("undo"), true, Message::Undo, 1.0));
    }
    content = content.push(buttons::glyph(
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
        shelves(&app.shelves, *typo, app.now, foot(app), Message::Shelves)
    };
    stack![content, header(app, typo)].into()
}

fn header<'a>(app: &'a App, typo: &Typography) -> Element<'a, Message> {
    let name = widgets::identity_button(
        typo,
        NAME,
        NAME_SIZE,
        app.preferences_open,
        Message::TogglePreferences,
    );
    let mut bar = row![name].spacing(10).align_y(Center);
    if app.shelves.opened().is_some() {
        bar = bar.push(buttons::glyph_and_word(
            typo,
            "\u{f060}",
            t("shelves_all"),
            Message::AllShelves,
            1.0,
        ));
    }
    bar = bar.push(space().width(Fill));
    if !app.library().is_empty() {
        bar = bar.push(search(app, typo));
    }
    // Above the books that scroll under it.
    container(bar)
        .width(Fill)
        .height(header_height() - 12.0)
        .padding(Padding {
            top: TOP,
            right: 40.0,
            bottom: 0.0,
            left: 22.0,
        })
        .style(|_| container::background(Palette::BG_PRIMARY()))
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
    let nothing = (!query.trim().is_empty() && !app.shelves.has_matches()).then(|| {
        text(t("search_nothing"))
            .size(typo.sz(12))
            .font(typo.regular)
            .color(Palette::TEXT_MUTED())
    });
    let field = text_input(t("search_hint"), query)
        .id(SEARCH)
        .on_input(Message::Search)
        .on_submit(Message::OpenFocused)
        .size(typo.sz(13))
        .font(typo.regular)
        .padding([7, 10])
        .width((220.0 * typo.scale).min(app.size.width * 0.5))
        .style(buttons::field_style);
    let close = buttons::glyph(
        typo,
        "\u{f00d}",
        t("search_close"),
        false,
        Message::CloseSearch,
        1.0,
    );
    row![]
        .push(nothing)
        .push(field)
        .push(close)
        .spacing(6)
        .align_y(Center)
        .into()
}

/// The words under the last shelf: what the colours mean, and what is not on
/// the shelves.
fn foot(app: &App) -> Vec<String> {
    let library = app.library();
    let mut lines = vec![legend().to_string()];
    if library.to_examine > 0 {
        lines.push(wording::counted("examining", library.to_examine));
    }
    lines.extend(troubles(library));
    lines
}

/// The folders and files that are not on the shelves, and why.
fn troubles(library: &Library) -> Vec<String> {
    let mut lines: Vec<String> = library
        .folders
        .iter()
        .filter(|folder| !folder.available)
        .map(|folder| {
            let path = folder.path.display().to_string();
            t_with("folder_away", &[("folder", &path)])
        })
        .collect();
    let others: usize = library.others.values().sum();
    if others > 0 {
        let names: Vec<String> = library
            .others
            .keys()
            .map(|name| name.to_uppercase())
            .collect();
        let words = wording::counted("other_formats", others);
        lines.push(words.replace("{formats}", &names.join(", ")));
    }
    if !library.unreadable.is_empty() {
        lines.push(wording::counted(
            "unreadable_places",
            library.unreadable.len(),
        ));
    }
    lines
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
        ("empty_first", "empty_first_desc")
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
        for trouble in troubles(library) {
            content = content.push(line(trouble));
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
        space().height(header_height()),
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
        &app.expanded,
        app.category,
        app.preferences_file(),
    );
    column![
        container(name).padding(Padding {
            top: TOP,
            right: 0.0,
            bottom: 0.0,
            left: 22.0,
        }),
        page,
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
