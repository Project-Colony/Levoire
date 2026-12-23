//! The buttons of the window, in the colours of the theme.

use colony_ui::Typography;
use colony_ui::fonts::glyph_font;
use colony_ui::theme::{Palette, contrast_on};
use iced::widget::{Button, button, container, row, text, tooltip};
use iced::{Border, Color, Element};

/// How visible the controls are while they come and go.
pub type Shown = f32;

fn style(
    status: button::Status,
    (rest, hover, pressed): (Color, Color, Color),
    words: Color,
    shown: Shown,
) -> button::Style {
    let background = match status {
        button::Status::Hovered => hover,
        button::Status::Pressed => pressed,
        button::Status::Active | button::Status::Disabled => rest,
    };
    let words = if status == button::Status::Disabled {
        words.scale_alpha(0.45)
    } else {
        words
    };
    button::Style {
        background: Some(background.scale_alpha(shown).into()),
        text_color: words.scale_alpha(shown),
        border: Border::default().rounded(8),
        ..button::Style::default()
    }
}

/// The action that matters most.
pub fn primary<'a, M: Clone + 'a>(typo: &Typography, label: &str, message: M) -> Element<'a, M> {
    button(text(label.to_string()).size(typo.sz(14)).font(typo.bold))
        .on_press(message)
        .padding([10, 18])
        .style(|_, status| {
            let accent = Palette::ACCENT();
            let toward = contrast_on(accent);
            let words = |share: f32| Color {
                r: accent.r + (toward.r - accent.r) * share,
                g: accent.g + (toward.g - accent.g) * share,
                b: accent.b + (toward.b - accent.b) * share,
                a: 1.0,
            };
            style(status, (accent, words(0.12), words(0.22)), toward, 1.0)
        })
        .into()
}

pub fn secondary<'a, M: Clone + 'a>(typo: &Typography, label: &str, message: M) -> Element<'a, M> {
    button(text(label.to_string()).size(typo.sz(14)).font(typo.regular))
        .on_press(message)
        .padding([10, 18])
        .style(|_, status| {
            let colors = (
                Palette::BTN_DEFAULT(),
                Palette::BTN_HOVER(),
                Palette::BTN_PRESSED(),
            );
            style(status, colors, Palette::TEXT_PRIMARY(), 1.0)
        })
        .into()
}

/// One line of a list of actions.
pub fn line<'a, M: Clone + 'a>(typo: &Typography, label: &str, message: M) -> Button<'a, M> {
    button(text(label.to_string()).size(typo.sz(13)).font(typo.regular))
        .on_press(message)
        .padding([7, 12])
        .style(|_, status| quiet_style(status, false, 1.0))
}

fn quiet_style(status: button::Status, selected: bool, shown: Shown) -> button::Style {
    if selected {
        let accent = Palette::ACCENT();
        return style(status, (accent, accent, accent), contrast_on(accent), shown);
    }
    let colors = (
        Color::TRANSPARENT,
        Palette::BG_CARD_HOVER(),
        Palette::BG_CARD_PRESSED(),
    );
    style(status, colors, Palette::TEXT_PRIMARY(), shown)
}

/// A word that is on or off, in a bar.
pub fn choice<'a, M: Clone + 'a>(
    typo: &Typography,
    label: &str,
    selected: bool,
    message: M,
    shown: Shown,
) -> Element<'a, M> {
    let label = text(label.to_string()).size(typo.sz(12)).font(typo.regular);
    button(label.wrapping(text::Wrapping::None))
        .on_press(message)
        .padding([6, 10])
        .style(move |_, status| quiet_style(status, selected, shown))
        .into()
}

/// A drawing alone, with its name when the pointer stays on it.
pub fn glyph<'a, M: Clone + 'a>(
    typo: &Typography,
    glyph: &'static str,
    name: impl text::IntoFragment<'a>,
    selected: bool,
    message: M,
    shown: Shown,
) -> Element<'a, M> {
    let button = button(text(glyph).size(typo.sz(15)).font(glyph_font()))
        .on_press(message)
        .padding([5, 9])
        .style(move |_, status| quiet_style(status, selected, shown));
    named(typo, button, name)
}

/// A drawing followed by a word.
pub fn glyph_and_word<'a, M: Clone + 'a>(
    typo: &Typography,
    glyph: &'static str,
    label: &str,
    message: M,
    shown: Shown,
) -> Element<'a, M> {
    button(
        row![
            text(glyph).size(typo.sz(13)).font(glyph_font()),
            text(label.to_string()).size(typo.sz(13)).font(typo.regular),
        ]
        .spacing(8)
        .align_y(iced::Center),
    )
    .on_press(message)
    .padding([6, 12])
    .style(move |_, status| quiet_style(status, false, shown))
    .into()
}

/// Shows some words when the pointer stays on a button.
pub fn named<'a, M: 'a>(
    typo: &Typography,
    button: impl Into<Element<'a, M>>,
    name: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    tooltip(
        button,
        container(text(name).size(typo.sz(12)).font(typo.regular))
            .max_width(300.0 * typo.scale)
            .padding([4, 8])
            .style(|_| card(1.0)),
        tooltip::Position::Top,
    )
    .gap(6)
    .into()
}

/// Something laid over the rest. It has no shadow: without a graphics card, iced
/// leaves the shadow on the screen when the card goes.
pub fn card(shown: Shown) -> container::Style {
    container::Style {
        text_color: Some(Palette::TEXT_PRIMARY().scale_alpha(shown)),
        background: Some(Palette::BG_CARD().scale_alpha(shown).into()),
        border: Border {
            color: Palette::BORDER_SUBTLE().scale_alpha(shown),
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    }
}

/// A field to type in.
pub fn field_style(
    _theme: &iced::Theme,
    status: iced::widget::text_input::Status,
) -> iced::widget::text_input::Style {
    use iced::widget::text_input::{Status, Style};
    let border = match status {
        Status::Focused { .. } => Palette::ACCENT(),
        Status::Hovered => Palette::TEXT_DIM(),
        Status::Active | Status::Disabled => Palette::BORDER_SUBTLE(),
    };
    Style {
        background: Palette::BG_INPUT().into(),
        border: Border {
            color: border,
            width: 1.5,
            radius: 8.0.into(),
        },
        icon: Palette::TEXT_MUTED(),
        placeholder: Palette::TEXT_MUTED(),
        value: Palette::TEXT_PRIMARY(),
        selection: Palette::ACCENT().scale_alpha(0.35),
    }
}
