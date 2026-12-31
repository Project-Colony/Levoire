//! What the keys do, on each screen.

use super::copies::{Copies, CopiesMessage};
use super::{App, Message};
use crate::preferences;
use crate::reading::{Action, NovelChange, Panel, Reader, Zoom};
use crate::shelves::{Shelf, Toward};
use iced::Task;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event, Key, Modifiers};

/// A key with its modifiers.
struct Press {
    key: Key,
    physical: Physical,
    modifiers: Modifiers,
    /// What it types.
    text: Option<String>,
    /// The keyboard repeats it. A key held down goes on moving and typing, but
    /// it opens, leaves and answers nothing: only a new press does.
    is_held: bool,
}

impl Press {
    fn is(&self, named: Named) -> bool {
        self.key == Key::Named(named)
    }

    /// A letter, whatever the keyboard writes with Shift or another alphabet.
    fn letter(&self) -> Option<char> {
        self.key
            .to_latin(self.physical)
            .map(|key| key.to_ascii_lowercase())
    }

    fn has_no_modifier(&self) -> bool {
        self.modifiers.is_empty()
    }
}

impl App {
    pub(super) fn key(&mut self, event: Event) -> Task<Message> {
        if let Event::KeyReleased {
            key, physical_key, ..
        } = &event
        {
            return self.key_released(key, *physical_key);
        }
        let Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            text,
            repeat,
            ..
        } = event
        else {
            return Task::none();
        };
        let press = Press {
            key,
            physical: physical_key,
            modifiers,
            text: text.map(|text| text.to_string()),
            is_held: repeat,
        };

