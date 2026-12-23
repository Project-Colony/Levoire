//! The line at the edge of a novel. It is the whole book, and its marks are the
//! chapters, the bookmarks and what a search found. Under the pointer it gives
//! their names, in place of a list beside the page.

use super::OpenNovel;
use crate::epub::{Entry, Spot};
use crate::i18n::t_with;
use crate::reader::Position;
use crate::reading::draw::{PageView, plain};
use crate::reading::thread::{THIN, WIDE, share};
use crate::reading::{Drag, Reader};
use crate::wording;
use colony_ui::theme::{Palette, contrast_on};
use iced::advanced::Renderer as _;
use iced::advanced::renderer::Quad;
use iced::{Border, Point, Rectangle, Renderer, Vector};

/// How near a mark a click goes to the mark itself, in pixels.
const NEAR: f32 = 6.0;
/// The room for the names, at most, and the size of their letters.
const NAMES: f32 = 340.0;
const LETTERS: u16 = 12;

/// The mark next to a click on the line: a chapter or a bookmark.
pub fn mark_near(reader: &Reader, share: f64) -> Option<Position> {
    let open = reader.novel()?;
    let height = f64::from(reader.size.height);
    // With the names shown, a click is on one of them.
    let named = names(reader, Some(share)).into_iter().find(|name| {
        let y = (share * height) as f32;
        (name.top..name.top + name.height).contains(&y)
    });
    if let Some(name) = named {
        return Some(open.novel.position(open.novel.contents[name.entry].spot));
    }
    let marks = reader.bookmarks.iter().map(|mark| mark.place.position);
    let near = marks.filter_map(|position| {
        let there = open.novel.share(open.novel.spot_at(position));
        let apart = ((there - share).abs() * height) as f32;
        (apart <= NEAR).then_some((apart, position))
    });
    near.min_by(|(left, _), (right, _)| left.total_cmp(right))
        .map(|(_, position)| position)
}

/// The name of a chapter beside the line.
struct Name {
    entry: usize,
    top: f32,
    height: f32,
}

/// The same with its words, where it is drawn.
struct Label {
    words: String,
    bounds: Rectangle,
    is_chosen: bool,
}

/// The entry that a share of the book is in: the last one before it.
fn entry_at(entries: &[Entry], share: f64) -> usize {
    entries
        .partition_point(|entry| entry.share <= share + 1e-9)
        .max(1)
        - 1
}

/// The names that show, each as near its mark as can be. Around `share`, where the
/// pointer is, none is left out: the others make room for them.
fn names(reader: &Reader, share: Option<f64>) -> Vec<Name> {
    let Some(open) = reader.novel() else {
        return Vec::new();
    };
    let entries = &open.novel.contents;
    if entries.is_empty() {
        return Vec::new();
    }
    let height = wording::typography().sz(LETTERS) * 1.3 + 8.0;
    let window = reader.size.height;
    let y_of = |entry: usize| {
        let y = entries[entry].share as f32 * window;
        y.min(window - height)
    };
    let middle = match (open.cursor, share) {
        (Some(cursor), _) => cursor,
        (None, Some(share)) => entry_at(entries, share),
        (None, None) => entry_at(entries, open.novel.share(open.spot)),
    };
    let own = y_of(middle);
    let mut names = vec![Name {
        entry: middle,
        top: own,
        height,
    }];
    let mut free = own;
    for entry in (0..middle).rev() {
        let top = y_of(entry).min(free - height);
        if top < 0.0 {
            break;
        }
        free = top;
        names.push(Name { entry, top, height });
    }
    let mut free = own + height;
    for entry in middle + 1..entries.len() {
        let top = y_of(entry).max(free);
        if top + height > window {
            break;
        }
        free = top + height;
        names.push(Name { entry, top, height });
    }
    names
}

