//! The Library category: the folders, the copies of the library, and the covers.

use super::{Prefs, quiet, title, words};
use crate::app::{Copies, CopiesMessage, Message, copy_contents, copy_date};
use crate::i18n::{t, t_with};
use crate::library::{CopyFacts, Library};
use crate::{buttons, wording};
use colony_ui::Typography;
use colony_ui::widgets;
use iced::widget::{Column, column, container, row, space};
use iced::{Center, Element, Fill};

pub fn category<'a>(
    typo: &Typography,
    prefs: &Prefs,
    library: &Library,
    copies: &Copies,
) -> Column<'a, Message> {
    let quiet = |value: &str| quiet(typo, value);
    let folders = prefs.folders.iter().map(|path| {
        let known = library.folders.iter().find(|folder| folder.path == *path);
        let state = match known {
            Some(folder) if !folder.available => Some("folder_state_away"),
            Some(folder) if !folder.watched => Some("folder_state_not_watched"),
            _ => None,
        };
        let name = column![words(typo, path.display().to_string())]
            .push(state.map(|key| quiet(t(key))))
            .spacing(2)
            .width(Fill);
        let remove = buttons::secondary(
            typo,
            t("preferences_folder_remove"),
            Message::RemoveFolder(path.clone()),
        );
        row![name, remove].spacing(12).align_y(Center).into()
    });
    let folders = Column::with_children(folders).spacing(8);
    // Enough to find where the trouble is.
    let refused = library
        .unreadable
        .iter()
        .take(12)
        .map(|path| quiet(&path.display().to_string()).into());
    let refused = (!library.unreadable.is_empty()).then(|| {
        let words = wording::counted("unreadable_places", library.unreadable.len());
        column![quiet(&words)].extend(refused).spacing(2)
    });

    widgets::category_heading(
        typo,
        t("preferences_cat_library"),
        t("preferences_library_desc"),
    )
    .push(title(typo, "preferences_folders"))
    .push(quiet(t("preferences_folders_desc")))
    .push(folders)
    .push(refused)
    .push(
        row![
            buttons::primary(typo, t("preferences_folder_add"), Message::PickFolder),
            buttons::secondary(typo, t("preferences_folder_search"), Message::Refresh),
        ]
        .spacing(10)
        .wrap()
        .vertical_spacing(8),
    )
    .push(space().height(12))
    .push(title(typo, "preferences_copies"))
    .push(self::copies(typo, library, copies))
    .push(space().height(12))
    .push(title(typo, "preferences_covers"))
    .push(quiet(t("preferences_covers_desc")))
    .push(buttons::secondary(
        typo,
        t("preferences_covers_clear"),
        Message::ClearCovers,
    ))
    .spacing(10)
}

/// The copies made by themselves, saving one, and restoring one in two steps:
/// what it holds comes before the button that does it.
fn copies<'a>(typo: &Typography, library: &Library, copies: &Copies) -> Element<'a, Message> {
    let does = Message::Copies;
    let last = match &library.last_copy {
        Some(last) => t_with("copy_last", &[("when", &wording::moment(last))]),
        None => t("copy_none").to_string(),
    };
    let mut content =
        column![quiet(typo, t("preferences_copies_desc")), words(typo, last)].spacing(10);
    let cancel = || buttons::secondary(typo, t("action_cancel"), does(CopiesMessage::Cancel));
    match copies {
        Copies::Closed => {
            let save = buttons::secondary(typo, t("copy_save"), does(CopiesMessage::Save));
            let restore = buttons::secondary(typo, t("copy_restore"), does(CopiesMessage::Choose));
            content = content.push(buttons_row(vec![save, restore]));
        }
        Copies::Choosing(list) => {
            content = content.push(quiet(typo, t("copy_choose")));
            for copy in list.iter().flatten() {
                content = content.push(copy_line(typo, copy));
            }
            if list.as_ref().is_some_and(Vec::is_empty) {
                content = content.push(words(typo, t("copy_no_other").to_string()));
            }
            let pick = buttons::secondary(typo, t("copy_pick"), does(CopiesMessage::Pick));
            content = content.push(buttons_row(vec![pick, cancel()]));
        }
        Copies::Chosen(copy) => {
            let when = t_with("copy_of", &[("when", &copy_date(copy))]);
            let restore =
                buttons::primary(typo, t("copy_restore_this"), does(CopiesMessage::Restore));
            let card = column![
                words(typo, when),
                words(typo, copy_contents(copy)),
                quiet(typo, &copy.path.display().to_string()),
                quiet(typo, t("copy_restore_desc")),
                space().height(2),
                buttons_row(vec![restore, cancel()]),
            ];
            content = content.push(
                container(card.spacing(8))
                    .padding(14)
                    .width(Fill)
                    .style(|_| buttons::card(1.0)),
            );
        }
        Copies::Restoring => {
            content = content.push(words(typo, t("copy_restoring").to_string()));
        }
    }
    content.into()
}

fn copy_line<'a>(typo: &Typography, copy: &CopyFacts) -> Element<'a, Message> {
    let words = t_with(
        "copy_line",
        &[
            ("when", &copy_date(copy)),
            ("contents", &copy_contents(copy)),
        ],
    );
    let look = Message::Copies(CopiesMessage::Look(copy.path.clone()));
    buttons::line(typo, &words, look).width(Fill).into()
}

fn buttons_row(buttons: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    row(buttons).spacing(10).wrap().vertical_spacing(8).into()
}