        if press.is_held && press.is(Named::Escape) {
            return Task::none();
        }
        if !press.is_held
            && let Some(task) = self.everywhere(&press)
        {
            return task;
        }
        if self.preferences_open {
            return self.preferences_key(&press);
        }
        if self.sheet.is_some() {
            if press.is(Named::Escape) {
                self.sheet = None;
            }
            return Task::none();
        }
        if self.is_reading() {
            return self.reading_key(&press);
        }
        self.shelves_key(&press)
    }

    /// Ends what lasts as long as a key is held.
    fn key_released(&mut self, key: &Key, physical: Physical) -> Task<Message> {
        let is_loupe = key.to_latin(physical).is_some_and(is_z);
        // Another key can have taken over since this one went down.
        let is_move = self.moving_key.as_ref() == Some(key);
        if is_move {
            self.moving_key = None;
        }
        self.with_reader(|reader, desk| {
            if is_loupe {
                reader.act(Action::Loupe(false), desk)
            } else if is_move {
                reader.release_key(desk)
            } else {
                Task::none()
            }
        })
    }

    fn everywhere(&mut self, press: &Press) -> Option<Task<Message>> {
        if press.is(Named::F11) {
            return Some(self.toggle_fullscreen());
        }
        if press.is(Named::F1) {
            self.preferences_open = true;
            self.category = preferences::SHORTCUTS;
            return Some(Task::none());
        }
        if press.modifiers.command() && !press.modifiers.alt() {
            return match press.letter()? {
                'o' => Some(self.update(Message::PickFile)),
                'q' => Some(self.close()),
                'z' if !self.is_reading() => Some(self.update(Message::Undo)),
                ',' => Some(self.update(Message::TogglePreferences)),
                _ => None,
            };
        }
        None
    }

    fn preferences_key(&mut self, press: &Press) -> Task<Message> {
        match press.key {
            Key::Named(Named::Escape) if matches!(self.copies, Copies::Closed) => {
                return self.update(Message::TogglePreferences);
            }
            Key::Named(Named::Escape) => {
                return self.update(Message::Copies(CopiesMessage::Cancel));
            }
            Key::Named(Named::ArrowDown) => {
                self.category = (self.category + 1).min(preferences::ABOUT);
            }
            Key::Named(Named::ArrowUp) => self.category = self.category.saturating_sub(1),
            Key::Named(Named::PageDown) => return super::view::scroll_preferences(400.0),
            Key::Named(Named::PageUp) => return super::view::scroll_preferences(-400.0),
            _ => {}
        }
        Task::none()
    }

    fn shelves_key(&mut self, press: &Press) -> Task<Message> {
        let command = press.modifiers.command();
        let toward = match press.key {
            Key::Named(Named::ArrowLeft) => Some(Toward::Left),
            Key::Named(Named::ArrowRight) => Some(Toward::Right),
            Key::Named(Named::ArrowUp) => Some(Toward::Up),
            Key::Named(Named::ArrowDown) => Some(Toward::Down),
            Key::Named(Named::Home) if command => Some(Toward::Top),
            Key::Named(Named::End) if command => Some(Toward::Bottom),
            Key::Named(Named::Home) => Some(Toward::First),
            Key::Named(Named::End) => Some(Toward::Last),
            _ => None,
        };
        if let Some(toward) = toward {
            return self.shelves.move_focus(toward).map(Message::Shelves);
        }
        match press.key {
            Key::Named(Named::PageDown) => self.shelves.glide_screen(true),
            Key::Named(Named::PageUp) => self.shelves.glide_screen(false),
            Key::Named(_) if press.is_held => {}
            Key::Named(Named::Escape) => return self.leave(),
            Key::Named(Named::F5) => return self.update(Message::Refresh),
            Key::Named(Named::Enter) if command => {
                let shelf = self.shelves.focus().map(|spot| spot.shelf.clone());
                if self.shelves.opened().is_some() {
                    return self.update(Message::AllShelves);
                }
                if let Some(shelf) = shelf.filter(|shelf| *shelf != Shelf::Reading) {
                    let task = self.shelves.open_shelf(Some(shelf));
                    return task.map(Message::Shelves);
                }
            }
            Key::Named(Named::Enter | Named::Space) => return self.update(Message::OpenFocused),
            Key::Named(Named::ContextMenu | Named::F10) => {
                if let Some(spot) = self.shelves.focus().cloned() {
                    return self.open_sheet(spot);
                }
            }
            _ if command && press.letter() == Some('f') => {
                return self.update(Message::OpenSearch);
            }
            _ => {
                // Typing anywhere searches.
                let typed = press.text.as_deref().unwrap_or_default();
                let is_text = !typed.is_empty() && !typed.chars().any(char::is_control);
                if is_text && !command && !press.modifiers.alt() {
                    let mut query = self.shelves.query().unwrap_or_default().to_string();
                    query.push_str(typed);
                    return self.search(query);
                }
            }
        }
        Task::none()
    }

    /// Closes a warning, which stays until then. The other words leave by
    /// themselves, so they do not take the key.
    fn close_warning(&mut self) -> bool {
        let is_bad = self.notice.as_ref().is_some_and(|notice| notice.is_bad);
        if is_bad {
            self.notice = None;
        }
        is_bad
    }

    /// One step back at a time: the search, the series, the volume, then the
    /// focus.
    fn leave(&mut self) -> Task<Message> {
        if self.close_warning() {
            return Task::none();
        }
        if self.shelves.query().is_some() {
            return self.update(Message::CloseSearch);
        }
        if self.shelves.opened().is_some() {
            return self.update(Message::AllShelves);
        }
        if self.shelves.is_unbound() {
            return self.update(Message::CloseVolume);
        }
        if self.fullscreen {
            return self.toggle_fullscreen();
        }
        self.shelves.set_focus(None).map(Message::Shelves)
    }

    fn reading_key(&mut self, press: &Press) -> Task<Message> {
        if press.is(Named::Escape) {
            return self.leave_page();
        }
        let reader = self.reader.as_ref();
        let Some(action) = reading_action(press, reader) else {
            return Task::none();
        };
        if press.is_held {
            // In a strip, the first press moves until the key is let go.
            let is_done = reader.is_some_and(|reader| {
                // A screen of text for each press: nobody reads faster.
                let is_page = reader.is_text() && !matches!(action, Action::Line(_));
                is_page
                    || reader.is_between_chapters(&action)
                    || reader.is_held()
                    || reader.is_steady()
            });
            if is_done || !action.is_move() {
                return Task::none();
            }
            return self.reading_message(crate::reading::Message::Do(action));
        }
        if action.is_move() {
            self.moving_key = Some(press.key.clone());
        }
        self.reading_message(crate::reading::Message::Key(action))
    }

    /// The panels, then the full screen, then the book.
    fn leave_page(&mut self) -> Task<Message> {
        if self.close_warning() {
            return Task::none();
        }
        let now = self.now;
        let was_over = self
            .reader
            .as_mut()
            .is_some_and(|reader| reader.step_out(now));
        if was_over {
            return Task::none();
        }
        if self.fullscreen {
            return self.toggle_fullscreen();
        }
        self.close_book()
    }
}

fn is_z(letter: char) -> bool {
    letter.eq_ignore_ascii_case(&'z')
}

/// The keys that a novel has in place of those of a comic. `None` for the ones
/// that are the same.
fn novel_action(press: &Press, reader: &Reader) -> Option<Action> {
    let shift = press.modifiers.shift();
    if press.is(Named::F3) {
        return Some(Action::NextMatch(!shift));
    }
    if press.is(Named::Enter) && (reader.is_in_contents() || reader.link_in_focus().is_some()) {
        return Some(Action::Follow);
    }
    if press.modifiers.alt() {
        return None;
    }
    if press.modifiers.command() {
        return (press.letter()? == 'f').then_some(Action::Show(Panel::Find));
    }
    if press.text.as_deref() == Some("/") {
        return Some(Action::Show(Panel::Find));
    }
    Some(match press.letter()? {
        'n' => Action::NextLink(!shift),
        'c' => Action::Contents,
        'h' => Action::Novel(NovelChange::Line),
        'w' => Action::Novel(NovelChange::Column),
        'j' => Action::Novel(NovelChange::Justified),
        's' => Action::Novel(NovelChange::Serif),
        _ => return None,
    })
}

