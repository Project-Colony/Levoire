//! The whole window without a screen: real files in a temporary folder, the
//! real library, and the messages that iced would carry.

#[cfg(target_os = "linux")]
mod document;
mod memory;
mod novel;
mod redraw;
mod strip;

use super::*;
use crate::archive::tests::Cbz;
use crate::library::Bookmark;
use crate::picture::tests::page as picture;
use ::image::ImageFormat;
use ::image::RgbaImage;
use iced::advanced::image::Renderer as _;
use iced::advanced::renderer;
use iced::keyboard::Key;
use iced::keyboard::key::{Named, NativeCode, Physical};
use iced::{Pixels, Point, mouse};
use iced_test::Simulator;
use iced_test::core::renderer::Headless;
use iced_test::runtime::{Action as Runtime, UserInterface, image, task, user_interface};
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
        Self::start(alone, folder, size, chosen)
    }

    fn start(alone: MutexGuard<'static, ()>, folder: TempDir, size: Size, chosen: bool) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        // On a graphics card when the pictures ask for it: see `pictures.rs`.
        let backend = std::env::var("LEVOIRE_RENDERER");
        let renderer = runtime
            .block_on(iced::Renderer::new(
                colony_ui::ui_font(),
                Pixels(16.0),
                Some(backend.as_deref().unwrap_or("tiny-skia")),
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

    /// The program closed and started again over the same files. No other test has
    /// the window in between, or its time would count as that of the restart.
    pub fn restart(mut self) -> Self {
        let size = self.app.size;
        let _ = self.app.close();
        let Self { folder, _alone, .. } = self;
        Self::start(_alone, folder, size, true)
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
        self.send(Message::Window(window::Event::Resized(size)));
    }

    /// Lets everything that was started come to its end.
    pub fn settle(&mut self) {
        // Pictures also wait for the covers, which nothing announces.
        let is_drawing = std::env::var_os("LEVOIRE_PICTURES").is_some();
        // The library speaks four times a second at most.
        self.settle_for(if is_drawing { 9 } else { 6 });
    }

    /// The same with a shorter silence, when only pages are to come.
    pub fn settle_for(&mut self, silence: usize) {
        let mut quiet = 0;
        let start = Instant::now();
        self.wait_for_librarian();
        while quiet < silence {
            match self.actions.recv_timeout(Duration::from_millis(50)) {
                Ok(action) => {
                    if self.receive(action) {
                        quiet = 0;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    let library = self.app.library();
                    let reader = self.app.reader.as_ref();
                    let busy = !self.app.knows_library
                        || reader.is_some_and(|reader| reader.is_loading() || reader.is_opening())
                        || library.searching
                        || library.to_examine > 0
                        || self.app.is_moving();
                    assert!(
                        start.elapsed() < Duration::from_secs(120),
                        "it never ends: {:?}",
                        (
                            reader.map(|reader| (reader.is_loading(), reader.is_opening())),
                            (library.searching, library.to_examine),
                            self.app.is_moving()
                        )
                    );
                    if quiet == 0 {
                        self.wait_for_librarian();
                    }
                    quiet = if busy { 0 } else { quiet + 1 };
                    self.send(Message::Frame(Instant::now()));
                }
                Err(RecvTimeoutError::Disconnected) => unreachable!("the bench holds a sender"),
            }
        }
    }

    /// Until every command sent before is obeyed. The answers are on their way.
    fn wait_for_librarian(&self) {
        let (to, answer) = mpsc::channel();
        let book = BookId::for_tests(-1);
        self.app.send(Command::TellSizes { book, to });
        let _ = answer.recv_timeout(Duration::from_secs(20));
    }

    /// What iced would do. False for what changes nothing here, such as moving the
    /// focus.
    fn receive(&mut self, action: Runtime<Message>) -> bool {
        match action {
            Runtime::Output(message) => self.send(message),
            Runtime::Image(image::Action::Allocate(handle, answer)) => {
                let _ = answer.send(self.renderer.load_image(&handle));
            }
            _ => return false,
        }
        true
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

    /// The window as a screen of this scale shows it, with the pointer somewhere
    /// and after some keys.
    pub fn draw(&mut self, scale: f32, pointer: Option<Point>, keys: &[Named]) -> RgbaImage {
        let size = self.app.size;
        let pixels = |length: f32| (length * scale).round() as u32;
        let (width, height) = (pixels(size.width), pixels(size.height));
        let mut picture = Vec::new();
        // On a graphics card, some pictures are only there the second time.
        for _ in 0..2 {
            self.show(pointer, keys, |renderer, ground| {
                picture = renderer.screenshot(Size::new(width, height), scale, ground);
            });
        }
        RgbaImage::from_raw(width, height, picture).unwrap()
    }

    /// Gives the renderer the window as it is, then draws it. The texts go away
    /// with the window.
    fn show(
        &mut self,
        pointer: Option<Point>,
        keys: &[Named],
        draw: impl FnOnce(&mut iced::Renderer, iced::Color),
    ) {
        // It loads the fonts.
        drop(self.ui());
        let theme = self.app.theme();
        let style = renderer::Style {
            text_color: theme.palette().text,
        };
        let cursor = pointer.map_or(mouse::Cursor::Unavailable, mouse::Cursor::Available);
        let cache = user_interface::Cache::default();
        let view = self.app.view();
        let mut ui = UserInterface::build(view, self.app.size, cache, &mut self.renderer);
        let keys = keys.iter();
        let mut events: Vec<Event> = keys
            .flat_map(|key| iced_test::simulator::tap_key(*key, None))
            .collect();
        let redraw = window::Event::RedrawRequested(Instant::now());
        events.push(Event::Window(redraw));
        let mut clipboard = iced::advanced::clipboard::Null;
        let mut said = Vec::new();
        let _ = ui.update(
            &events,
            cursor,
            &mut self.renderer,
            &mut clipboard,
            &mut said,
        );
        ui.draw(&mut self.renderer, &theme, &style, cursor);
        draw(&mut self.renderer, theme.palette().background);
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

    /// A tap: the key goes down and up.
    pub fn press(&mut self, key: Key, modifiers: keyboard::Modifiers) {
        self.send_key(key.clone(), modifiers, false);
        self.let_go(key);
    }

    pub fn let_go(&mut self, key: Key) {
        self.send(Message::Key(keyboard::Event::KeyReleased {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
        }));
    }

    /// What a keyboard sends for a key held down, after its first press.
    fn hold(&mut self, named: Named, modifiers: keyboard::Modifiers) {
        for _ in 0..40 {
            self.send_key(Key::Named(named), modifiers, true);
        }
        self.settle();
    }

    fn send_key(&mut self, key: Key, modifiers: keyboard::Modifiers, repeat: bool) {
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
            repeat,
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
            let page = picture(size.0, size.1 + number, ImageFormat::Png);
            book = book.file(&format!("{number:03}.png"), page);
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
    assert!(bench.app.notice.as_ref().unwrap().undo.is_some());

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
    assert_eq!(mode(&bench), None, "a guess is not a choice");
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
    let hold = Event::Keyboard(keyboard::Event::ModifiersChanged(
        keyboard::Modifiers::COMMAND,
    ));
    bench.point(Point::new(500.0, 300.0), [hold, wheel(1.0)]);
    bench.settle();
    let zoom = bench.app.library().series[0].choice.strip_zoom;
    assert!((zoom.unwrap() - 1.05).abs() < 0.001, "{zoom:?}");

    let shown = bench.app.reader.as_ref().unwrap();
    let before = shown.book().progress.place.clone();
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
    assert!(bench.app.reader.is_none(), "nothing of it stays");

    // The last book read comes back beside the shelves.
    bench.add("good.cbz", 2, (80, 120));
    bench.send(Message::Refresh);
    bench.settle();
    for name in ["good.cbz", "bad.cbz"] {
        let book = bench.book(name);
        let task = bench.app.open(book, SeriesChoice::default(), None);
        bench.begin(task);
        bench.settle();
        bench.key(Named::Escape);
        bench.settle();
        assert_eq!(bench.app.reader.as_ref().unwrap().book().title, "good");
    }
}

/// A key held down, or a book left on the space bar.
#[test]
fn a_held_key_does_not_go_from_one_chapter_to_another() {
    let mut bench = volumes();
    let none = keyboard::Modifiers::empty();
    let offered = |bench: &Bench| bench.app.reader.as_ref().unwrap().offered();
    bench.open_first();
    for key in [Named::Space, Named::PageDown, Named::ArrowRight] {
        bench.hold(key, none);
        assert_eq!(offered(&bench), Some(true), "{key:?} goes to the end");
        assert_eq!(bench.reading(), "Tome 1");
        bench.key(Named::Home);
    }
    bench.hold(Named::Space, none);
    bench.hold(Named::Enter, none);
    bench.hold(Named::PageDown, keyboard::Modifiers::COMMAND);
    assert_eq!(bench.reading(), "Tome 1");

    bench.key(Named::Space);
    bench.settle();
    assert_eq!(bench.reading(), "Tome 2");
    bench.hold(Named::ArrowLeft, none);
    assert_eq!(offered(&bench), None);
    assert_eq!((bench.reading(), bench.page_shown()), ("Tome 2", 0));
    assert!(!bench.book("Tome 2.cbz").progress.finished);

    // Nor back to the shelves, nor from them into a book.
    bench.key(Named::Space);
    bench.hold(Named::Space, none);
    assert_eq!(offered(&bench), Some(true));
    bench.hold(Named::Escape, none);
    assert_eq!(bench.reading(), "Tome 2");
    bench.key(Named::Space);
    bench.settle();
    assert!(!bench.app.is_reading());
    bench.hold(Named::Space, none);
    bench.hold(Named::Enter, none);
    assert!(!bench.app.is_reading());
}

#[test]
fn a_window_at_rest_is_not_drawn_again() {
    let mut bench = small_library();
    bench.open_first();
    bench.point(Point::new(500.0, 300.0), []);
    assert!(
        bench.app.is_waiting(),
        "the pointer hides, the place is saved"
    );
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(12)));
    assert!(!bench.app.is_waiting());
    bench.settle();
    assert!(bench.book("Ch 1.cbz").progress.opened.is_some());

    bench.key(Named::Escape);
    bench.settle();
    assert!(bench.app.reader.is_some());
    assert!(!bench.app.is_waiting());

    // Without room beside the shelves, the book still has to go.
    bench.resize(Size::new(500.0, 500.0));
    assert!(bench.app.is_waiting());
}

#[test]
fn a_file_from_outside_opens_without_joining_the_shelves() {
    let mut bench = Bench::new(WINDOW, true);
    let path = bench.folder.path().join("elsewhere.cbz");
    Cbz::new()
        .file("1.png", picture(80, 120, ImageFormat::Png))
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

fn wheel(y: f32) -> Event {
    Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y },
    })
}

/// Two volumes of nine pages, read page by page.
fn volumes() -> Bench {
    let mut bench = Bench::new(WINDOW, true);
    for volume in 1..=2 {
        bench.add(&format!("B/Tome {volume}.cbz"), 9, (300, 420));
    }
    let folder = bench.books().join("B");
    let choice = SeriesChoice {
        mode: Some(crate::reader::Mode::Page),
        ..SeriesChoice::default()
    };
    bench.app.send(Command::SetChoice { folder, choice });
    bench.send(Message::Refresh);
    bench.settle();
    bench
}

fn page(number: usize) -> Place {
    Place {
        position: crate::reader::Position {
            page: number,
            offset: 0.0,
        },
        ..Place::default()
    }
}

impl Bench {
    fn open_first(&mut self) {
        self.key(Named::ArrowRight);
        self.key(Named::Enter);
        self.settle();
    }

    fn act_on(&mut self, name: &str, action: SheetAction) {
        self.app.sheet = Some(Sheet::new(self.book(name).id));
        self.send(Message::Sheet(action));
        self.settle();
    }

    fn page_shown(&self) -> usize {
        let reader = self.app.reader.as_ref().unwrap();
        reader.position().unwrap().page
    }

    fn place(&self, name: &str) -> usize {
        self.book(name).progress.place.position.page
    }

    fn bookmarks(&mut self, name: &str) -> Vec<Bookmark> {
        let id = self.book(name).id;
        self.app.sheet = Some(Sheet::new(id));
        self.app.send(Command::ListBookmarks(id));
        self.settle();
        self.app.sheet.take().unwrap().bookmarks
    }

    fn notes(&mut self, name: &str) -> Vec<String> {
        let marks = self.bookmarks(name).into_iter();
        marks.map(|mark| mark.note).collect()
    }
}

#[test]
fn the_wheel_over_the_book_beside_the_shelves_does_not_read_it() {
    let mut bench = small_library();
    bench.open_first();
    bench.key(Named::Escape);
    bench.settle();
    let before = bench.book("Ch 1.cbz").progress;
    for _ in 0..12 {
        bench.point(Point::new(1_000.0, 300.0), [wheel(-8.0)]);
        bench.settle();
    }
    bench.send(Message::Tick(Instant::now() + Duration::from_secs(9)));
    bench.settle();
    assert_eq!(bench.book("Ch 1.cbz").progress, before);
    assert_eq!(bench.app.reader.as_ref().unwrap().book().title, "Ch 1");
}

#[test]
fn the_end_of_the_last_chapter_is_read_and_leads_back_to_the_shelves() {
    let mut bench = small_library();
    let last = bench.book("Ch 3.cbz");
    let task = bench.app.open(last, SeriesChoice::default(), None);
    bench.begin(task);
    bench.settle();
    bench.key(Named::End);
    bench.settle();
    assert!(
        !bench.book("Ch 3.cbz").progress.finished,
        "a jump is not reading"
    );
    bench.key(Named::Space);
    bench.settle();
    assert!(bench.app.is_reading(), "it says so first");
    assert!(bench.book("Ch 3.cbz").progress.finished);
    bench.key(Named::Space);
    bench.settle();
    assert!(!bench.app.is_reading());
}

#[test]
fn a_note_goes_to_its_bookmark_even_from_the_next_chapter() {
    let mut bench = small_library();
    let next = bench.book("Ch 2.cbz").id;
    bench.app.send(Command::AddBookmark(
        next,
        crate::library::NewMark {
            place: Place::default(),
            note: "old note".into(),
            ..Default::default()
        },
    ));
    bench.open_first();
    bench.key(Named::End);
    bench.settle();
    bench.press(Key::Character("d".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    for _ in 0..20 {
        bench.point(Point::new(500.0, 200.0), [wheel(-2.0)]);
        bench.settle();
        if bench.reading() == "Ch 2" {
            break;
        }
    }
    assert_eq!(bench.reading(), "Ch 2");
    bench.send(Message::Reading(reading::Message::Typed("new note".into())));
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    assert_eq!(bench.notes("Ch 1.cbz"), ["new note"]);
    assert_eq!(bench.notes("Ch 2.cbz"), ["old note"]);
}

#[test]
fn a_bookmark_taken_away_can_come_back() {
    let mut bench = volumes();
    let id = bench.book("Tome 1.cbz").id;
    bench.app.send(Command::AddBookmark(
        id,
        crate::library::NewMark {
            place: page(0),
            note: "the bridge".into(),
            ..Default::default()
        },
    ));
    bench.open_first();
    bench.press(Key::Character("d".into()), keyboard::Modifiers::COMMAND);
    bench.settle();
    let button = bench.ui().find("Annuler").unwrap();
    bench.click(button.visible_bounds().unwrap().center());
    bench.settle();
    assert_eq!(bench.notes("Tome 1.cbz"), ["the bridge"]);
}

#[test]
fn a_late_undo_does_not_lose_what_was_read_since() {
    let mut bench = volumes();
    bench.act_on("Tome 1.cbz", SheetAction::Read(true));
    bench.open_first();
    for _ in 0..3 {
        bench.key(Named::ArrowRight);
    }
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 3);
    bench.send(Message::Undo);
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 3);
}

#[test]
fn starting_over_by_mistake_loses_no_place() {
    let mut bench = volumes();
    let book = bench.book("Tome 1.cbz").id;
    bench.app.send(Command::SavePlace {
        book,
        place: page(7),
        share: 0.8,
        is_read: false,
    });
    bench.settle();

    // Back from inside the book.
    bench.act_on("Tome 1.cbz", SheetAction::FromStart);
    assert_eq!(bench.page_shown(), 0);
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!(bench.page_shown(), 7);
    bench.key(Named::Escape);
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 7);

    // And from the shelves.
    bench.act_on("Tome 1.cbz", SheetAction::At(page(2)));
    bench.key(Named::Escape);
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 2);
    assert!(bench.app.notice.as_ref().unwrap().undo.is_some());
    bench.send(Message::Undo);
    bench.settle();
    assert_eq!(bench.place("Tome 1.cbz"), 7);
    assert_eq!(bench.page_shown(), 7, "the book beside the shelves follows");
}

