use super::super::scan::Update;
use super::codes::path_bytes;
use super::copies::{DAILY, daily, folder as copies_folder};
use super::schema::MIGRATIONS;
use super::*;
use crate::archive::PageKey;
use crate::library::examine::Examined;
use crate::picture::PageSize;
use crate::reader::{Direction, Fit, Mode};
use std::fs;

fn found(path: &str, contents: u32) -> Found {
    Found {
        path: path.into(),
        size: 5_000_000_000,
        modified: 1,
        fingerprint: contents,
        pages_key: Some(u64::from(contents) | 5 << 32),
    }
}

fn with_books(paths: &[&str]) -> (Store, Vec<BookId>) {
    let mut store = Store::in_memory();
    let new = paths
        .iter()
        .enumerate()
        .map(|(index, path)| found(path, index as u32))
        .collect();
    store
        .apply(&Changes {
            new,
            ..Changes::default()
        })
        .unwrap();
    let ids = store.known().unwrap().iter().map(|book| book.id).collect();
    (store, ids)
}

fn moved(id: BookId, from: &str, to: &str, contents: u32) -> Update {
    Update {
        id,
        from: Some(from.into()),
        found: found(to, contents),
        other_contents: false,
    }
}

fn at(page: usize, offset: f64) -> Place {
    Place {
        position: Position { page, offset },
        checksum: Some(u32::MAX - page as u32),
        size: Some(1_000 + page as u64),
        around: None,
    }
}

fn book(store: &Store, id: BookId) -> StoredBook {
    let books = store.books().unwrap();
    books.into_iter().find(|book| book.id == id).unwrap()
}

/// A file with these pages, by their checksums.
fn examined(pages: &[u32]) -> Examined {
    let page = |(number, checksum): (usize, &u32)| PageKey {
        name: format!("{number}.png"),
        checksum: Some(*checksum),
        size: 100 + u64::from(*checksum),
    };
    Examined {
        facts: facts(),
        pages_key: crate::archive::pages_key(
            &pages.iter().enumerate().map(page).collect::<Vec<_>>(),
        ),
        pages: pages.iter().enumerate().map(page).collect(),
    }
}

fn mark(place: Place, note: &str) -> NewMark {
    NewMark {
        place,
        note: note.into(),
        ..NewMark::default()
    }
}

fn facts() -> Facts {
    Facts {
        pages: 20,
        title: Some("Le départ".into()),
        number: Some("4.5".into()),
        volume: None,
        is_partial: false,
        cover: true,
        colour: Some([200, 0, 7]),
        letters: None,
        author: None,
        series: None,
    }
}

#[test]
fn chapters_renamed_in_a_row_keep_their_own_place() {
    let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz", "/l/3.cbz"]);
    for (page, id) in ids.iter().enumerate() {
        store
            .save_place(*id, &at(page + 1, 0.5), 0.5, false)
            .unwrap();
    }

    store
        .apply(&Changes {
            updated: vec![
                moved(ids[1], "/l/2.cbz", "/l/1.cbz", 1),
                moved(ids[2], "/l/3.cbz", "/l/2.cbz", 2),
            ],
            missing: vec![ids[0]],
            new: vec![found("/l/3.cbz", 9)],
        })
        .unwrap();

    let mut places: Vec<_> = store
        .books()
        .unwrap()
        .into_iter()
        .map(|book| (book.path, book.progress.place.position.page))
        .collect();
    places.sort();
    assert_eq!(
        places,
        [
            (PathBuf::from("/l/1.cbz"), 2),
            (PathBuf::from("/l/2.cbz"), 3),
            (PathBuf::from("/l/3.cbz"), 0),
        ]
    );
    let lost = &store.known().unwrap()[0];
    assert!(lost.missing && lost.path.is_none());
}

#[test]
fn a_choice_for_one_book_does_not_spread_when_its_file_is_written_again() {
    let (mut store, ids) = with_books(&["/l/a.pdf"]);
    let strip = SeriesChoice {
        mode: Some(Mode::Strip),
        ..SeriesChoice::default()
    };
    store.set_choice(Path::new("/l/a.pdf"), strip).unwrap();
    for (from, to) in [("/l/a.pdf", "/l/a.pdf"), ("/l/a.pdf", "/l/b.pdf")] {
        let updated = vec![moved(ids[0], from, to, 0)];
        let changes = Changes {
            updated,
            ..Changes::default()
        };
        store.apply(&changes).unwrap();
    }
    let choices = store.choices().unwrap();
    assert_eq!(choices.get(Path::new("/l/b.pdf")), Some(&strip));
    assert_eq!(choices.get(Path::new("/l")), None);
}

#[test]
fn a_choice_follows_a_renamed_series_but_not_over_another_one() {
    let (mut store, ids) = with_books(&["/l/old/1.cbz"]);
    let strip = SeriesChoice {
        mode: Some(Mode::Strip),
        fit: Some(Fit::Width),
        strip_zoom: Some(1.1),
        pairs: true,
        margins: true,
        direction: None,
    };
    let manga = SeriesChoice {
        mode: Some(Mode::Page),
        direction: Some(Direction::RightToLeft),
        ..SeriesChoice::default()
    };
    store.set_choice(Path::new("/l/old"), manga).unwrap();
    store.set_choice(Path::new("/l/old"), strip).unwrap();
    store.set_choice(Path::new("/l/other"), manga).unwrap();

    for (from, to) in [("old", "new"), ("new", "other")] {
        let (from, to) = (format!("/l/{from}/1.cbz"), format!("/l/{to}/1.cbz"));
        store
            .apply(&Changes {
                updated: vec![moved(ids[0], &from, &to, 0)],
                ..Changes::default()
            })
            .unwrap();
    }

    let choices = store.choices().unwrap();
    assert_eq!(choices[Path::new("/l/new")], strip);
    assert_eq!(choices[Path::new("/l/other")], manga);
}