/// What is written beside the line: the names around `pointed`, or around the one
/// that the arrows are on.
fn labels(reader: &Reader, pointed: Option<f64>) -> Vec<Label> {
    let Some(open) = reader.novel() else {
        return Vec::new();
    };
    let typo = wording::typography();
    let size = typo.sz(LETTERS);
    let room = (reader.size.width - WIDE - 40.0).clamp(40.0, NAMES * typo.scale);
    let place = |words: &str, top: f32, height: f32| {
        let width = wording::width(words, size, typo.regular) + 18.0;
        Rectangle {
            x: reader.size.width - WIDE - 8.0 - width,
            y: top,
            width,
            height,
        }
    };
    let entries = &open.novel.contents;
    if entries.is_empty() {
        let Some(share) = pointed else {
            return Vec::new();
        };
        let words = t_with("novel_percent", &[("percent", &wording::percent(share))]);
        let height = size * 1.3 + 8.0;
        let top = share as f32 * reader.size.height - height / 2.0;
        let top = top.clamp(4.0, (reader.size.height - height - 4.0).max(4.0));
        return vec![Label {
            bounds: place(&words, top, height),
            words,
            is_chosen: false,
        }];
    }
    let chosen = open
        .cursor
        .or(pointed.map(|share| entry_at(entries, share)));
    let label = |name: Name| {
        let entry = &entries[name.entry];
        let is_chosen = chosen == Some(name.entry);
        let words = if is_chosen {
            // Where the line is dragged to, or where the chapter starts.
            let there = pointed
                .filter(|_| open.cursor.is_none())
                .unwrap_or(entry.share);
            t_with(
                "novel_place",
                &[
                    ("part", &entry.title),
                    ("percent", &wording::percent(there)),
                ],
            )
        } else {
            format!("{}{}", "  ".repeat(usize::from(entry.level)), entry.title)
        };
        let words = wording::fitted(&words, size, typo.regular, room);
        Label {
            bounds: place(&words, name.top, name.height - 2.0),
            words,
            is_chosen,
        }
    };
    names(reader, pointed).into_iter().map(label).collect()
}

/// Whether the pointer is on one of the names, while they show.
pub fn is_on_a_name(reader: &Reader, at: Point) -> bool {
    let is_shown = reader.wide.is_there() || reader.is_in_contents();
    if !is_shown || !reader.is_text() || at.x < reader.size.width - WIDE - NAMES * 2.0 {
        return false;
    }
    let share = f64::from(at.y / reader.size.height);
    let labels = labels(reader, Some(share)).into_iter();
    let mut labels = labels;
    labels.any(|label| label.bounds.expand(4.0).contains(at))
}

impl Reader {
    /// Shows the contents beside the line, or hides them.
    pub(in crate::reading) fn toggle_contents(&mut self) {
        if let Some(open) = self.novel_mut() {
            let entries = &open.novel.contents;
            open.cursor = match open.cursor {
                None if !entries.is_empty() => Some(entry_at(entries, open.novel.share(open.spot))),
                _ => None,
            };
        }
    }

    pub(super) fn move_in_contents(&mut self, down: bool) {
        if let Some(open) = self.novel_mut()
            && let Some(cursor) = &mut open.cursor
        {
            let last = open.novel.contents.len() - 1;
            *cursor = if down {
                (*cursor + 1).min(last)
            } else {
                cursor.saturating_sub(1)
            };
        }
    }

    /// The chapter that Enter opens, when the keyboard is in the contents.
    pub(super) fn chosen_entry(&mut self) -> Option<Spot> {
        let open = self.novel_mut()?;
        let cursor = open.cursor.take()?;
        Some(open.novel.contents[cursor].spot)
    }

    /// Whether the keyboard is in the contents.
    pub fn is_in_contents(&self) -> bool {
        self.novel().is_some_and(|open| open.cursor.is_some())
    }

    pub(in crate::reading) fn leave_contents(&mut self) -> bool {
        let cursor = self.novel_mut().and_then(|open| open.cursor.take());
        cursor.is_some()
    }
}

