//! Novels, from the shelves to the last line, with real files.

use super::*;
use crate::archive::BookError;
use crate::epub::tests::Epub;
use crate::i18n::t_with;
use crate::reader::Position;
use crate::reading::NovelChange;
use crate::shelves::Shelf;
use iced::keyboard::Modifiers;

/// Paragraphs that are all different, enough for some screens.
fn body(chapter: usize) -> String {
    let paragraphs = (0..30).map(|number| {
        format!(
            "<p>Paragraphe {number} du chapitre {chapter}. La pluie tombait sur les toits, et \
             personne ne disait rien depuis une heure ou deux.</p>"
        )
    });
    format!(
        "<h2>Partie {chapter}</h2>{}",
        paragraphs.collect::<String>()
    )
}

fn novel(title: &str) -> Epub {
    (1..=3).fold(Epub::new(title), |book, chapter| {
        book.chapter(&format!("Partie {chapter}"), &body(chapter))
    })
}

impl Bench {
    fn add_novel(&self, name: &str, book: Epub) {
        let path = self.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        book.zip().save(&path);
    }

    pub(super) fn act(&mut self, action: Action) {
        self.send(Message::Reading(reading::Message::Do(action)));
        self.settle();
    }

    /// The button of what was just said over the page.
    fn act_on_the_word(&mut self) {
        let action = self.app.reader.as_ref().unwrap().offered_action();
        self.act(action.expect("a button"));
    }

    pub(super) fn strike(&mut self, letter: &str, modifiers: Modifiers) {
        self.press(Key::Character(letter.into()), modifiers);
        self.settle();
    }

    pub(super) fn type_in_panel(&mut self, words: &str) {
        self.send(Message::Reading(reading::Message::Typed(words.into())));
        self.settle();
    }

    pub(super) fn close_the_book(&mut self) {
        for _ in 0..4 {
            if self.app.is_reading() {
                self.key(Named::Escape);
                self.settle();
            }
        }
        assert!(!self.app.is_reading());
    }

    fn marks(&mut self, name: &str) -> Vec<Bookmark> {
        self.app.sheet = Some(Sheet::new(self.book(name).id));
        self.app.send(Command::ListBookmarks(self.book(name).id));
        self.settle();
        self.app.sheet.take().unwrap().bookmarks
    }
}

/// The words at the top of the window.
fn words(bench: &Bench) -> String {
    bench.app.reader.as_ref().unwrap().words_here()
}

fn with_a_novel() -> Bench {
    let mut bench = Bench::new(WINDOW, true);
    bench.add_novel("Le Retour.epub", novel("Le Retour"));
    bench.send(Message::Refresh);
    bench.settle();
    bench
}

#[test]
fn a_novel_is_read_from_its_first_line_to_its_last_one() {
    let mut bench = with_a_novel();
    let book = bench.book("Le Retour.epub");
    assert!(book.is_novel && book.letters.unwrap() > 9_000);
    assert_eq!((book.author.as_deref(), book.pages), (Some("Ada"), Some(3)));

    bench.open_first();
    assert_eq!(bench.position(), Position::default());
    let mut places = vec![bench.position()];
    for _ in 0..200 {
        bench.key(Named::Space);
        bench.settle_for(2);
        // The last step is on the offer of what comes next: nothing here.
        if !bench.app.is_reading() {
            break;
        }
        let place = bench.position();
        let last = *places.last().unwrap();
        assert!((place.page, place.offset) >= (last.page, last.offset));
        places.push(place);
    }
    assert_eq!(places.last().unwrap().page, 2);
    assert!(places.len() > 9, "{places:?}");
    assert!(!bench.app.is_reading());
    bench.settle();
    let progress = bench.book("Le Retour.epub").progress;
    assert!(progress.finished && progress.share >= 1.0);
}

#[test]
fn shift_and_space_go_back_by_the_same_screens() {
    let mut bench = with_a_novel();
    bench.open_first();
    let mut places = vec![bench.position()];
    for _ in 0..3 {
        bench.key(Named::Space);
        bench.settle();
        places.push(bench.position());
    }
    assert_eq!(places[3].page, 0);
    for place in places[..3].iter().rev() {
        bench.press(Key::Named(Named::Space), Modifiers::SHIFT);
        bench.settle();
        assert_eq!(bench.position(), *place);
    }
}

