//! The whole window without a screen: real files in a temporary folder, the
//! real library, and the messages that iced would carry.

use super::*;
use crate::archive::tests::Cbz;
use crate::picture::tests::page;
use ::image::ImageFormat;
use iced::advanced::image::Renderer as _;
use iced::keyboard::Key;
use iced::keyboard::key::{Named, NativeCode, Physical};
use iced::{Font, Pixels, Point, mouse};
use iced_test::Simulator;
use iced_test::core::renderer::Headless;
use iced_test::runtime::{Action as Runtime, image, task};
use std::fs;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, Once};
use tempfile::TempDir;

/// The theme, the language and the text size belong to the whole process.
static ONE_WINDOW: Mutex<()> = Mutex::new(());

pub struct Bench {
    pub app: App,
    pub folder: TempDir,
    runtime: tokio::runtime::Runtime,
    renderer: iced::Renderer,
    sender: Sender<Runtime<Message>>,
    actions: Receiver<Runtime<Message>>,
    _alone: MutexGuard<'static, ()>,
}

impl Bench {
    /// A window over an empty folder, chosen as the library when `chosen`.
    pub fn new(size: Size, chosen: bool) -> Self {
        Self::over(tempfile::tempdir().unwrap(), size, chosen)
    }

    pub fn over(folder: TempDir, size: Size, chosen: bool) -> Self {
        let alone = ONE_WINDOW.lock().unwrap_or_else(|error| error.into_inner());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let renderer = runtime
            .block_on(iced::Renderer::new(
                Font::DEFAULT,
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let books = folder.path().join("books");
        fs::create_dir_all(&books).unwrap();
        let (librarian, events) = Librarian::start(Places {
            database: folder.path().join("data").join("library.db"),
            covers: folder.path().join("covers"),
        });
        let prefs = Prefs {
            language: Language::Fr,
            folders: if chosen { vec![books] } else { Vec::new() },
            ..Prefs::default()
        };
        let app = App::new(prefs, None, Some(librarian));
        app.send(Command::SetFolders(app.prefs.folders.clone()));
        let (sender, actions) = mpsc::channel();
        let mut bench = Self {
            app,
            folder,
            runtime,
            renderer,
            sender,
            actions,
            _alone: alone,
        };
        bench.begin(Task::run(events, Message::Library));
        bench.resize(size);
        bench
    }

    /// The program closed and started again over the same files.
    pub fn restart(mut self) -> Self {
        let size = self.app.size;
        let _ = self.app.close();
        let Self { folder, _alone, .. } = self;
        drop(_alone);
        Self::over(folder, size, true)
    }

    pub fn books(&self) -> PathBuf {
        self.folder.path().join("books")
    }

    pub fn begin(&self, task: Task<Message>) {
        let Some(mut stream) = task::into_stream(task) else {
            return;
        };
        let sender = self.sender.clone();
        self.runtime.spawn(async move {
            while let Some(action) = stream.next().await {
                if sender.send(action).is_err() {
                    return;
                }
            }
        });
    }

    pub fn send(&mut self, message: Message) {
        let task = self.app.update(message);
        self.begin(task);
    }

    pub fn resize(&mut self, size: Size) {
        self.send(Message::Window(
            window::Id::unique(),
            window::Event::Resized(size),
        ));
    }

    /// Lets everything that was started come to its end.
    pub fn settle(&mut self) {
        let mut quiet = 0;
        while quiet < 9 {
            match self.actions.recv_timeout(Duration::from_millis(50)) {
                Ok(Runtime::Output(message)) => {
                    self.send(message);
                    quiet = 0;
                }
                Ok(Runtime::Image(image::Action::Allocate(handle, answer))) => {
                    let _ = answer.send(self.renderer.load_image(&handle));
                    quiet = 0;
                }
                // What iced itself does, such as moving the focus.
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    let library = self.app.library();
                    let busy = !self.app.knows_library
                        || library.searching
                        || library.to_examine > 0
                        || self.app.is_moving();
                    quiet = if busy { 0 } else { quiet + 1 };
                    self.send(Message::Frame(Instant::now()));
                }
                Err(RecvTimeoutError::Disconnected) => unreachable!("the bench holds a sender"),
            }
        }
    }

    pub fn ui(&self) -> Simulator<'_, Message> {
        static FONTS: Once = Once::new();
        let mut settings = iced::Settings {
            default_font: colony_ui::ui_font(),
            ..iced::Settings::default()
        };
        FONTS.call_once(|| settings.fonts = colony_ui::fonts::BYTES.map(Into::into).into());
        Simulator::with_size(settings, self.app.size, self.app.view())
    }