#[test]
fn facts_are_kept_until_the_file_changes() {
    let (mut store, ids) = with_books(&["/l/1.cbz"]);
    let id = ids[0];
    assert_eq!(book(&store, id).facts, None);

    store.set_facts(id, 77, &Ok(examined(&[1, 2]))).unwrap();
    assert_eq!(book(&store, id).facts, None, "an old file");
    store.set_facts(id, 0, &Ok(examined(&[1, 2]))).unwrap();
    assert_eq!(book(&store, id).facts, Some(Ok(facts())));

    store.save_place(id, &at(3, 0.0), 0.2, false).unwrap();
    store
        .apply(&Changes {
            updated: vec![Update {
                other_contents: true,
                ..moved(id, "/l/1.cbz", "/l/1.cbz", 5)
            }],
            ..Changes::default()
        })
        .unwrap();
    let stored = book(&store, id);
    assert_eq!((stored.facts, stored.fingerprint), (None, 5));
    assert_eq!(stored.progress.place, at(3, 0.0));

    for problem in [
        BookError::Damaged,
        BookError::TooLarge,
        BookError::NoPages,
        BookError::Locked,
        BookError::NoTool,
    ] {
        store.set_facts(id, 5, &Err(problem.clone())).unwrap();
        let stored = book(&store, id);
        assert_eq!(stored.facts, Some(Err(problem)));
    }
}

#[test]
fn a_finished_book_stays_finished_when_it_is_read_again() {
    let (mut store, ids) = with_books(&["/l/1.cbz"]);
    store.save_place(ids[0], &at(9, 0.25), 1.0, true).unwrap();
    store.save_place(ids[0], &at(1, 0.0), 0.2, false).unwrap();

    let read = book(&store, ids[0]).progress;
    assert!(read.finished && read.opened.is_some());
    assert_eq!((&read.place, read.share), (&at(1, 0.0), 0.2));

    store
        .set_progress(&[(ids[0], Progress::default())])
        .unwrap();
    let unread = book(&store, ids[0]).progress;
    assert_eq!(unread, Progress::default());
    store.set_progress(&[(ids[0], read.clone())]).unwrap();
    assert_eq!(book(&store, ids[0]).progress, read);
}

#[test]
fn bookmarks_come_in_the_order_of_the_book() {
    let (store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz"]);
    store
        .add_bookmark(ids[0], &mark(at(5, 0.5), "le duel"))
        .unwrap();
    store.add_bookmark(ids[0], &mark(at(2, 0.0), "")).unwrap();
    store
        .add_bookmark(ids[1], &mark(at(1, 0.0), "autre"))
        .unwrap();

    let marks = store.bookmarks(ids[0]).unwrap();
    let places: Vec<_> = marks
        .iter()
        .map(|mark| (mark.place.position.page, mark.note.as_str()))
        .collect();
    assert_eq!(places, [(2, ""), (5, "le duel")]);

    store.set_note(marks[0].id, "carte").unwrap();
    store.remove_bookmark(marks[1].id).unwrap();
    let marks = store.bookmarks(ids[0]).unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].note, "carte");
    assert_eq!(store.bookmarks(ids[1]).unwrap().len(), 1);
}

#[test]
fn a_database_is_kept_from_one_start_to_the_next() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("data").join("library.db");
    for start in 0..2 {
        let (mut store, problem) = Store::open(&path);
        assert_eq!(problem, None);
        assert_eq!(store.known().unwrap().len(), start);
        store
            .apply(&Changes {
                new: vec![found(&format!("/l/{start}.cbz"), 0)],
                ..Changes::default()
            })
            .unwrap();
    }
}

#[test]
fn a_database_from_a_newer_version_is_left_alone() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    drop(Store::open(&path));
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 999)
        .unwrap();
    let before = fs::read(&path).unwrap();

    let (store, problem) = Store::open(&path);
    assert_eq!(problem, Some(StoreProblem::Newer));
    assert!(store.known().unwrap().is_empty(), "it still works");
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_forgotten_book_leaves_the_shelves_until_its_file_is_back() {
    let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz"]);
    store.save_place(ids[0], &at(4, 0.0), 0.5, false).unwrap();
    gone(&mut store, &ids[..1]);
    assert!(book(&store, ids[0]).missing, "still on its shelf");

    store.set_forgotten(&ids, true).unwrap();
    assert!(store.books().unwrap().is_empty());
    store
        .apply(&Changes {
            updated: vec![
                moved(ids[0], "/l/1.cbz", "/l/a.cbz", 0),
                moved(ids[1], "/l/2.cbz", "/l/b.cbz", 1),
            ],
            ..Changes::default()
        })
        .unwrap();
    assert_eq!(book(&store, ids[0]).progress.place, at(4, 0.0));
    assert_eq!(store.books().unwrap().len(), 1, "the other never left");
    store.set_forgotten(&ids, false).unwrap();
    assert_eq!(store.books().unwrap().len(), 2);
}

/// Writes in the middle of the file, as a failing disk would.
fn damage(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let middle = bytes.len() / 2;
    bytes[4_096..middle + 4_096].fill(0x5a);
    fs::write(path, bytes).unwrap();
}

#[test]
fn a_damaged_database_is_replaced_by_the_last_good_copy() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    let (mut store, _) = Store::open(&path);
    store
        .apply(&Changes {
            new: vec![found("/l/1.cbz", 0)],
            ..Changes::default()
        })
        .unwrap();
    drop(store);
    let backups = copies_folder(&path);
    let good = backups.join("library-2020-01-01.db");
    drop(Store::open(&path));
    let today = daily(&path).unwrap().remove(0);
    fs::rename(&today, &good).unwrap();
    // A more recent copy, but a bad one.
    fs::write(&today, "nothing").unwrap();
    damage(&path);

    let (store, problem) = Store::open(&path);
    assert_eq!(store.known().unwrap().len(), 1);
    let Some(StoreProblem::Restored { aside, copy }) = problem else {
        panic!("{problem:?}");
    };
    assert!(aside.exists());
    assert_eq!(copy.unwrap().days_ago, 0, "the date of the file");
}

/// Or the only copy of a first day would hold nothing.
#[test]
fn a_library_without_a_book_is_not_copied_before_it_has_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    let store = saved(&path, &["/l/1.cbz"]);
    assert!(daily(&path).unwrap().is_empty() && store.last_copy().is_none());
    // At the end of the session.
    store.copy_of_the_day().unwrap();
    assert_eq!(store.last_copy().unwrap().days_ago, 0);
    assert_eq!(look_at(&daily(&path).unwrap()[0]).unwrap().books, 1);
}