#[test]
fn a_jump_to_the_end_does_not_read_a_novel() {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.key(Named::End);
    bench.settle();
    assert_eq!(bench.position().page, 2);
    bench.close_the_book();
    let progress = bench.book("Le Retour.epub").progress;
    assert!(!progress.finished && progress.is_under_way());

    // Going on from there does.
    bench.act_on("Le Retour.epub", SheetAction::Open);
    assert_eq!(bench.position(), Position::default(), "it was only a look");
    bench.key(Named::End);
    bench.settle();
    bench.key(Named::Space);
    bench.settle();
    bench.close_the_book();
    assert!(bench.book("Le Retour.epub").progress.finished);
}

/// The place of the reader is a letter, whatever the size of the window is.
#[test]
fn the_place_stays_after_other_sizes_and_a_restart() {
    let mut bench = with_a_novel();
    bench.open_first();
    for _ in 0..2 {
        bench.key(Named::Space);
        bench.settle();
    }
    let place = bench.position();
    for change in [
        NovelChange::Larger,
        NovelChange::Line,
        NovelChange::Column,
        NovelChange::Serif,
    ] {
        bench.act(Action::Novel(change));
        assert_eq!(bench.position(), place, "{change:?}");
    }
    for size in [(300.0, 260.0), (1_900.0, 1_000.0), (640.0, 480.0)] {
        bench.resize(size.into());
        bench.settle();
        assert_eq!(bench.position(), place, "{size:?}");
    }
    let choice = bench.app.reader.as_ref().unwrap().novel_choice();
    assert_eq!(bench.app.prefs.novels, choice, "for all the novels");

    let mut bench = bench.restart();
    bench.settle();
    bench.act_on("Le Retour.epub", SheetAction::Open);
    assert_eq!(bench.position(), place);
}

/// The author published a corrected edition, with a chapter more at the start.
#[test]
fn the_place_is_found_in_a_corrected_edition() {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.act(Action::Chapter(true));
    for _ in 0..2 {
        bench.key(Named::Space);
        bench.settle();
    }
    let before = words(&bench);
    bench.strike("d", Modifiers::COMMAND);
    bench.type_in_panel("ici");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.close_the_book();

    let foreword = "<p>Une préface de l’auteur, qui n’était pas là avant.</p>".repeat(20);
    let book = Epub::new("Le Retour").chapter("Préface", &foreword);
    let book = (1..=3).fold(book, |book, chapter| {
        book.chapter("", &format!("<p>Ajout.</p>{}", body(chapter)))
    });
    bench.add_novel("Le Retour.epub", book);
    bench.send(Message::Refresh);
    bench.settle();
    bench.act_on("Le Retour.epub", SheetAction::Open);
    assert_eq!(words(&bench), before);
    assert_eq!(bench.position().page, 2);

    // And the bookmark goes there too.
    bench.key(Named::Home);
    bench.close_the_book();
    let marks = bench.marks("Le Retour.epub");
    assert_eq!((marks.len(), marks[0].note.as_str()), (1, "ici"));
    assert!(
        marks[0].sentence.starts_with("Paragraphe"),
        "{}",
        marks[0].sentence
    );
    let around = marks[0].place.around.clone().unwrap();
    assert!(before.starts_with(&around) || around.starts_with(&before));
    let mut sheet = Sheet::new(bench.book("Le Retour.epub").id);
    let place = marks[0].place.clone();
    sheet.bookmarks = marks;
    bench.app.sheet = Some(sheet);
    bench.send(Message::Sheet(SheetAction::At(place)));
    bench.settle();
    assert_eq!(words(&bench), before);
}

/// Read to the last part, a few screens in.
fn far_in_a_novel() -> Bench {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.act(Action::Chapter(true));
    bench.act(Action::Chapter(true));
    for _ in 0..2 {
        bench.key(Named::Space);
        bench.settle();
    }
    assert_eq!(bench.position().page, 2);
    bench
}