/// The library speaks up at any time, with the place it has.
#[test]
fn a_book_opens_at_the_place_that_was_asked_for() {
    let mut bench = volumes();
    let id = bench.book("Tome 1.cbz").id;
    bench.app.sheet = Some(Sheet::new(id));
    bench.send(Message::Sheet(SheetAction::At(page(6))));
    let library = std::sync::Arc::new(bench.app.library().clone());
    bench.send(Message::Library(LibraryEvent::Library(library)));
    bench.settle();
    assert_eq!(bench.page_shown(), 6);
}

#[test]
fn a_book_is_shown_as_its_own_pages_suggest() {
    let mut bench = Bench::new(WINDOW, true);
    let folder = bench.folder.path().join("downloads");
    fs::create_dir(&folder).unwrap();
    let add = |name: &str, height: u32| {
        let mut book = Cbz::new();
        for number in 0..5 {
            // The pages of a comic do not go on from one to the next.
            let width = if height > 200 {
                80
            } else {
                80 + 6 * (number % 2)
            };
            let page = picture(width, height, ImageFormat::Png);
            book = book.file(&format!("{number}.png"), page);
        }
        book.save(&folder.join(name))
    };
    let mut mode = |path| {
        bench.send(Message::FilePicked(Some(path)));
        bench.settle();
        // A page takes the arrows across, a strip goes down.
        bench.key(Named::ArrowRight);
        bench.settle();
        let reader = bench.app.reader.as_ref().unwrap();
        reader.position().unwrap().offset == 0.0
    };
    assert!(!mode(add("manhwa.cbz", 700)));
    assert!(mode(add("comic.cbz", 118)), "read page by page");
}