/// A power cut can leave the name without the contents.
#[test]
fn a_lost_database_is_replaced_by_the_last_copy() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    drop(Store::open(&path));
    let new = vec![found("/l/1.cbz", 0)];
    let (mut store, _) = Store::open(&path);
    store
        .apply(&Changes {
            new,
            ..Changes::default()
        })
        .unwrap();
    let good = copies_folder(&path).join("library-2020-01-01.db");
    store.copy_to(&good).unwrap();
    drop(store);
    for copy in daily(&path).unwrap() {
        if copy != good {
            fs::remove_file(copy).unwrap();
        }
    }

    let lose: [&dyn Fn(); 3] = [
        &|| fs::write(&path, "").unwrap(),
        &|| fs::write(&path, [0; 40_960]).unwrap(),
        &|| fs::remove_file(&path).unwrap(),
    ];
    for lose in lose {
        lose();
        let (store, problem) = Store::open(&path);
        assert!(problem.is_some(), "it is said");
        assert_eq!(store.known().unwrap().len(), 1);
        drop(store);
        let today = daily(&path).unwrap().pop().unwrap();
        assert_ne!(today, good);
        fs::remove_file(today).unwrap();
    }
}

#[test]
fn copies_made_with_the_clock_ahead_do_not_replace_those_of_today() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    drop(saved(&path, &["/l/1.cbz"]));
    drop(Store::open(&path));
    let today = daily(&path).unwrap().remove(0);
    for day in 1..=7 {
        let ahead = today.with_file_name(format!("library-2999-01-0{day}.db"));
        fs::copy(&today, ahead).unwrap();
    }
    fs::remove_file(&today).unwrap();

    drop(Store::open(&path));
    let kept = daily(&path).unwrap();
    assert_eq!(kept.len(), DAILY);
    assert_eq!(kept.last(), Some(&today), "and it is the first to restore");
}

#[test]
fn the_last_book_read_is_the_last_one_whatever_the_clock_was() {
    let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz"]);
    let ahead = Progress {
        opened: Some(now() + 1_000_000_000),
        ..Progress::default()
    };
    store.set_progress(&[(ids[0], ahead)]).unwrap();
    store.save_place(ids[1], &at(1, 0.0), 0.5, false).unwrap();
    let opened = |id| book(&store, id).progress.opened;
    assert!(opened(ids[1]) > opened(ids[0]));
}

#[cfg(unix)]
#[test]
fn a_disk_that_refuses_writing_still_shows_the_library() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let data = folder.path().join("100% sure?");
    let path = data.join("library.db");
    let (mut store, _) = Store::open(&path);
    store
        .apply(&Changes {
            new: vec![found("/l/1.cbz", 0)],
            ..Changes::default()
        })
        .unwrap();
    drop(store);
    let allow = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(&path, 0o444);
    allow(&data, 0o555);
    let (store, problem) = Store::open(&path);
    allow(&data, 0o755);

    assert!(matches!(problem, Some(StoreProblem::Unavailable(_))));
    assert_eq!(store.known().unwrap().len(), 1);
}

#[test]
fn a_copy_is_made_each_day_and_a_week_is_kept() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    let backups = copies_folder(&path);
    fs::create_dir(&backups).unwrap();
    for day in 1..=9 {
        fs::write(backups.join(format!("library-2020-01-0{day}.db")), "").unwrap();
    }
    fs::write(backups.join("mine.db"), "").unwrap();

    let mut store = Store::at(&path, true).unwrap();
    store
        .apply(&Changes {
            new: vec![found("/l/1.cbz", 0)],
            ..Changes::default()
        })
        .unwrap();
    drop(store);
    drop(Store::open(&path));
    let kept = daily(&path).unwrap();
    assert_eq!(kept.len(), DAILY);
    assert!(kept[0].ends_with("library-2020-01-04.db"));
    assert!(backups.join("mine.db").exists());
    let today = fs::metadata(&kept[6]).unwrap().modified().unwrap();
    drop(Store::open(&path));
    let again = fs::metadata(&kept[6]).unwrap().modified().unwrap();
    assert_eq!(today, again, "once a day");
}

#[test]
fn a_migration_adds_to_what_is_there_or_does_nothing() {
    let (mut store, _) = with_books(&["/l/1.cbz"]);
    let next = MIGRATIONS.len() + 1;
    let mut more = MIGRATIONS.to_vec();
    more.push("ALTER TABLE books ADD COLUMN rating INTEGER;");
    let state = |store: &Store| (store.version().unwrap(), store.known().unwrap().len());
    store.migrate(&more).unwrap();
    assert_eq!(state(&store), (next, 1));

    more.push("DELETE FROM books; NOT SQL;");
    assert!(store.migrate(&more).is_err());
    assert_eq!(state(&store), (next, 1));
}

#[test]
fn a_damaged_database_without_a_copy_is_set_aside() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    fs::write(&path, vec![b'x'; 5_000]).unwrap();

    let (store, problem) = Store::open(&path);
    let Some(StoreProblem::SetAside(aside)) = problem else {
        panic!("{problem:?}");
    };
    assert_eq!(fs::read(aside).unwrap(), vec![b'x'; 5_000]);
    assert!(store.known().unwrap().is_empty());
    drop(store);
    assert_eq!(Store::open(&path).1, None);
}