/// A name that is looked up, a chapter chosen for a look: the place of the reading
/// is still there the next day.
#[test]
fn a_look_elsewhere_does_not_lose_the_place() {
    let looks: [fn(&mut Bench); 5] = [
        |bench| {
            bench.strike("f", Modifiers::COMMAND);
            bench.type_in_panel("Partie 1");
        },
        |bench| bench.key(Named::Home),
        |bench| {
            bench.act(Action::Show(crate::reading::Panel::GoTo(String::new())));
            bench.type_in_panel("4");
            bench.send(Message::Reading(reading::Message::Submit));
        },
        |bench| bench.act(Action::Chapter(false)),
        // From one place to the other, then a screen of the last one.
        |bench| {
            bench.key(Named::Home);
            bench.act(Action::Chapter(true));
            bench.key(Named::Space);
        },
    ];
    let mut bench = far_in_a_novel();
    let before = (bench.position(), words(&bench));
    for (rank, look) in looks.into_iter().enumerate() {
        look(&mut bench);
        bench.settle();
        assert_ne!(bench.position(), before.0, "look {rank}");
        bench.close_the_book();
        assert_eq!(bench.position(), before.0, "beside the shelves");
        let kept = bench.app.notice.as_ref().unwrap().undo;
        assert_eq!(kept, Some("place_keep_other"));
        let progress = bench.book("Le Retour.epub").progress;
        assert!(progress.share > 0.7 && !progress.finished, "{progress:?}");
        bench = bench.restart();
        bench.settle();
        bench.act_on("Le Retour.epub", SheetAction::Open);
        assert_eq!((bench.position(), words(&bench)), before, "look {rank}");
    }
}

/// The card of a book on the shelves opens it at a bookmark, which can be for a
/// look too.
#[test]
fn a_bookmark_opened_from_the_shelves_keeps_the_place() {
    let mut bench = far_in_a_novel();
    let before = (bench.position(), words(&bench));
    bench.key(Named::Home);
    bench.settle();
    bench.strike("d", Modifiers::COMMAND);
    bench.close_the_book();
    let mark = bench.marks("Le Retour.epub").remove(0);
    let open = SheetAction::At(mark.place.clone());
    bench.act_on("Le Retour.epub", open.clone());
    assert_eq!(bench.position(), mark.place.position);
    let mut bench = bench.restart();
    bench.settle();
    bench.act_on("Le Retour.epub", SheetAction::Open);
    assert_eq!((bench.position(), words(&bench)), before);

    bench.act_on("Le Retour.epub", open);
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!(bench.position(), before.0, "one step back");
}

#[test]
fn the_place_goes_where_the_reader_goes_on() {
    let mut bench = far_in_a_novel();
    bench.key(Named::Home);
    for _ in 0..3 {
        bench.key(Named::Space);
        bench.settle();
    }
    let place = bench.position();
    bench.close_the_book();
    assert_eq!(bench.position(), place);
    assert!(bench.app.notice.is_none());

    // One step back is where the reading was before: it goes on there at once.
    bench.act_on("Le Retour.epub", SheetAction::Open);
    bench.act(Action::Chapter(true));
    let there = bench.position();
    bench.close_the_book();
    bench.send(Message::Undo);
    bench.settle();
    assert_eq!(bench.position(), there, "the reader wants the other place");
    // The end of the book too: it is a place, and the book is not read.
    bench.act_on("Le Retour.epub", SheetAction::Open);
    bench.key(Named::End);
    bench.settle();
    let end = bench.position();
    bench.close_the_book();
    bench.send(Message::Undo);
    bench.settle();
    bench.act_on("Le Retour.epub", SheetAction::Open);
    assert_eq!(bench.position(), end);
    assert!(!bench.book("Le Retour.epub").progress.finished);
    bench.act(Action::Chapter(false));
    bench.close_the_book();
    bench.send(Message::Undo);
    bench.settle();
    let there = bench.position();
    bench.act_on("Le Retour.epub", SheetAction::Open);
    bench.key(Named::Home);
    bench.settle();
    bench.key(Named::Backspace);
    bench.settle();
    bench.close_the_book();
    assert_eq!(bench.position(), there);
    assert!(bench.app.notice.is_none());
}

/// The letters after the place go back with it.
#[test]
fn starting_over_by_mistake_is_taken_back() {
    for is_restarted in [false, true] {
        let mut bench = far_in_a_novel();
        let before = (bench.position(), words(&bench));
        bench.close_the_book();
        bench.act_on("Le Retour.epub", SheetAction::FromStart);
        assert_eq!(bench.position(), Position::default());
        bench.close_the_book();
        bench.send(Message::Undo);
        bench.settle();
        assert_eq!(
            (bench.position(), words(&bench)),
            before,
            "beside the shelves"
        );
        if is_restarted {
            bench = bench.restart();
            bench.settle();
        }
        bench.act_on("Le Retour.epub", SheetAction::Open);
        assert_eq!((bench.position(), words(&bench)), before);
    }
}

