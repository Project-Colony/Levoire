//! The contents of a document, or the parts of a volume, in a card over the page.

use super::{Action, Message, Panel, Reader, Stage};
use crate::i18n::t;
use crate::wording;
use colony_ui::Typography;
use colony_ui::theme::Palette;
use iced::time::Instant;
use iced::widget::scrollable::RelativeOffset;
use iced::widget::{Column, button, column, container, operation, row, scrollable, space, text};
use iced::{Border, Center, Element, Fill, Length, Padding, Task};

const LIST: &str = "contents";
/// How much a part is moved in from the one it belongs to, and how many times.
const INSIDE: f32 = 16.0;
const DEEPEST: u8 = 5;

impl Reader {
    pub(super) fn has_contents(&self) -> bool {
        matches!(&self.stage, Stage::Open(open) if !open.current.parts.is_empty())
    }

    /// Opens the card, with the part being read in sight, or closes it.
    pub(super) fn show_contents(&mut self, now: Instant) -> Task<Message> {
        if self
            .panel
            .take_if(|panel| *panel == Panel::Contents)
            .is_some()
        {
            return Task::none();
        }
        if !self.has_contents() {
            if matches!(self.stage, Stage::Open(_)) {
                self.say(t("contents_none").to_string(), None, now);
            }
            return Task::none();
        }
        self.panel = Some(Panel::Contents);
        let Stage::Open(open) = &self.stage else {
            return Task::none();
        };
        let count = open.current.parts.len();
        let here = self.part_here().unwrap_or(0);
        let y = here as f32 / count.saturating_sub(1).max(1) as f32;
        operation::snap_to(LIST, RelativeOffset { x: 0.0, y })
    }

    /// The rank of the part that is at the top of the window.
    fn part_here(&self) -> Option<usize> {
        let Stage::Open(open) = &self.stage else {
            return None;
        };
        let reading = open.chapters.current();
        open.current.part_rank(reading.place_of_title())
    }
}

pub fn contents<'a>(reader: &'a Reader, typo: &Typography) -> Element<'a, Message> {
    let Stage::Open(open) = &reader.stage else {
        return space().into();
    };
    let here = reader.part_here();
    let parts = &open.current.parts;
    let first = parts.iter().map(|part| part.level).min().unwrap_or(0);
    let room = (reader.size.width - 40.0).min(436.0 * typo.scale);
    let lines = parts.iter().enumerate().map(|(rank, part)| {
        let is_here = here == Some(rank);
        let level = (part.level - first).min(DEEPEST);
        let inside = INSIDE * f32::from(level) * typo.scale;
        let font = if level == 0 { typo.bold } else { typo.regular };
        let number = (part.position.page + 1).to_string();
        let left = room - inside - wording::width(&number, typo.sz(12), typo.regular) - 60.0;
        let name = wording::fitted(&part.name, typo.sz(13), font, left.max(40.0));
        let line = row![
            text(name).size(typo.sz(13)).font(font).width(Fill),
            text(number)
                .size(typo.sz(12))
                .font(typo.regular)
                .color(Palette::TEXT_MUTED()),
        ]
        .spacing(10)
        .align_y(Center);
        button(line)
            .on_press(Message::Do(Action::GoTo(part.position)))
            .width(Fill)
            .padding(Padding::from([5, 10]).left(10.0 + inside))
            .style(move |_, status| {
                let is_under = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: is_under.then(|| Palette::BG_CARD_HOVER().into()),
                    text_color: if is_here {
                        Palette::ACCENT()
                    } else {
                        Palette::TEXT_PRIMARY()
                    },
                    border: Border::default().rounded(8),
                    ..button::Style::default()
                }
            })
            .into()
    });
    // The scrollbar is over the right edge.
    let list = Column::with_children(lines).padding(Padding::ZERO.right(12));
    let height = (reader.size.height * 0.6).max(80.0);
    let title = text(t("panel_contents")).size(typo.sz(13)).font(typo.bold);
    column![
        container(title).padding(Padding::ZERO.left(10)),
        container(scrollable(list).id(LIST).height(Length::Shrink)).max_height(height),
    ]
    .spacing(8)
    .width(room)
    .into()
}
