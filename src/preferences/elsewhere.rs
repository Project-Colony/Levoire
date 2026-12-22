//! Opening Levoire from the file manager or with a key of the desktop, on Linux.

use super::{quiet, words};
use crate::app::Message;
use crate::i18n::{t, t_with};
use crate::{buttons, open_with};
use colony_ui::Typography;
use colony_ui::theme::Palette;
use colony_ui::widgets;
use iced::widget::{column, container, row, space, text};
use iced::{Center, Element, Fill};
use std::path::Path;

/// The key of the section.
pub const SECTION: &str = "elsewhere";

/// `None` on the other systems, which have their own ways.
pub fn section<'a>(
    typo: &Typography,
    expanded: bool,
    is_narrow: bool,
) -> Option<Element<'a, Message>> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let binary = open_with::binary().ok()?;
    let content = if expanded {
        content(typo, &binary, is_narrow)
    } else {
        space().into()
    };
    Some(widgets::collapsible_section(
        typo,
        t("preferences_section_elsewhere"),
        expanded,
        Message::ToggleSection(SECTION),
        content,
    ))
}

fn content<'a>(typo: &Typography, binary: &Path, is_narrow: bool) -> Element<'a, Message> {
    let file = open_with::file();
    let offered = file.as_ref().map(|file| {
        let is_offered = open_with::is_offered(file, binary);
        let path = file.display().to_string();
        let (title, types) = (t("open_with"), t("open_with_types"));
        let change = Message::OfferOpenWith(!is_offered);
        let switch = if is_narrow {
            // The switch of colony-ui is crushed by the words next to it.
            let state = t(if is_offered {
                "switch_on"
            } else {
                "switch_off"
            });
            let state = buttons::choice(typo, state, is_offered, change, 1.0);
            widgets::setting_row(typo, title, types, state)
        } else {
            widgets::functional_toggle(typo, title, types, is_offered, change)
        };
        let words = quiet(typo, &t_with("open_with_desc", &[("path", &path)]));
        column![switch, container(words).padding([0, 4])].spacing(4)
    });
    let mut lines = column![line(
        typo,
        t("resume_command"),
        open_with::resume_command(binary),
        is_narrow
    )];
    for (name, content) in open_with::hyprland_lines(binary) {
        lines = lines.push(line(typo, name, content, is_narrow));
    }
    column![widgets::section_description(
        typo,
        t("preferences_elsewhere_desc")
    )]
    .push(offered)
    .push(space().height(8))
    .push(words(typo, t("resume_title").to_string()))
    .push(quiet(typo, t("resume_desc")))
    .push(lines.spacing(8))
    .spacing(6)
    .into()
}

/// Something to put in a file, with a button that copies it.
fn line<'a>(
    typo: &Typography,
    name: &str,
    content: String,
    is_narrow: bool,
) -> Element<'a, Message> {
    let shown = container(
        text(content.clone())
            .size(typo.sz(12))
            .font(typo.regular)
            .color(Palette::TEXT_PRIMARY()),
    )
    .padding([7, 10])
    .width(Fill)
    .style(|_| container::Style {
        background: Some(Palette::BG_INPUT().into()),
        border: iced::Border {
            color: Palette::BORDER_SUBTLE(),
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    });
    let copy = buttons::secondary(typo, t("action_copy"), Message::Copy(content));
    let name = quiet(typo, name);
    if is_narrow {
        return column![name, shown, copy].spacing(4).into();
    }
    column![name, row![shown, copy].spacing(8).align_y(Center)]
        .spacing(4)
        .into()
}