    /// Sends events to the window as it is, with the pointer at a place.
    pub fn point(&mut self, at: Point, events: impl IntoIterator<Item = Event>) {
        let mut ui = self.ui();
        ui.point_at(at);
        let moved = Event::Mouse(mouse::Event::CursorMoved { position: at });
        let _ = ui.simulate(std::iter::once(moved).chain(events));
        let messages: Vec<_> = ui.into_messages().collect();
        for message in messages {
            self.send(message);
        }
    }

    pub fn click(&mut self, at: Point) {
        self.point(at, iced_test::simulator::click());
        // The release is for what the press has changed.
        self.point(
            at,
            [Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))],
        );
    }

    pub fn key(&mut self, named: Named) {
        self.press(Key::Named(named), keyboard::Modifiers::empty());
    }

    pub fn press(&mut self, key: Key, modifiers: keyboard::Modifiers) {
        let text = match &key {
            Key::Character(letter) => Some(letter.clone()),
            _ => None,
        };
        self.send(Message::Key(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
            text,
            repeat: false,
        }));
    }

    pub fn type_text(&mut self, text: &str) {
        for letter in text.chars() {
            let letter = letter.to_string();
            self.press(Key::Character(letter.into()), keyboard::Modifiers::empty());
        }
    }

    /// Adds a book of pages of one size.
    fn add(&self, name: &str, pages: u32, size: (u32, u32)) {
        let path = self.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut book = Cbz::new().file("name.txt", name);
        for number in 0..pages {
            let picture = page(size.0, size.1 + number, ImageFormat::Png);
            book = book.file(&format!("{number:03}.png"), picture);
        }
        book.save(&path);
    }

    fn book(&self, name: &str) -> Book {
        let library = self.app.library();
        let mut books = library.series.iter().flat_map(|series| &series.books);
        books
            .find(|book| book.path.ends_with(name))
            .unwrap_or_else(|| panic!("{name} is not in the library"))
            .clone()
    }

    fn reading(&self) -> &str {
        let reader = self.app.reader.as_ref().unwrap();
        assert!(reader.is_whole());
        &reader.book().title
    }
}

const WINDOW: Size = Size::new(1_160.0, 560.0);

/// Three chapters of a strip, and a book alone.
fn small_library() -> Bench {
    let mut bench = Bench::new(WINDOW, true);
    for chapter in 1..=3 {
        bench.add(&format!("A/Ch {chapter}.cbz"), 3, (80, 200));
    }
    bench.add("Alone.cbz", 2, (80, 120));
    bench.send(Message::Refresh);
    bench.settle();
    bench
}

#[test]
fn the_keyboard_opens_a_book_reads_it_and_comes_back_to_the_shelves() {
    let mut bench = small_library();
    assert_eq!(bench.app.library().series.len(), 2);

    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    assert_eq!(bench.reading(), "Ch 1");

    bench.key(Named::Space);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    assert!(!bench.app.is_reading());

    let progress = bench.book("Ch 1.cbz").progress;
    assert!(progress.opened.is_some());
    assert!(progress.place.position != crate::reader::Position::default());
    let beside = bench.app.reader.as_ref().unwrap();
    assert_eq!(
        beside.book().title,
        "Ch 1",
        "the book stays beside the shelves"
    );
}

#[test]
fn a_strip_goes_on_into_the_next_chapter_and_marks_the_first_as_read() {
    let mut bench = small_library();
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    for _ in 0..12 {
        bench.key(Named::Space);
        bench.settle();
        if bench.reading() != "Ch 1" {
            break;
        }
    }
    assert_eq!(bench.reading(), "Ch 2");
    bench.key(Named::Escape);
    bench.settle();
    assert!(bench.book("Ch 1.cbz").progress.finished);
    assert!(!bench.book("Ch 2.cbz").progress.finished);
    let first = bench.app.library().reading()[0].title.clone();
    assert_eq!(first, "Ch 2");
}

