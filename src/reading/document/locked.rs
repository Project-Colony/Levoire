//! A document that opens with a password. It is asked for each time, and only kept
//! in memory while the document is open.

use crate::archive::BookError;
use crate::buttons;
use crate::i18n::t;
use crate::reading::{Action, FIELD, Message, Reader, Stage, open_file};
use colony_ui::Typography;
use colony_ui::theme::Palette;
use iced::time::Instant;
use iced::widget::{column, container, operation, row, text, text_input};
use iced::{Center, Element, Task};

/// The longest password that the format has.
const LONGEST: usize = 127;

#[derive(Debug, Default)]
pub struct Locked {
    typed: String,
    /// The last one that was typed does not open the file.
    is_wrong: bool,
}

impl Reader {
    /// The file did not open. One with a password can still be.
    pub(in crate::reading) fn failed(&mut self, error: BookError) -> Task<Message> {
        let is_wrong = error == BookError::WrongPassword;
        if !is_wrong && !(error == BookError::Locked && self.book.is_document) {
            self.stage = Stage::Failed(error);
            return Task::none();
        }
        self.stage = Stage::Locked(Locked {
            typed: String::new(),
            is_wrong,
        });
        self.ask_password()
    }

    /// Gives the keyboard to the field, when it shows.
    pub(in crate::reading) fn ask_password(&self) -> Task<Message> {
        if matches!(self.stage, Stage::Locked(_)) && self.is_whole() {
            operation::focus(FIELD)
        } else {
            Task::none()
        }
    }

    pub(in crate::reading) fn type_password(&mut self, typed: String) {
        if let Stage::Locked(locked) = &mut self.stage {
            locked.typed = typed.chars().take(LONGEST).collect();
        }
    }

    pub(in crate::reading) fn try_password(&mut self, now: Instant) -> Task<Message> {
        let Stage::Locked(locked) = &mut self.stage else {
            return Task::none();
        };
        if locked.typed.is_empty() {
            return Task::none();
        }
        self.password = std::mem::take(&mut locked.typed);
        let (task, file) = open_file(
            &self.book,
            self.choice.mode,
            &self.password,
            Message::Opened,
        );
        self.stage = Stage::Opening {
            since: now,
            at: self.book.progress.start(),
            is_by_the_end: false,
            left: None,
            _file: file,
        };
        task
    }
}

/// The field for the password, in the dark in place of the pages.
pub fn password_card<'a>(
    title: String,
    locked: &'a Locked,
    typo: &Typography,
) -> Element<'a, Message> {
    let words = if locked.is_wrong {
        text(t("password_wrong")).color(Palette::WARNING())
    } else {
        text(t("password_needed")).color(Palette::TEXT_PRIMARY())
    };
    let field = text_input(t("password_hint"), &locked.typed)
        .id(FIELD)
        .secure(true)
        .on_input(Message::Typed)
        .on_submit(Message::Submit)
        .size(typo.sz(14))
        .font(typo.regular)
        .padding([8, 12])
        .style(buttons::field_style);
    let open = buttons::primary(typo, t("password_open"), Message::Submit);
    let back = buttons::secondary(typo, t("offer_shelves"), Message::Do(Action::Close));
    let quiet = text(t("password_not_kept"))
        .size(typo.sz(12))
        .font(typo.regular)
        .color(Palette::TEXT_MUTED());
    let card = column![
        text(title).size(typo.sz(17)).font(typo.bold),
        words.size(typo.sz(13)).font(typo.regular),
        field,
        quiet,
        row![open, back]
            .spacing(10)
            .align_y(Center)
            .wrap()
            .vertical_spacing(8),
    ]
    .spacing(12);
    container(card)
        .padding(20)
        .max_width(420.0 * typo.scale)
        .style(|_| buttons::card(1.0))
        .into()
}
