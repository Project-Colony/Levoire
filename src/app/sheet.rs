//! The sheet of one book: what is known of it and what can be done with it.

use super::Message;
use crate::buttons;
use crate::i18n::{t, t_with};
use crate::library::{BookId, Bookmark, Library, Place, Presence, Series};
use crate::shelves::Shelves;
use crate::wording;
use colony_ui::Typography;
use colony_ui::theme::Palette;
use iced::widget::{Column, column, container, image, row, scrollable, space, text};
use iced::{ContentFit, Element, Fill, Length, Size};

/// How many other places of a file are named.
const MOST_COPIES: usize = 4;

pub struct Sheet {
    pub book: BookId,
    pub bookmarks: Vec<Bookmark>,
}

#[derive(Debug, Clone)]
pub enum SheetAction {
    Close,
    Open,
    FromStart,
    /// Opens the book and writes nothing of it.
    Secretly,
    /// Opens the book at a bookmark.
    At(Place),
    Read(bool),
    AllBefore,
    PutBack,
    Forget,
    /// All the books of a series whose files are gone.
    ForgetSeries,
    ShowFile,
    WholeSeries,
}

/// "Everything before is read (59 chapters)".
fn counted_as(series: &Series, key: &str, count: usize) -> String {
    t_with(key, &[("count", &wording::count_as(series, count))])
}

impl Sheet {
    pub fn new(book: BookId) -> Self {
        Self {
            book,
            bookmarks: Vec::new(),
        }
    }

    pub fn view<'a>(
        &'a self,
        library: &'a Library,
        shelves: &'a Shelves,
        typo: &Typography,
        window: Size,
    ) -> Option<Element<'a, Message>> {
        let (series, index) = library.find(self.book)?;
        let book = &series.books[index];
        let progress = &book.progress;
        let is_here = book.presence == Presence::Here;
        let quiet = |words: String| {
            text(words)
                .size(typo.sz(12))
                .font(typo.regular)
                .color(Palette::TEXT_MUTED())
        };

        let mut facts = column![
            text(wording::full_name(Some(series), book))
                .size(typo.sz(17))
                .font(typo.bold)
                .color(Palette::TEXT_PRIMARY()),
            quiet(wording::state(book)),
        ]
        .spacing(5)
        .width(Fill);
        if let Some(pages) = book.pages {
            facts = facts.push(if book.is_partial {
                quiet(wording::damage(pages)).color(Palette::WARNING())
            } else {
                quiet(wording::counted("count_pages", pages))
            });
        }
        facts = facts.push(quiet(book.path.display().to_string()));
        if !book.copies.is_empty() {
            facts = facts.push(quiet(wording::counted("copies_of_file", book.copies.len())));
            for copy in book.copies.iter().take(MOST_COPIES) {
                facts = facts.push(quiet(copy.path.display().to_string()));
            }
        }

        let cover = book.cover.as_deref().and_then(|path| shelves.cover(path));
        let is_narrow = window.width < 420.0 * typo.scale;
        let head = row![]
            .push(cover.filter(|_| !is_narrow).map(|cover| {
                image(cover.clone())
                    .width(98)
                    .height(140)
                    .content_fit(ContentFit::Cover)
                    .border_radius(3.0)
            }))
            .push(facts)
            .spacing(16);

        let does = |action| Message::Sheet(action);
        let mut main = row![].spacing(8);
        if is_here && book.problem.is_none() {
            let label = if progress.is_under_way() {
                "action_go_on"
            } else {
                "action_read"
            };
            main = main.push(buttons::primary(typo, t(label), does(SheetAction::Open)));
            if progress.is_under_way() {
                main = main.push(buttons::secondary(
                    typo,
                    t("action_from_start"),
                    does(SheetAction::FromStart),
                ));
            }
        }

        let mut actions: Vec<(String, SheetAction)> = Vec::new();
        if !progress.finished {
            actions.push((t("action_mark_read").into(), SheetAction::Read(true)));
        }
        if progress.finished || progress.opened.is_some() {
            actions.push((t("action_mark_unread").into(), SheetAction::Read(false)));
        }
        let before = library.unread_before(book.id).len();
        if before > 0 {
            let words = counted_as(series, "action_all_before", before);
            actions.push((words, SheetAction::AllBefore));
        }
        if library
            .reading()
            .iter()
            .any(|reading| reading.id == book.id)
        {
            actions.push((t("action_put_back").into(), SheetAction::PutBack));
        }
        if !series.is_alone() && shelves.opened().is_none() {
            let count = wording::count(series);
            let words = t_with("action_whole_series", &[("count", &count)]);
            actions.push((words, SheetAction::WholeSeries));
        }
        match book.presence {
            Presence::Here => {
                if book.problem.is_none() {
                    actions.push((t("action_secretly").into(), SheetAction::Secretly));
                }
                actions.push((t("action_show_file").into(), SheetAction::ShowFile));
            }
            Presence::Missing => {
                actions.push((t("action_forget").into(), SheetAction::Forget));
                if series.is_missing() && !series.is_alone() {
                    let words = wording::counted("action_forget_series", series.books.len());
                    actions.push((words, SheetAction::ForgetSeries));
                }
            }
            // Its file is there, on a disk that comes back.
            Presence::Away => {}
        }
        let actions = actions
            .into_iter()
            .map(|(words, action)| buttons::line(typo, &words, does(action)).width(Fill).into());

        let mut content = column![head].spacing(14);
        if is_here && book.problem.is_none() {
            content = content.push(main.wrap().vertical_spacing(8));
        }
        content = content.push(Column::with_children(actions).spacing(1));
        if !self.bookmarks.is_empty() && is_here {
            content = content.push(self.bookmarks(typo));
        }
        let content = scrollable(container(content).padding(20)).height(Length::Shrink);

        let close = container(buttons::glyph(
            typo,
            "\u{f00d}",
            t("action_close"),
            false,
            does(SheetAction::Close),
            1.0,
        ))
        .align_right(Fill)
        .padding(8);
        let sheet = iced::widget::stack![content, close];
        Some(
            container(sheet)
                .width((480.0 * typo.scale).min(window.width - 24.0))
                .max_height((window.height - 24.0).max(100.0))
                .style(|_| buttons::card(1.0))
                .into(),
        )
    }

    fn bookmarks<'a>(&'a self, typo: &Typography) -> Element<'a, Message> {
        let lines = self.bookmarks.iter().map(|bookmark| {
            let page = (bookmark.place.position.page + 1).to_string();
            let mut words = t_with("reading_page", &[("page", &page)]);
            if !bookmark.note.is_empty() {
                words = t_with(
                    "bookmark_line",
                    &[("page", &words), ("note", &bookmark.note)],
                );
            }
            let action = SheetAction::At(bookmark.place);
            buttons::line(typo, &words, Message::Sheet(action))
                .width(Fill)
                .into()
        });
        column![
            text(t("panel_bookmarks"))
                .size(typo.sz(13))
                .font(typo.bold)
                .color(Palette::TEXT_PRIMARY()),
            space().height(2),
            Column::with_children(lines).spacing(1),
        ]
        .into()
    }
}