#[test]
fn the_place_is_found_again_after_a_restart() {
    let mut bench = small_library();
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    bench.key(Named::Space);
    bench.settle();
    // Closed at once, without waiting for the save.
    let mut bench = bench.restart();
    bench.settle();
    let place = bench.book("Ch 1.cbz").progress.place;
    assert!(
        place.position.page > 0 || place.position.offset > 0.1,
        "{place:?}"
    );
    let beside = bench.app.reader.as_ref().unwrap();
    assert_eq!(beside.book().title, "Ch 1");
}

#[test]
fn a_book_read_page_by_page_offers_what_comes_after() {
    let mut bench = Bench::new(WINDOW, true);
    for tome in 1..=2 {
        bench.add(&format!("B/Tome {tome}.cbz"), 2, (300, 420));
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    // Two halves of one colour each go on from one page to the next.
    bench.type_text("l");
    for _ in 0..2 {
        bench.key(Named::ArrowRight);
    }
    bench.settle();
    assert_eq!(bench.app.reader.as_ref().unwrap().offered(), Some(true));
    assert_eq!(bench.reading(), "Tome 1");
    bench.key(Named::Enter);
    bench.settle();
    assert_eq!(bench.reading(), "Tome 2");
    assert!(bench.book("Tome 1.cbz").progress.finished);
}

#[test]
fn everything_before_a_book_is_marked_and_taken_back() {
    let mut bench = small_library();
    let last = bench.book("Ch 3.cbz").id;
    bench.app.sheet = Some(Sheet::new(last));
    bench.send(Message::Sheet(SheetAction::AllBefore));
    bench.settle();
    assert!(bench.book("Ch 1.cbz").progress.finished);
    assert!(bench.book("Ch 2.cbz").progress.finished);
    assert!(!bench.book("Ch 3.cbz").progress.finished);
    assert!(bench.app.notice.as_ref().unwrap().can_undo);

    bench.press(Key::Character("z".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    assert!(!bench.book("Ch 1.cbz").progress.finished);
}

#[test]
fn typing_on_the_shelves_finds_a_book_and_enter_opens_it() {
    let mut bench = small_library();
    bench.type_text("a 2");
    assert_eq!(bench.app.shelves.query(), Some("a 2"));
    let focus = bench.app.shelves.focus().unwrap().book;
    assert_eq!(focus, bench.book("Ch 2.cbz").id);

    bench.send(Message::Search("nothing like this".into()));
    bench.send(Message::OpenFocused);
    assert!(bench.app.reader.is_none(), "nothing was found to open");

    bench.send(Message::Search("a 2".into()));
    bench.key(Named::Enter);
    bench.settle();
    assert_eq!(bench.reading(), "Ch 2");
}

#[test]
fn a_bookmark_keeps_its_note_and_its_place() {
    let mut bench = small_library();
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    bench.key(Named::Space);
    bench.settle();
    bench.press(Key::Character("d".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    bench.send(Message::Reading(reading::Message::Typed(
        "the bridge".into(),
    )));
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();

    let id = bench.book("Ch 1.cbz").id;
    bench.app.sheet = Some(Sheet::new(id));
    bench.app.send(Command::ListBookmarks(id));
    bench.settle();
    let bookmarks = &bench.app.sheet.as_ref().unwrap().bookmarks;
    assert_eq!(bookmarks.len(), 1);
    assert_eq!(bookmarks[0].note, "the bridge");
    assert!(bookmarks[0].place.position.offset > 0.0);
}

#[test]
fn the_correction_of_the_mode_is_kept_for_the_series() {
    let mut bench = small_library();
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    let mode = |bench: &Bench| bench.app.library().series[0].choice.mode;
    assert_eq!(mode(&bench), Some(crate::reader::Mode::Strip), "guessed");
    bench.type_text("l");
    bench.settle();
    assert_eq!(mode(&bench), Some(crate::reader::Mode::Page));
}

#[test]
fn control_and_the_wheel_change_the_width_of_the_strip() {
    let mut bench = small_library();
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    let wheel = |y| {
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y },
        })
    };
    let hold = Event::Keyboard(keyboard::Event::ModifiersChanged(
        keyboard::Modifiers::COMMAND,
    ));
    bench.point(Point::new(500.0, 300.0), [hold, wheel(1.0)]);
    bench.settle();
    let zoom = bench.app.library().series[0].choice.strip_zoom;
    assert!((zoom.unwrap() - 1.05).abs() < 0.001, "{zoom:?}");

    let before = bench.app.reader.as_ref().unwrap().book().progress.place;
    bench.point(Point::new(500.0, 300.0), [wheel(-1.0)]);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    assert_ne!(bench.book("Ch 1.cbz").progress.place, before);
}

#[test]
fn a_damaged_book_says_why_and_closes() {
    let mut bench = Bench::new(WINDOW, true);
    fs::write(bench.books().join("bad.cbz"), "not an archive").unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    assert!(bench.book("bad.cbz").problem.is_some());
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    let _ = bench.ui();
    bench.key(Named::Escape);
    bench.settle();
    assert!(!bench.app.is_reading());
}

#[test]
fn a_file_from_outside_opens_without_joining_the_shelves() {
    let mut bench = Bench::new(WINDOW, true);
    let path = bench.folder.path().join("elsewhere.cbz");
    Cbz::new()
        .file("1.png", page(80, 120, ImageFormat::Png))
        .save(&path);
    bench.send(Message::FilePicked(Some(path)));
    bench.settle();
    assert_eq!(bench.reading(), "elsewhere");
    assert!(bench.app.library().is_empty());
}

#[test]
fn the_pointer_opens_the_book_beside_and_the_sheet_of_another() {
    let mut bench = small_library();
    bench.key(Named::ArrowRight);
    bench.key(Named::Enter);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    assert!(!bench.app.is_reading());
    bench.click(Point::new(1_000.0, 200.0));
    bench.settle();
    assert_eq!(bench.reading(), "Ch 1");
}

#[test]
fn a_folder_inside_another_is_not_added_twice() {
    let mut bench = Bench::new(WINDOW, false);
    let books = bench.books();
    bench.send(Message::FolderPicked(Some(books.join("inside"))));
    bench.send(Message::FolderPicked(Some(books.clone())));
    assert_eq!(bench.app.prefs.folders, std::slice::from_ref(&books));
    bench.send(Message::FolderPicked(Some(books.join("again"))));
    assert_eq!(bench.app.prefs.folders, std::slice::from_ref(&books));
    bench.send(Message::RemoveFolder(books));
    assert!(bench.app.prefs.folders.is_empty());
}

#[test]
fn the_same_message_opens_and_closes_preferences() {
    let mut bench = Bench::new(WINDOW, false);
    bench.send(Message::TogglePreferences);
    assert!(bench.app.preferences_open);
    bench.send(Message::Category(2));
    bench.send(Message::ToggleSection("vision"));
    bench.send(Message::TogglePreferences);
    assert!(!bench.app.preferences_open);
    bench.send(Message::TogglePreferences);
    assert_eq!(bench.app.category, 0, "the page reopens on General");
    assert!(
        bench.app.expanded.is_empty(),
        "its sections reopen collapsed"
    );
    bench.key(Named::Escape);
    assert!(!bench.app.preferences_open);
}

#[test]
fn a_preference_change_is_saved_at_once() {
    let mut bench = Bench::new(WINDOW, false);
    let path = bench.folder.path().join("preferences").join("p.json");
    bench.app.prefs_path = Some(path.clone());
    bench.send(Message::Preference(Change::FontSize(
        colony_ui::FontSize::Large,
    )));
    assert_eq!(bench.app.notice, None);
    bench.send(Message::Preference(Change::Theme {
        family: "gruvbox",
        variant: "dark",
    }));
    assert!(bench.app.notice.is_some(), "a theme change is said");
    let saved = preferences::load(&path).unwrap();
    assert_eq!(saved, bench.app.prefs);
    assert_eq!(saved.standard.font_size, colony_ui::FontSize::Large);
}

/// Nothing is drawn outside, nothing panics: from a tiny window to a huge one,
/// with the largest text.
#[test]
fn every_size_of_window_can_be_drawn() {
    let mut bench = small_library();
    let theme = bench.app.theme();
    for size in [
        (200.0, 200.0),
        (420.0, 900.0),
        (1_160.0, 560.0),
        (3_840.0, 2_160.0),
    ] {
        for text in [colony_ui::TextSize::Small, colony_ui::TextSize::XLarge] {
            bench.send(Message::Preference(Change::TextSize(text)));
            bench.resize(size.into());
            bench.settle();
            let mut ui = bench.ui();
            assert!(ui.snapshot(&theme).is_ok());
        }
    }
}