/// In the open book, a bookmark is where its sentence is now, in the list as on
/// the line and in the notes that are copied.
#[test]
fn bookmarks_follow_a_corrected_edition_in_the_open_book() {
    let mut bench = far_in_a_novel();
    let before = words(&bench);
    bench.strike("d", Modifiers::COMMAND);
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    bench.close_the_book();

    let foreword = "<p>Une préface de l’auteur, qui n’était pas là avant.</p>".repeat(40);
    let book = Epub::new("Le Retour").chapter("Préface", &foreword);
    let book = (1..=3).fold(book, |book, chapter| {
        book.chapter(&format!("Partie {chapter}"), &body(chapter))
    });
    bench.add_novel("Le Retour.epub", book);
    bench.send(Message::Refresh);
    bench.settle();
    bench.act_on("Le Retour.epub", SheetAction::Open);
    assert_eq!(words(&bench), before);
    let notes = bench.app.reader.as_ref().unwrap().notes_as_markdown();
    assert!(notes.contains("\n## Partie 3, "), "{notes}");
    let place = bench.position();
    bench.key(Named::Home);
    bench.settle();
    bench.strike("b", Modifiers::empty());
    let told = bench
        .app
        .reader
        .as_ref()
        .unwrap()
        .told_place(place)
        .unwrap();
    assert!(bench.ui().find(told.as_str()).is_ok(), "{told}");
    bench.act(Action::GoTo(place));
    assert_eq!(words(&bench), before);

    // The one on this line is found, and not a second one added.
    bench.strike("d", Modifiers::COMMAND);
    assert!(bench.marks("Le Retour.epub").is_empty());
    // It comes back with its words.
    bench.act_on_the_word();
    let mark = bench.marks("Le Retour.epub").remove(0);
    let there = mark.place.position;
    assert!(there.page == place.page && (there.offset - place.offset).abs() < 1e-9);
    assert!(before.starts_with(&mark.place.around.unwrap()));
}

#[test]
fn a_search_goes_from_one_place_to_the_next_and_back_to_the_start() {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.key(Named::Space);
    bench.settle();
    let start = bench.position();
    bench.strike("f", Modifiers::COMMAND);
    bench.type_in_panel("PARAGRAPHE 7 ");
    // The one of the first chapter is before the place where the reader is, or
    // on the screen.
    let first = bench.position();
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    let second = bench.position();
    bench.key(Named::F3);
    bench.settle();
    let third = bench.position();
    let pages = [first.page, second.page, third.page];
    assert!(pages == [0, 1, 2] || pages == [1, 2, 0], "{pages:?}");
    assert!(bench.ui().find("3 / 3").is_ok() || bench.ui().find("1 / 3").is_ok());

    bench.type_in_panel("nulle part");
    assert!(bench.ui().find(t("novel_not_found")).is_ok());
    bench.key(Named::Escape);
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!(
        bench.position(),
        start,
        "one step back, to before the search"
    );
}

#[test]
fn a_note_opens_over_the_page_and_a_link_can_be_left() {
    let mut bench = Bench::new(WINDOW, true);
    let first = "<p>Avant.</p><p>Le mot<a href='notes.xhtml#n1'>1</a> et \
                 <a href='notes.xhtml#z'>la fin</a>, <a href='https://example.org/'>ailleurs</a>.</p>";
    let notes = "<p>Notes</p><p id='n1'>Une note. <a href='c0.xhtml'>↩</a></p><p id='n2'>Une autre.</p>\
                 <p id='z'>La fin.</p>";
    let book = Epub::new("Notes")
        .chapter("", first)
        .document("notes.xhtml", "", notes);
    bench.add_novel("Notes.epub", book);
    bench.send(Message::Refresh);
    bench.settle();
    bench.open_first();
    let n = |bench: &mut Bench| bench.strike("n", Modifiers::empty());

    n(&mut bench);
    bench.key(Named::Enter);
    bench.settle();
    assert!(
        bench.ui().find("Une note.").is_ok(),
        "without the arrow, nor the next one"
    );
    assert_eq!(bench.position(), Position::default());
    bench.key(Named::Escape);

    n(&mut bench);
    bench.key(Named::Enter);
    bench.settle();
    assert_eq!(bench.position().page, 1);
    bench.key(Named::Backspace);
    bench.settle();
    assert_eq!(bench.position().page, 0);

    // The address is shown, and nothing else happens.
    bench.strike("n", Modifiers::SHIFT);
    bench.key(Named::Enter);
    bench.settle();
    let words = t_with("novel_address", &[("address", "https://example.org/")]);
    assert!(bench.ui().find(words.as_str()).is_ok());
}