/// The keys that a document has besides those of a comic.
fn document_action(press: &Press, reader: &Reader) -> Option<Action> {
    let shift = press.modifiers.shift();
    if press.is(Named::F3) {
        return Some(Action::NextMatch(!shift));
    }
    if press.is(Named::Enter) && reader.page_link_in_focus().is_some() {
        return Some(Action::Follow);
    }
    if press.modifiers.alt() {
        return None;
    }
    if press.modifiers.command() {
        return (press.letter()? == 'f').then_some(Action::Show(Panel::Find));
    }
    if press.text.as_deref() == Some("/") {
        return Some(Action::Show(Panel::Find));
    }
    (press.letter()? == 'n').then_some(Action::NextLink(!shift))
}

fn reading_action(press: &Press, reader: Option<&Reader>) -> Option<Action> {
    let shift = press.modifiers.shift();
    if let Some(action) = reader
        .filter(|reader| reader.is_document())
        .and_then(|reader| document_action(press, reader))
    {
        return Some(action);
    }
    if let Some(action) = reader
        .filter(|reader| reader.is_text())
        .and_then(|reader| novel_action(press, reader))
    {
        return Some(action);
    }
    if press.modifiers.command() {
        return Some(match &press.key {
            Key::Named(Named::PageDown) => Action::Chapter(true),
            Key::Named(Named::PageUp) => Action::Chapter(false),
            key => {
                // The row of digits is found by its place: on a French
                // keyboard, digits need Shift.
                let typed = press.text.as_deref().unwrap_or_default();
                let code = match press.physical {
                    Physical::Code(code) => Some(code),
                    Physical::Unidentified(_) => None,
                };
                match (key.as_ref(), code) {
                    (Key::Character("+" | "="), _) | (_, Some(Code::NumpadAdd)) => {
                        Action::Zoom(Zoom::In)
                    }
                    (Key::Character("-"), _) | (_, Some(Code::NumpadSubtract)) => {
                        Action::Zoom(Zoom::Out)
                    }
                    (_, Some(Code::Digit0 | Code::Numpad0)) => Action::Zoom(Zoom::Usual),
                    _ if typed == "+" => Action::Zoom(Zoom::In),
                    _ => match press.letter()? {
                        'd' => Action::ToggleBookmark,
                        'g' => Action::Show(Panel::GoTo(String::new())),
                        _ => return None,
                    },
                }
            }
        });
    }
    Some(match press.key {
        Key::Named(Named::Space) => Action::Step(!shift),
        Key::Named(Named::PageDown) => Action::Step(true),
        Key::Named(Named::PageUp) => Action::Step(false),
        Key::Named(Named::ArrowDown) => Action::Line(true),
        Key::Named(Named::ArrowUp) => Action::Line(false),
        Key::Named(Named::ArrowLeft) if press.modifiers.alt() => Action::Return(true),
        Key::Named(Named::ArrowRight) if press.modifiers.alt() => Action::Return(false),
        Key::Named(Named::ArrowLeft) => Action::TurnLeft,
        Key::Named(Named::ArrowRight) => Action::TurnRight,
        Key::Named(Named::Home) => Action::Start,
        Key::Named(Named::End) => Action::End,
        Key::Named(Named::Backspace) => Action::Return(!shift),
        Key::Named(Named::Tab) => Action::ShowControls,
        Key::Named(Named::Enter) if reader?.has_failed() => Action::Retry,
        // The second press on the offer of the next chapter.
        Key::Named(Named::Enter) => Action::Chapter(reader?.offered()?),
        _ if press.has_no_modifier() => match press.letter()? {
            'l' => Action::ToggleMode,
            'w' => Action::ToggleFit,
            'd' => Action::ToggleDirection,
            'b' => Action::Show(Panel::Bookmarks),
            'g' => Action::Show(Panel::GoTo(String::new())),
            'r' => Action::Retry,
            'f' => Action::Fullscreen,
            'a' => Action::Steady,
            't' => Action::TogglePairs,
            'p' => Action::ShiftPairs,
            'm' => Action::ToggleMargins,
            'z' => Action::Loupe(true),
            'c' => Action::Contents,
            _ => return None,
        },
        _ => return None,
    })
}