impl PageView<'_> {
    pub(super) fn novel_thread(
        &self,
        renderer: &mut Renderer,
        open: &OpenNovel,
        bounds: Rectangle,
    ) {
        let reader = self.reader;
        let dragged = match reader.drag {
            Some(Drag::Thread { share, .. }) => Some(share),
            _ => None,
        };
        let wide = if open.cursor.is_some() {
            1.0
        } else {
            reader.wide.value(self.now)
        };
        let novel = &open.novel;
        let read = open.share(reader.page_height());
        let mark = |share: f64, long: f32, thickness: f32, away: f32| Rectangle {
            x: bounds.x + bounds.width - away - thickness,
            y: (bounds.y + (share as f32 * bounds.height - long / 2.0))
                .clamp(bounds.y, bounds.y + bounds.height - long),
            width: thickness,
            height: long,
        };
        // The line goes to the inner side of the room for the marks.
        let away = THIN + (WIDE - 2.0 * THIN) * wide;
        renderer.with_layer(bounds, |renderer| {
            if wide > 0.0 {
                let room = Rectangle {
                    x: bounds.x + bounds.width - WIDE * wide,
                    width: WIDE * wide,
                    ..bounds
                };
                renderer.fill_quad(plain(room), Palette::BG_CARD().scale_alpha(wide));
            }
            let ground = Palette::TEXT_PRIMARY().scale_alpha(0.13);
            let line = |to: f64| Rectangle {
                height: bounds.height * to as f32,
                ..mark(0.0, 0.0, THIN, away)
            };
            renderer.fill_quad(plain(line(1.0)), ground);
            let shown = dragged.unwrap_or(read);
            renderer.fill_quad(plain(line(shown)), Palette::ACCENT());
            for entry in &novel.contents {
                if entry.level > 0 && wide < 1.0 {
                    continue;
                }
                let long = 18.0 - 5.0 * f32::from(entry.level);
                let length = THIN + (long - THIN) * wide;
                let color = if wide > 0.5 {
                    Palette::TEXT_MUTED()
                } else {
                    super::draw::page_color()
                };
                let from = away - if wide > 0.5 { length + 3.0 } else { 0.0 };
                renderer.fill_quad(plain(mark(entry.share, 2.0, length, from)), color);
            }
            if let Some(find) = open.find() {
                // Many matches can be on one pixel of the line.
                let mut last = f32::MIN;
                for found in &find.matches {
                    let tick = mark(found.share, 2.0, THIN + 8.0, away);
                    if tick.y - last >= 2.0 {
                        renderer.fill_quad(plain(tick), Palette::WARNING());
                        last = tick.y;
                    }
                }
            }
            for bookmark in &reader.bookmarks {
                let spot = novel.spot_at(bookmark.place.position);
                let ribbon = mark(novel.share(spot), 5.0, THIN + 6.0 + 8.0 * wide, away);
                renderer.fill_quad(plain(ribbon), Palette::ERROR_LIGHT());
            }
            if let Some(left) = reader.history.last()
                && left.book == reader.book.id
            {
                let size = THIN + 2.0 + 4.0 * wide;
                let there = novel.share(novel.spot_at(left.place.position));
                let dot = mark(there, size, size, away + THIN / 2.0 - size / 2.0);
                renderer.fill_quad(
                    Quad {
                        bounds: dot,
                        border: Border::default().rounded(size / 2.0),
                        ..Quad::default()
                    },
                    Palette::TEXT_PRIMARY(),
                );
            }
            if reader.is_secret() {
                self.closed_eye(renderer, bounds);
            }
        });
        if wide < 1.0 {
            return;
        }
        let under = reader.pointer.and_then(|at| share(reader, at));
        let corner = Vector::new(bounds.x, bounds.y);
        renderer.with_layer(bounds, |renderer| {
            for label in labels(reader, dragged.or(under)) {
                self.name(renderer, label, corner, bounds);
            }
        });
    }

    fn name(&self, renderer: &mut Renderer, label: Label, corner: Vector, clip: Rectangle) {
        let (ground, ink) = if label.is_chosen {
            (Palette::ACCENT(), contrast_on(Palette::ACCENT()))
        } else {
            (Palette::BG_CARD(), Palette::TEXT_PRIMARY())
        };
        let bounds = label.bounds + corner;
        renderer.fill_quad(
            Quad {
                bounds,
                border: Border {
                    color: Palette::BORDER_SUBTLE(),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..Quad::default()
            },
            ground,
        );
        self.write(
            renderer,
            label.words,
            bounds.center(),
            (self.typo.sz(LETTERS), self.typo.regular, ink),
            (bounds.width, clip),
        );
    }
}