#[test]
fn the_contents_are_chosen_with_the_arrows() {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.strike("c", Modifiers::empty());
    bench.key(Named::ArrowDown);
    bench.key(Named::ArrowDown);
    bench.key(Named::ArrowDown);
    assert_eq!(bench.position().page, 0, "the page waits");
    bench.key(Named::Enter);
    bench.settle();
    let last = Position {
        page: 2,
        offset: 0.0,
    };
    assert_eq!(bench.position(), last);
    bench.strike("c", Modifiers::empty());
    bench.key(Named::Escape);
    bench.key(Named::ArrowDown);
    bench.settle();
    assert!(bench.app.is_reading() && bench.position() != last);
}

/// The wheel reaches the end of a chapter, and the next turn opens the other one.
#[test]
fn the_wheel_goes_into_the_next_chapter_and_back() {
    let mut bench = with_a_novel();
    bench.open_first();
    let wheel = |bench: &mut Bench, y| {
        let turned = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y },
        });
        std::thread::sleep(Duration::from_millis(230));
        bench.point(Point::new(500.0, 200.0), [turned]);
        bench.settle();
    };
    wheel(&mut bench, -90.0);
    assert_eq!(bench.position().page, 0);
    let end = bench.position().offset;
    assert!(end > 0.5);
    wheel(&mut bench, -1.0);
    assert_eq!(
        bench.position(),
        Position {
            page: 1,
            offset: 0.0
        }
    );
    wheel(&mut bench, 1.0);
    assert_eq!(bench.position().page, 0);
    assert!(bench.position().offset > 0.5, "by its end");
}

#[test]
fn a_right_click_marks_the_sentence_under_the_pointer() {
    let mut bench = Bench::new(WINDOW, true);
    let book = Epub::new("Un").chapter("", "<p>Une première phrase. Une seconde, plus longue.</p>");
    bench.add_novel("Un.epub", book);
    bench.send(Message::Refresh);
    bench.settle();
    bench.open_first();
    let right = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
    // Across the first line, until the second sentence. Each has one bookmark,
    // whatever the number of clicks.
    for x in (0..20).map(|step| 250.0 + step as f32 * 30.0) {
        bench.point(Point::new(x, 62.0), [right.clone()]);
        bench.settle_for(2);
    }
    bench.close_the_book();
    let marks = bench.marks("Un.epub").into_iter();
    let sentences: Vec<String> = marks.map(|mark| mark.sentence).collect();
    let both = ["Une première phrase.", "Une seconde, plus longue."];
    assert_eq!(sentences, both);

    // On a sentence that has one, its note opens with the words that it is about.
    bench.act_on("Un.epub", SheetAction::Open);
    bench.point(Point::new(300.0, 62.0), [right.clone()]);
    bench.settle();
    assert!(
        bench
            .ui()
            .find("«\u{a0}Une première phrase.\u{a0}»")
            .is_ok()
    );
    bench.type_in_panel("à relire");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    bench.point(Point::new(300.0, 62.0), [right]);
    bench.type_in_panel("");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    let first = bench.app.reader.as_ref().unwrap().bookmarks()[0].clone();
    assert_eq!(first.note, "", "a note can be emptied");
    bench.act(Action::RemoveBookmark(first.id));
    bench.close_the_book();
    assert_eq!(bench.marks("Un.epub").len(), 1);
}