#[test]
fn a_database_that_cannot_be_written_does_not_stop_the_program() {
    let folder = tempfile::tempdir().unwrap();
    let blocked = folder.path().join("file");
    fs::write(&blocked, "").unwrap();
    let (store, problem) = Store::open(&blocked.join("library.db"));
    assert!(matches!(problem, Some(StoreProblem::Unavailable(_))));
    assert!(store.books().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_text_is_kept() {
    let bytes = b"/l/\xb0\xa1.cbz".to_vec();
    assert_eq!(path_bytes(&super::codes::path_from(bytes.clone())), bytes);
}

/// The database of version 0.1.0, with what someone did with it.
fn first_version(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(MIGRATIONS[0]).unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    let blob = |path: &str| path_bytes(Path::new(path));
    for (id, path, problem, page, checksum, share, opened) in [
        (1, "/l/s/1.cbz", None, 14, Some(114), 0.5, Some(1_000)),
        (2, "/l/s/2.cbz", None, 0, None, 1.0, Some(900)),
        (3, "/l/s/3.cbz", Some("disguised"), 0, None, 0.0, None),
        (4, "/l/Akira.cbz", None, 0, None, 0.0, None),
    ] {
        db.execute(
            "INSERT INTO books (id, path, size, modified, fingerprint, pages_key, added, pages,
                problem, page, offset, page_checksum, progress, finished, opened)
                VALUES (?1, ?2, 10, 1, ?1, ?1, 5, 20, ?3, ?4, 0.25, ?5, ?6, ?6 >= 1, ?7)",
            params![id, blob(path), problem, page, checksum, share, opened],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO bookmarks (book, page, offset, page_checksum, note, created)
            VALUES (1, 3, 0.5, 103, 'le pont', 7)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO series (folder, mode) VALUES (?1, 'strip')",
        [blob("/l")],
    )
    .unwrap();
}

#[test]
fn the_library_of_the_first_version_keeps_everything() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    first_version(&path);

    let (mut store, problem) = Store::open(&path);
    assert_eq!(problem, None);
    assert_eq!(store.version().unwrap(), MIGRATIONS.len());
    let before = copies_folder(&path).join("before-update-of-version-1.db");
    assert_eq!(look_at(&before).unwrap().books, 4, "a copy as it was");

    let first = book(&store, BookId(1));
    let place = first.progress.place;
    assert_eq!((place.position.page, place.position.offset), (14, 0.25));
    assert_eq!((place.checksum, place.size), (Some(114), None));
    assert!(!first.is_listed && first.is_marked);
    assert!(book(&store, BookId(2)).progress.finished);
    assert_eq!(book(&store, BookId(3)).facts, None, "looked at again");
    assert_eq!(store.bookmarks(BookId(1)).unwrap()[0].note, "le pont");
    let mode = store.choices().unwrap()[Path::new("/l")].mode;
    assert_eq!(mode, Some(Mode::Strip));

    // The table of the pages comes later, and moves nothing.
    let pages: Vec<u32> = (100..120).collect();
    store
        .set_facts(BookId(1), 1, &Ok(examined(&pages)))
        .unwrap();
    let first = book(&store, BookId(1));
    assert!(first.is_listed);
    assert_eq!(first.progress.place, place);
    assert_eq!(first.progress.moved_from, None);
}

/// A page is added at the start of the file, and one after the place.
#[test]
fn a_place_and_its_bookmarks_follow_an_edited_file() {
    let (mut store, ids) = with_books(&["/l/1.cbz"]);
    let id = ids[0];
    store
        .set_facts(id, 0, &Ok(examined(&[1, 2, 3, 4])))
        .unwrap();
    let at = |page: usize, checksum| Place {
        position: Position { page, offset: 0.5 },
        checksum: Some(checksum),
        size: Some(100 + u64::from(checksum)),
        around: None,
    };
    store.save_place(id, &at(2, 3), 0.6, false).unwrap();
    store.add_bookmark(id, &mark(at(0, 1), "début")).unwrap();
    store.add_bookmark(id, &mark(at(3, 4), "fin")).unwrap();
    let size = PageSize {
        width: 800,
        height: 1_200,
    };
    store
        .keep_sizes(id, &[(2, 103, size), (3, 999, size)])
        .unwrap();

    let edit = |store: &mut Store, contents: u32, pages: &[u32]| {
        let update = Update {
            other_contents: true,
            ..moved(id, "/l/1.cbz", "/l/1.cbz", contents)
        };
        let updated = vec![update];
        store
            .apply(&Changes {
                updated,
                ..Changes::default()
            })
            .unwrap();
        store.set_facts(id, contents, &Ok(examined(pages))).unwrap();
    };
    edit(&mut store, 5, &[9, 1, 2, 3, 8, 4]);

    let progress = book(&store, id).progress;
    assert_eq!(
        progress.place.position,
        Position {
            page: 3,
            offset: 0.5
        }
    );
    assert_eq!(progress.moved_from, Some(2));
    let marks = store.bookmarks(id).unwrap();
    let marks = marks.iter().map(|mark| mark.place.position.page);
    assert_eq!(marks.collect::<Vec<_>>(), [1, 5]);
    let known = store.known_pages(id).unwrap();
    assert_eq!(known[3], (103, Some(size)), "the dimensions follow too");
    assert_eq!(known[5], (104, None), "one of another file was not kept");

    // The page being read is gone, then so are most of them. They can come
    // back.
    let pages = |store: &Store| {
        let marks = store.bookmarks(id).unwrap();
        let marks = marks.iter().map(|mark| mark.place.position.page);
        (
            book(store, id).progress.place.position.page,
            marks.collect::<Vec<_>>(),
        )
    };
    edit(&mut store, 6, &[9, 1, 2, 7, 4]);
    assert_eq!(pages(&store), (3, vec![1, 4]));
    edit(&mut store, 7, &[9, 1]);
    assert_eq!(pages(&store), (3, vec![1, 4]));
    edit(&mut store, 8, &[1, 2, 3, 4]);
    assert_eq!(pages(&store), (2, vec![0, 3]));
    assert_eq!(book(&store, id).progress.moved_from, Some(2));
    store.save_place(id, &at(1, 1), 0.5, false).unwrap();
    assert_eq!(book(&store, id).progress.moved_from, None);
}

fn gone(store: &mut Store, ids: &[BookId]) {
    store
        .apply(&Changes {
            missing: ids.to_vec(),
            ..Changes::default()
        })
        .unwrap();
}

#[test]
fn a_missing_file_keeps_its_place_only_when_the_reader_did_something_with_it() {
    let paths = ["/l/1.cbz", "/l/2.cbz", "/l/3.cbz", "/l/4.cbz"];
    let (mut store, ids) = with_books(&paths);
    store.save_place(ids[0], &at(1, 0.0), 0.2, false).unwrap();
    store.set_progress(&[(ids[1], Progress::read())]).unwrap();
    store.add_bookmark(ids[2], &mark(at(1, 0.0), "")).unwrap();
    gone(&mut store, &ids);
    let shown: Vec<BookId> = store.books().unwrap().iter().map(|book| book.id).collect();
    assert_eq!(shown, ids[..3]);

    // The row of the last one waited for its file.
    store
        .apply(&Changes {
            updated: vec![moved(ids[3], "/l/4.cbz", "/l/4.cbz", 3)],
            ..Changes::default()
        })
        .unwrap();
    assert_eq!(store.books().unwrap().len(), 4);
    assert_eq!(store.known().unwrap().len(), 4);
}

/// Each second of reading is worth the same whatever copy it was done in.
#[test]
fn two_copies_share_what_the_reader_did() {
    let (mut store, ids) = with_books(&["/l/a/1.cbz"]);
    store.save_place(ids[0], &at(3, 0.5), 0.4, false).unwrap();
    store
        .add_bookmark(ids[0], &mark(at(1, 0.0), "ici"))
        .unwrap();
    store
        .apply(&Changes {
            new: vec![found("/l/b/1.cbz", 0), found("/l/b/2.cbz", 1)],
            ..Changes::default()
        })
        .unwrap();
    let copy = store.known().unwrap()[1].id;
    assert_eq!(book(&store, copy).progress, book(&store, ids[0]).progress);
    assert_eq!(store.bookmarks(copy).unwrap().len(), 1);

    store.save_place(copy, &at(9, 0.0), 1.0, true).unwrap();
    let first = book(&store, ids[0]);
    assert_eq!(first.progress, book(&store, copy).progress);
    assert!(first.progress.finished && first.finished_on.is_some());
    store.set_progress(&[(copy, Progress::default())]).unwrap();
    assert_eq!(book(&store, ids[0]).progress, Progress::default());
    let other = store.known().unwrap()[2].id;
    assert_eq!(book(&store, other).progress, Progress::default());

    // A copy that is changed goes its own way.
    let update = Update {
        other_contents: true,
        ..moved(copy, "/l/b/1.cbz", "/l/b/1.cbz", 7)
    };
    let updated = vec![update];
    store
        .apply(&Changes {
            updated,
            ..Changes::default()
        })
        .unwrap();
    store.save_place(copy, &at(2, 0.0), 0.3, false).unwrap();
    assert_eq!(book(&store, ids[0]).progress, Progress::default());
}

#[test]
fn the_day_a_book_was_finished_is_the_first_one() {
    let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz"]);
    store.save_place(ids[0], &at(9, 0.0), 1.0, true).unwrap();
    let end = book(&store, ids[0]).progress.finished_at;
    assert!(end.is_some());
    std::thread::sleep(Duration::from_millis(3));
    store.save_place(ids[0], &at(1, 0.0), 0.1, false).unwrap();
    store.save_place(ids[0], &at(9, 0.0), 1.0, true).unwrap();
    assert_eq!(book(&store, ids[0]).progress.finished_at, end);

    store.set_progress(&[(ids[1], Progress::read())]).unwrap();
    let by_hand = book(&store, ids[1]);
    assert_eq!(
        (by_hand.progress.finished_at, by_hand.finished_on),
        (None, None)
    );
}

#[test]
fn a_forgotten_book_is_deleted_only_when_nothing_can_bring_it_back() {
    let (mut store, ids) = with_books(&["/l/1.cbz", "/l/2.cbz", "/l/3.cbz"]);
    for id in &ids {
        store.save_place(*id, &at(1, 0.0), 0.5, false).unwrap();
        store.add_bookmark(*id, &mark(at(1, 0.0), "")).unwrap();
    }
    gone(&mut store, &ids[..2]);
    store.set_forgotten(&ids, true).unwrap();
    // The first one is taken back, and the file of the third is still there.
    store.set_forgotten(&ids[..1], false).unwrap();
    assert_eq!(
        store.remove_forgotten(Some(&ids)).unwrap(),
        [(5_000_000_000, 1)]
    );
    let left: Vec<BookId> = store.known().unwrap().iter().map(|book| book.id).collect();
    assert_eq!(left, [ids[0], ids[2]]);
    let marks: i64 = store
        .db
        .query_row("SELECT count(*) FROM bookmarks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(marks, 2);

    gone(&mut store, &ids[2..]);
    assert_eq!(store.remove_forgotten(None).unwrap().len(), 1);
    assert_eq!(store.known().unwrap().len(), 1);
}

fn saved(path: &Path, books: &[&str]) -> Store {
    let (mut store, _) = Store::open(path);
    let new = books.iter().enumerate();
    let new = new.map(|(index, book)| found(book, index as u32)).collect();
    store
        .apply(&Changes {
            new,
            ..Changes::default()
        })
        .unwrap();
    store
}

#[test]
fn a_saved_copy_says_what_it_holds_and_takes_the_place_of_the_library() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("data").join("library.db");
    let mut store = saved(&path, &["/l/a/1.cbz", "/l/a/2.cbz", "/l/b/1.cbz"]);
    let first = store.known().unwrap()[0].id;
    store.save_place(first, &at(7, 0.5), 0.5, false).unwrap();
    let copy = folder.path().join("été #1 50%.db");
    store.save_copy(&copy).unwrap();
    let facts = look_at(&copy).unwrap();
    assert_eq!((facts.books, facts.series, facts.read), (3, 2, 1));
    assert_eq!(facts.made.unwrap().days_ago, 0);
    assert_eq!(
        fs::read_dir(folder.path()).unwrap().count(),
        2,
        "no leftovers"
    );
    // On itself, or on a folder that is not there.
    assert!(store.save_copy(&path).is_err());
    assert!(store.restore(&path).is_err());

    store.save_place(first, &at(9, 0.0), 0.9, false).unwrap();
    gone(&mut store, &[first]);
    store.restore(&copy).unwrap();
    let back = book(&store, first);
    assert_eq!((back.progress.place, back.missing), (at(7, 0.5), false));
    // What was there can come back too, and the library is written as before.
    let before = store.list_copies();
    let before = before.iter().find(|copy| {
        let name = copy.path.file_name().unwrap().to_string_lossy();
        name.starts_with("before-restore-")
    });
    store.restore(&before.unwrap().path).unwrap();
    assert_eq!(book(&store, first).progress.place, at(9, 0.0));
    store.save_place(first, &at(1, 0.0), 0.1, false).unwrap();
    drop(store);
    assert_eq!(
        book(&Store::open(&path).0, first).progress.place,
        at(1, 0.0)
    );
}

#[test]
fn a_copy_of_the_first_version_can_be_restored() {
    let folder = tempfile::tempdir().unwrap();
    let old = folder.path().join("old.db");
    first_version(&old);
    let before = fs::read(&old).unwrap();
    let mut store = saved(
        &folder.path().join("data").join("library.db"),
        &["/l/x.cbz"],
    );
    assert_eq!(look_at(&old).unwrap().read, 2);
    store.restore(&old).unwrap();
    assert_eq!(book(&store, BookId(1)).progress.place.position.page, 14);
    assert_eq!(fs::read(&old).unwrap(), before, "the copy is only read");
    for _ in 0..4 {
        store.restore(&old).unwrap();
    }
    let kept = store.list_copies();
    let kept = kept
        .iter()
        .filter(|copy| copy.path.to_string_lossy().contains("before-restore-"));
    assert_eq!(kept.count(), 3);
}

#[test]
fn what_is_not_a_copy_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("data").join("library.db");
    let mut store = saved(&path, &["/l/1.cbz"]);
    let mut refuses = |copy: &Path, problem: CopyProblem| {
        assert_eq!(look_at(copy), Err(problem.clone()));
        assert_eq!(store.restore(copy), Err(problem));
        assert_eq!(store.known().unwrap().len(), 1);
    };

    let file = folder.path().join("x.db");
    fs::write(&file, vec![b'x'; 5_000]).unwrap();
    refuses(&file, CopyProblem::NotACopy);
    fs::write(&file, "").unwrap();
    refuses(&file, CopyProblem::NotACopy);
    let other = folder.path().join("other.db");
    let db = Connection::open(&other).unwrap();
    db.execute_batch("CREATE TABLE a (b); PRAGMA user_version = 1;")
        .unwrap();
    assert!(look_at(&other).is_err(), "of another program");

    let newer = folder.path().join("newer.db");
    first_version(&newer);
    let db = Connection::open(&newer).unwrap();
    db.pragma_update(None, "user_version", 99).unwrap();
    drop(db);
    refuses(&newer, CopyProblem::Newer);

    // A copy with a program of its own, which would run in the library.
    let trap = folder.path().join("trap.db");
    first_version(&trap);
    let db = Connection::open(&trap).unwrap();
    db.execute_batch("CREATE TRIGGER t AFTER UPDATE ON books BEGIN DELETE FROM bookmarks; END;")
        .unwrap();
    drop(db);
    refuses(&trap, CopyProblem::NotACopy);

    // Healthy for SQLite, with a page that no book has.
    let odd = folder.path().join("odd.db");
    first_version(&odd);
    let db = Connection::open(&odd).unwrap();
    db.execute_batch("UPDATE books SET page = -3").unwrap();
    drop(db);
    assert_eq!(store.restore(&odd), Err(CopyProblem::NotACopy));
    assert_eq!(store.known().unwrap().len(), 1);
}