#[test]
fn a_folder_taken_away_comes_back_with_undo() {
    let mut bench = small_library();
    let books = bench.books();
    bench.send(Message::RemoveFolder(books.clone()));
    bench.settle();
    assert!(bench.app.library().is_empty());
    assert!(bench.app.notice.as_ref().unwrap().undo.is_some());
    bench.send(Message::Undo);
    bench.settle();
    assert_eq!(bench.app.prefs.folders, [books]);
    assert_eq!(bench.app.library().series.len(), 2);
}

#[test]
fn a_search_of_the_folders_says_what_it_found() {
    let mut bench = small_library();
    let said = |bench: &Bench| bench.app.notice.as_ref().unwrap().words.clone();
    bench.send(Message::Refresh);
    bench.settle();
    assert_eq!(said(&bench), t("found_nothing"));
}

/// Letters typed faster than the shelves move.
#[test]
fn a_search_scrolls_to_what_it_found() {
    let mut bench = Bench::new(Size::new(420.0, 420.0), true);
    for series in 0..9 {
        for chapter in 1..=30 {
            bench.add(&format!("Solo {series}/Ch {chapter}.cbz"), 1, (20, 30));
        }
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.type_text("solo 4");
    bench.settle();
    assert!(bench.app.shelves.shows_focus());
    bench.type_text("zzz");
    bench.settle();
    assert!(
        bench.app.shelves.is_at_top(),
        "where it says that it found nothing"
    );
}

#[test]
fn a_book_gives_its_line_to_the_button_that_has_the_keyboard() {
    let mut bench = small_library();
    bench.key(Named::ArrowRight);
    let mut ui = bench.ui();
    ui.tap_key(Named::Tab);
    let messages: Vec<_> = ui.into_messages().collect();
    for message in messages {
        bench.send(message);
    }
    assert!(bench.app.is_on_button);
}

/// The search keeps its field and its cross in a small window, and what it did
/// not find is said on the shelves.
#[test]
fn a_search_fits_in_a_small_window() {
    let mut bench = small_library();
    bench.resize(Size::new(320.0, 500.0));
    bench.type_text("zzz");
    bench.settle();
    let theme = bench.app.theme();
    let mut ui = bench.ui();
    let field = ui
        .find(iced_test::selector::id(SEARCH))
        .unwrap()
        .visible_bounds()
        .unwrap();
    assert!(field.width > 150.0, "{field:?}");
    let cross = ui.find("\u{f00d}").unwrap().visible_bounds().unwrap();
    assert!(cross.x > field.x + field.width && cross.x + cross.width < 320.0);
    assert!(ui.snapshot(&theme).is_ok());
}

/// The words of a book that rises are drawn apart from those of its row.
#[test]
fn a_spine_keeps_its_words_after_the_pointer_has_left() {
    let mut bench = small_library();
    let (spine, away) = (Point::new(75.0, 200.0), Point::new(75.0, 540.0));
    bench.point(away, []);
    bench.settle();
    let before = bench.draw(1.0, None, &[]);
    bench.point(spine, []);
    bench.settle();
    assert!(bench.draw(1.0, None, &[]) != before, "the book rises");
    bench.point(away, []);
    // On its way down.
    bench.draw(1.0, None, &[]);
    bench.settle();
    assert!(bench.draw(1.0, None, &[]) == before);
}

/// iced puts such a line at the end of its room, and a spine has none.
#[test]
fn a_title_that_is_read_from_the_right_is_on_its_spine() {
    for title in ["سفر", "صور العائلة", "סרטים מהחופש", "Aa"] {
        let mut bench = Bench::new(Size::new(600.0, 500.0), true);
        bench.add(&format!("{title}.cbz"), 2, (80, 120));
        bench.send(Message::Refresh);
        bench.settle();
        // The words are white on the spine of a book that is read. Nothing else is.
        let id = bench.book(&format!("{title}.cbz")).id;
        bench.app.mark(&[id], Progress::marked_read, String::new());
        bench.settle();
        bench.send(Message::DismissNotice);
        let picture = bench.draw(2.0, None, &[]);
        let white = picture.pixels().filter(|pixel| pixel.0 == [255; 4]);
        assert!(white.count() > 10, "{title} is not written");
    }
}

#[test]
fn a_damaged_book_offers_a_way_out() {
    let mut bench = Bench::new(WINDOW, true);
    let path = bench.books().join("bad.cbz");
    fs::write(&path, "not an archive").unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    bench.open_first();
    assert!(bench.app.reader.as_ref().unwrap().has_failed());
    fs::remove_file(&path).unwrap();
    bench.add("bad.cbz", 2, (80, 120));
    bench.key(Named::Enter);
    bench.settle();
    assert!(!bench.app.reader.as_ref().unwrap().has_failed());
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