/// Some programs leave a file without anything at the end of a book.
#[test]
fn a_book_ends_with_its_last_words() {
    let mut bench = Bench::new(WINDOW, true);
    bench.add_novel("Fin.epub", novel("Fin").chapter("", " "));
    bench.send(Message::Refresh);
    bench.settle();
    bench.open_first();
    bench.key(Named::End);
    bench.settle();
    assert_eq!(bench.position().page, 2);
    assert!(words(&bench).starts_with("Paragraphe"), "{}", words(&bench));
    bench.key(Named::Space);
    bench.settle();
    bench.close_the_book();
    let progress = bench.book("Fin.epub").progress;
    assert!(progress.finished && progress.share >= 1.0, "{progress:?}");
}

/// 2 KB that would each take minutes, and the memory of the computer.
#[test]
fn books_made_to_break_the_library_do_not_hold_the_others() {
    let mut bench = Bench::new(WINDOW, true);
    let quotes = "<a \">\"".repeat(60_000) + "<a \"";
    for number in 0..6 {
        let body = format!("<p>{number}</p>{quotes}");
        bench.add_novel(
            &format!("A{number}.epub"),
            Epub::new("x").chapter("", &body),
        );
    }
    let blocks = "<p>a".repeat(1_000_000);
    bench.add_novel("B.epub", Epub::new("B").chapter("", &blocks));
    bench.add_novel("C.epub", novel("C"));
    bench.send(Message::Refresh);
    bench.settle();
    assert!(bench.book("C.epub").letters.is_some());
    assert!(bench.book("A5.epub").letters.is_some());
    assert_eq!(bench.book("B.epub").problem, Some(BookError::TooLarge));
}

/// The controls say where the reader is, and the letters for dyslexia have no
/// holes between the words.
#[test]
fn the_part_is_named_and_the_text_follows_the_preferences() {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.act(Action::Chapter(true));
    bench.key(Named::Tab);
    bench.settle();
    assert!(bench.ui().find("Partie 2").is_ok());
    let is_justified = |bench: &Bench| {
        let choice = bench.app.reader.as_ref().unwrap().novel_choice();
        choice.is_justified()
    };
    assert!(is_justified(&bench));
    bench.send(Message::Preference(Change::DyslexiaFont(true)));
    assert!(!is_justified(&bench));
    bench.act(Action::Novel(NovelChange::Justified));
    assert!(is_justified(&bench), "the reader wants it");
    bench.send(Message::Preference(Change::DyslexiaFont(false)));
}

#[test]
fn novels_of_a_folder_are_books_and_those_of_a_series_go_together() {
    let mut bench = Bench::new(WINDOW, true);
    for title in ["Cendres", "1984", "2001", "Le Pont"] {
        bench.add_novel(&format!("Romans/{title}.epub"), novel(title));
    }
    for number in 1..=3 {
        let series = format!(
            "<meta name='calibre:series' content='La Tour'/>\
             <meta name='calibre:series_index' content='{number}'/>"
        );
        let book = novel(&format!("T{number}")).metadata(&series);
        bench.add_novel(&format!("Auteur/T{number} ({number})/x.epub"), book);
        bench.add_novel(
            &format!("Cycle/Dune {number}.epub"),
            novel(&format!("D{number}")),
        );
    }
    bench.add_novel("Seul/seul.epub", novel("Seul"));
    bench.send(Message::Refresh);
    bench.settle();

    let library = bench.app.library();
    let told: Vec<(String, usize)> = library
        .series
        .iter()
        .map(|series| (series.name.clone(), series.books.len()))
        .collect();
    let expected = [
        ("1984", 1),
        ("2001", 1),
        ("Cendres", 1),
        ("Dune", 3),
        ("La Tour", 3),
        ("Le Pont", 1),
        ("seul", 1),
    ];
    assert_eq!(
        told,
        expected.map(|(name, count)| (name.to_string(), count))
    );
    let numbers: Vec<&str> = library.series[4]
        .books
        .iter()
        .map(|book| book.number.as_ref().unwrap().value.as_str())
        .collect();
    assert_eq!(numbers, ["1", "2", "3"]);

    // The four of the folder stand together under its name.
    let folder = bench.books().join("Romans");
    bench.send(Message::Shelves(shelves::Message::Press(Target::Name(
        Shelf::Novels(folder),
    ))));
    bench.settle();
    assert!(bench.app.shelves.opened().is_some());
    bench.key(Named::ArrowRight);
    bench.key(Named::End);
    let last = bench.app.shelves.focus().unwrap().book;
    assert_eq!(bench.app.library().find(last).unwrap().0.name, "Le Pont");
}