#[test]
fn another_window_stops_a_restore_and_an_update_but_not_the_reading() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    let mut first = saved(&path, &["/l/1.cbz"]);
    let copy = folder.path().join("copy.db");
    first.save_copy(&copy).unwrap();

    let (mut second, problem) = Store::open(&path);
    assert_eq!(problem, None);
    let id = second.known().unwrap()[0].id;
    second.save_place(id, &at(3, 0.0), 0.3, false).unwrap();
    assert_eq!(book(&first, id).progress.place, at(3, 0.0));
    assert_eq!(first.restore(&copy), Err(CopyProblem::OtherWindow));
    assert_eq!(second.restore(&copy), Err(CopyProblem::OtherWindow));
    assert_eq!(book(&first, id).progress.place, at(3, 0.0));
    drop(first);
    second.restore(&copy).unwrap();
    assert_eq!(book(&second, id).progress, Progress::default());
    drop(second);

    // A database of the first version, while a window holds the lock.
    let old = folder.path().join("old").join("library.db");
    fs::create_dir(old.parent().unwrap()).unwrap();
    first_version(&old);
    let window = Lock::new(&old);
    let (store, problem) = Store::open(&old);
    assert_eq!(problem, Some(StoreProblem::Busy));
    assert_eq!(store.books().unwrap().len(), 4, "shown all the same");
    let version = |path: &Path| -> usize {
        let db = Connection::open(path).unwrap();
        db.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    };
    assert_eq!(version(&old), 1);
    drop((store, window));
    assert_eq!(Store::open(&old).1, None);
    assert_eq!(version(&old), MIGRATIONS.len());
}