#[test]
fn a_comic_in_an_epub_opens_as_a_comic() {
    let mut bench = Bench::new(WINDOW, true);
    let mut book = Epub::new("Manga").right_to_left();
    for number in 0..4 {
        let name = format!("p{number}.png");
        book = book
            .file(&name, "", picture(80, 120 + number, ImageFormat::Png))
            .chapter("", &format!("<img src='{name}'/>"));
    }
    bench.add_novel("Manga.epub", book);
    bench.send(Message::Refresh);
    bench.settle();
    let book = bench.book("Manga.epub");
    assert!(!book.is_novel && book.pages == Some(4) && book.cover.is_some());
    bench.open_first();
    let reader = bench.app.reader.as_ref().unwrap();
    assert!(!reader.is_text() && !reader.is_strip());
    // The next page is on the left.
    bench.key(Named::ArrowLeft);
    bench.settle();
    assert_eq!(bench.position().page, 1);
}

#[test]
fn a_locked_or_broken_novel_says_so() {
    let mut bench = Bench::new(WINDOW, true);
    fs::write(bench.books().join("Cassé.epub"), "not a book").unwrap();
    bench.send(Message::Refresh);
    bench.settle();
    assert_eq!(bench.book("Cassé.epub").problem, Some(BookError::Damaged));
    bench.open_first();
    assert!(bench.ui().find(t("book_damaged")).is_ok());
}

#[test]
fn a_novel_read_without_a_trace_leaves_none() {
    let mut bench = with_a_novel();
    bench.act_on("Le Retour.epub", SheetAction::Secretly);
    bench.key(Named::Space);
    bench.settle();
    bench.strike("d", Modifiers::COMMAND);
    bench.close_the_book();
    assert_eq!(bench.book("Le Retour.epub").progress, Progress::default());
    assert!(bench.marks("Le Retour.epub").is_empty());
}

/// The whole novel is on one screen, and small windows have room for a line.
#[test]
fn windows_of_every_size_show_a_novel() {
    let mut bench = Bench::new(WINDOW, true);
    let book = Epub::new("Court").chapter("Un", "<h1>Un</h1><p>Une ligne.</p><img src='x.png'/>");
    bench.add_novel("Court.epub", book);
    bench.send(Message::Refresh);
    bench.settle();
    bench.open_first();
    for size in [
        (120.0, 90.0),
        (200.0, 400.0),
        (3_840.0, 2_160.0),
        (1_160.0, 560.0),
    ] {
        bench.resize(size.into());
        bench.settle();
        for _ in 0..3 {
            bench.act(Action::Novel(NovelChange::Larger));
        }
        let _ = bench.draw(1.0, Some(Point::new(size.0 / 2.0, 40.0)), &[]);
    }
    bench.close_the_book();
    assert!(
        bench.book("Court.epub").progress.finished,
        "all of it was read"
    );
}

/// The names beside the line are buttons, also where the line itself is far.
#[test]
fn a_click_on_the_name_of_a_chapter_opens_it() {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.strike("c", Modifiers::empty());
    // The third part starts after two thirds of the book.
    let third = Point::new(1_160.0 - 56.0 - 40.0, 560.0 * 2.0 / 3.0 + 10.0);
    assert!(
        bench.ui().find("Partie 3").is_err(),
        "drawn, and not a widget"
    );
    bench.click(third);
    bench.settle();
    assert_eq!(bench.position().page, 2);
    assert_eq!(bench.position().offset, 0.0);
    // Elsewhere, a click only closes them.
    bench.strike("c", Modifiers::empty());
    bench.click(Point::new(300.0, 300.0));
    bench.settle();
    assert!(!bench.app.reader.as_ref().unwrap().is_in_contents());
    assert_eq!(bench.position().page, 2);
}

#[test]
fn all_the_notes_are_copied_as_markdown() {
    let mut bench = with_a_novel();
    bench.open_first();
    bench.act(Action::Chapter(true));
    bench.strike("d", Modifiers::COMMAND);
    bench.type_in_panel("à relire");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    let notes = bench.app.reader.as_ref().unwrap().notes_as_markdown();
    let expected = "# Le Retour\n\nAda\n\n## Partie 2, 33\u{a0}%\n\n> Paragraphe 0 du chapitre 2.\n\nà relire\n";
    assert_eq!(notes, expected);
}