/// Numbers that are always the same, to cut and to damage files.
fn random(seed: &mut u64, below: usize) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % below as u64) as usize
}

#[test]
fn a_file_cut_or_damaged_anywhere_gives_the_library_or_its_copy() {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("model").join("library.db");
    let names: Vec<String> = (0..300)
        .map(|n| format!("/l/Une série/Ch {n}.cbz"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut store = saved(&model, &names);
    let ids: Vec<BookId> = store.known().unwrap().iter().map(|book| book.id).collect();
    for id in &ids {
        store.save_place(*id, &at(4, 0.5), 0.5, false).unwrap();
        store
            .set_facts(
                *id,
                book(&store, *id).fingerprint,
                &Ok(examined(&[1, 2, 3])),
            )
            .unwrap();
    }
    let healthy = folder.path().join("healthy.db");
    store.save_copy(&healthy).unwrap();
    let bytes = fs::read(&healthy).unwrap();

    let mut seed = 88_172_645_463_325_252;
    for turn in 0..60 {
        let desk = folder.path().join(format!("{turn}"));
        let path = desk.join("library.db");
        let has_copy = turn % 2 == 0;
        fs::create_dir_all(copies_folder(&path)).unwrap();
        if has_copy {
            let copies = copies_folder(&path);
            fs::copy(&healthy, copies.join("library-2020-01-01.db")).unwrap();
            // The most recent one is cut as well.
            fs::write(copies.join("library-2020-01-02.db"), &bytes[..9_000]).unwrap();
        }
        let mut hurt = bytes.clone();
        if turn % 4 < 2 {
            hurt.truncate(random(&mut seed, bytes.len()));
        } else {
            for _ in 0..40 {
                let place = random(&mut seed, bytes.len());
                hurt[place] ^= 0x5a;
            }
        }
        fs::write(&path, hurt).unwrap();

        let (store, problem) = Store::open(&path);
        if has_copy {
            assert!(problem.is_some(), "{turn}");
            assert_eq!(store.books().unwrap().len(), 300, "{turn}: {problem:?}");
            assert!(
                store
                    .books()
                    .unwrap()
                    .iter()
                    .all(|book| book.progress.share == 0.5)
            );
        } else {
            assert!(
                matches!(problem, Some(StoreProblem::SetAside(_))) || problem.is_none(),
                "{turn}: {problem:?}"
            );
            assert!(store.known().is_ok());
        }
        // It works from then on.
        drop(store);
        assert_eq!(Store::open(&path).1, None, "{turn}");
    }
}

/// Run by hand on a small disk:
///
/// ```text
/// LEVOIRE_SMALL_DISK=/a/disk/of/2/MB cargo test -- --ignored full_disk
/// ```
#[test]
#[ignore = "needs a disk that can be filled"]
fn a_full_disk_loses_nothing() {
    let disk = PathBuf::from(std::env::var_os("LEVOIRE_SMALL_DISK").unwrap());
    let path = disk.join("data").join("library.db");
    let mut store = saved(&path, &["/l/1.cbz", "/l/2.cbz"]);
    let id = store.known().unwrap()[0].id;
    store.save_place(id, &at(5, 0.5), 0.5, false).unwrap();
    for copy in daily(&path).unwrap() {
        fs::remove_file(copy).unwrap();
    }
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.db");
    store.save_copy(&copy).unwrap();

    // Not a byte is left.
    let mut filler = fs::File::create(disk.join("filler")).unwrap();
    for size in [65_536, 512, 1] {
        while std::io::Write::write_all(&mut filler, &vec![1; size]).is_ok() {}
    }
    let on_disk = store.save_copy(&disk.join("copy.db"));
    assert!(
        matches!(on_disk, Err(CopyProblem::Failed(_))),
        "{on_disk:?}"
    );
    assert!(!disk.join("copy.db").exists() && !disk.join("copy.db.tmp").exists());
    assert!(store.restore(&copy).is_err());
    assert_eq!(book(&store, id).progress.place, at(5, 0.5));
    drop(store);

    let (store, problem) = Store::open(&path);
    assert_eq!(book(&store, id).progress.place, at(5, 0.5), "{problem:?}");
    drop(store);
    drop(filler);
    fs::remove_file(disk.join("filler")).unwrap();
    let (store, problem) = Store::open(&path);
    assert_eq!(problem, None);
    assert_eq!(book(&store, id).progress.place, at(5, 0.5));
    assert_eq!(daily(&path).unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn nobody_else_can_read_the_library() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("data").join("library.db");
    let store = saved(&path, &["/l/1.cbz"]);
    store.copy_of_the_day().unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    for file in ["library.db", "library.db-wal"] {
        assert_eq!(mode(&path.with_file_name(file)), 0o600, "{file}");
    }
    assert_eq!(mode(&daily(&path).unwrap()[0]), 0o600);
    drop(store);
}

fn skipped(checksum: u32) -> Skipped {
    Skipped {
        checksum,
        size: 100 + u64::from(checksum),
        picture: vec![1, 2, 3],
    }
}

/// Six chapters: page 7 comes at their end, page 9 is the cover of all of them,
/// page 5 is in two.
fn with_repeats() -> (Store, Vec<BookId>) {
    let names = ["1", "2", "3", "4", "5", "6"].map(|name| format!("/l/s/{name}.cbz"));
    let (mut store, ids) = with_books(&names.each_ref().map(String::as_str));
    for (rank, id) in ids.iter().enumerate() {
        let own = 100 + 10 * rank as u32;
        let mut pages = vec![9, own, own + 1, 7];
        if rank < 2 {
            pages.push(5);
        }
        store
            .set_facts(*id, rank as u32, &Ok(examined(&pages)))
            .unwrap();
    }
    (store, ids)
}

#[test]
fn a_page_that_comes_back_is_found_once_and_a_cover_is_not() {
    let (store, ids) = with_repeats();
    let folder = Path::new("/l/s");
    let look = |among: &[BookId]| store.repeats(ids[1], among, folder).unwrap();
    let repeat = Repeat {
        page: 3,
        checksum: 7,
        size: 107,
        books: 6,
    };
    assert_eq!(look(&ids).found, [repeat]);
    assert!(look(&ids).skipped.is_empty());
    assert_eq!(look(&ids[..3]).found[0].books, 3);
    assert!(look(&ids[..2]).found.is_empty(), "two are not enough");

    store.decide(folder, &skipped(7), true).unwrap();
    assert_eq!(
        look(&ids),
        Repeats {
            skipped: vec![3],
            found: vec![]
        }
    );
    let other = store.repeats(ids[1], &ids, Path::new("/l/other")).unwrap();
    assert_eq!((other.skipped.len(), other.found.len()), (0, 1));

    // Shown again, and never asked about again.
    store.decide(folder, &skipped(7), false).unwrap();
    assert_eq!(look(&ids), Repeats::default());
    assert!(store.skipped().unwrap().is_empty());
}

#[test]
fn a_chosen_cover_and_the_skipped_pages_follow_a_renamed_series() {
    let (mut store, ids) = with_books(&["/l/old/1.cbz"]);
    let (old, new) = (Path::new("/l/old"), Path::new("/l/new"));
    let cover = ChosenCover {
        picture: vec![0xff, 0xd8],
        colour: Some([1, 2, 200]),
    };
    store.set_cover(old, Some(&cover)).unwrap();
    store.decide(old, &skipped(7), true).unwrap();
    store
        .apply(&Changes {
            updated: vec![moved(ids[0], "/l/old/1.cbz", "/l/new/1.cbz", 0)],
            ..Changes::default()
        })
        .unwrap();
    let covers: HashMap<_, _> = store.chosen_covers().unwrap().into_iter().collect();
    assert_eq!(covers[new], cover);
    assert_eq!(store.skipped().unwrap()[new], [skipped(7)]);
    store.set_cover(new, None).unwrap();
    assert_eq!(store.chosen_covers().unwrap().len(), 1);
}

#[test]
fn the_shift_of_the_pairs_is_kept_for_one_book() {
    let (store, ids) = with_books(&["/l/s/1.cbz", "/l/s/2.cbz"]);
    store.set_shifted(ids[0], true).unwrap();
    let shifted = |id| book(&store, id).is_shifted;
    assert!(shifted(ids[0]) && !shifted(ids[1]));
}

/// Someone reached the end, then went back up for a drawing.
#[test]
fn a_book_is_finished_wherever_the_reader_is_after_the_end() {
    let (store, ids) = with_books(&["/l/s/1.cbz"]);
    store.save_place(ids[0], &at(4, 0.5), 0.6, true).unwrap();
    let progress = book(&store, ids[0]).progress;
    assert!(progress.finished && progress.finished_at.is_some());
    assert_eq!((progress.share, progress.place.position.page), (0.6, 4));
}

/// Three archives of thousands of white pages cut from the same file made the
/// database look at each pair of them.
#[test]
fn pages_that_are_all_the_same_are_counted_at_once() {
    let paths = ["/a/1.cbz", "/a/2.cbz", "/a/3.cbz"];
    let (mut store, ids) = with_books(&paths);
    for (rank, id) in ids.iter().enumerate() {
        let rank = rank as u32;
        // A cover of its own, a notice, then the white pages.
        let mut pages = vec![100 + rank, 8];
        pages.resize(20_000, 7);
        store.set_facts(*id, rank, &Ok(examined(&pages))).unwrap();
    }
    let start = std::time::Instant::now();
    let found = store.repeats(ids[0], &ids, Path::new("/a")).unwrap().found;
    assert!(start.elapsed() < Duration::from_secs(2));
    let found: Vec<_> = found
        .iter()
        .map(|found| (found.page, found.checksum, found.books))
        .collect();
    assert_eq!(found, [(1, 8, 3), (2, 7, 3)]);
}

#[test]
fn nothing_of_a_forgotten_series_is_left_in_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.db");
    let mut store = saved(&path, &["/l/Tower/1.cbz", "/l/Tower/2.cbz", "/l/Sea/1.cbz"]);
    let ids: Vec<BookId> = store.known().unwrap().iter().map(|book| book.id).collect();
    let picture = b"the picture of the tower".repeat(400);
    let cover = ChosenCover {
        picture: picture.clone(),
        colour: None,
    };
    let page = Skipped {
        checksum: 1,
        size: 2,
        picture,
    };
    for name in ["/l/Tower", "/l/Sea"] {
        store.set_cover(Path::new(name), Some(&cover)).unwrap();
        store.decide(Path::new(name), &page, true).unwrap();
        store
            .set_choice(Path::new(name), SeriesChoice::default())
            .unwrap();
    }
    let left = |store: &Store| {
        let covers = store.chosen_covers().unwrap().len();
        let skipped = store.skipped().unwrap().len();
        (covers, skipped, store.choices().unwrap().len())
    };
    store.save_place(ids[0], &at(1, 0.0), 0.5, false).unwrap();
    gone(&mut store, &ids[..2]);
    store.set_forgotten(&ids[..1], true).unwrap();
    assert_eq!(store.remove_forgotten(None).unwrap().len(), 2);
    assert_eq!(left(&store), (1, 1, 1));

    gone(&mut store, &ids[2..]);
    store.set_forgotten(&ids[2..], true).unwrap();
    store.remove_forgotten(None).unwrap();
    assert_eq!(left(&store), (0, 0, 0));
    drop(store);
    let file = fs::read(&path).unwrap();
    let tower = b"picture of the tower";
    assert!(!file.windows(tower.len()).any(|part| part == tower));
}

#[test]
fn a_novel_keeps_the_letters_around_its_places() {
    let (mut store, ids) = with_books(&["/l/a.epub", "/l/b.epub"]);
    let novel = Facts {
        letters: Some(480_000),
        author: Some("Ada".into()),
        series: Some("La Tour".into()),
        volume: Some("2".into()),
        ..facts()
    };
    let read = Examined {
        facts: novel.clone(),
        ..examined(&[1, 2, 3])
    };
    let fingerprint = book(&store, ids[0]).fingerprint;
    store.set_facts(ids[0], fingerprint, &Ok(read)).unwrap();
    assert_eq!(book(&store, ids[0]).facts, Some(Ok(novel)));

    let place = Place {
        around: Some("Le vent souffla".into()),
        ..at(1, 0.5)
    };
    store.save_place(ids[0], &place, 0.4, false).unwrap();
    assert_eq!(book(&store, ids[0]).progress.place, place);
    assert_eq!(book(&store, ids[1]).progress.place.around, None);
    // Marked as read by mistake: taking that back finds the place again.
    let before = book(&store, ids[0]).progress;
    store.set_progress(&[(ids[0], Progress::read())]).unwrap();
    let read = book(&store, ids[0]).progress;
    assert_eq!(read.place.around, None, "they are about another place");
    store.set_progress(&[(ids[0], before.clone())]).unwrap();
    assert_eq!(book(&store, ids[0]).progress, before);

    let mark = NewMark {
        sentence: "Elle ouvrit la porte.".into(),
        ..mark(
            Place {
                around: Some("Elle ouvrit".into()),
                ..at(2, 0.1)
            },
            "ici",
        )
    };
    store.add_bookmark(ids[0], &mark).unwrap();
    let kept = store.bookmarks(ids[0]).unwrap().remove(0);
    assert_eq!(NewMark::from(kept), mark);
}
