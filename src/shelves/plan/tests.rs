use super::*;
use crate::library::{Kind, Number, Presence, Progress, SeriesChoice};

fn book(id: i64, name: &str) -> Book {
    Book {
        id: BookId::for_tests(id),
        path: format!("/l/{name}.cbz").into(),
        fingerprint: 1,
        is_document: false,
        title: name.rsplit('/').next().unwrap().to_string(),
        number: None,
        pages: Some(20),
        problem: None,
        is_partial: false,
        presence: Presence::Here,
        cover: None,
        colour: None,
        progress: Progress::default(),
        finished_on: None,
        is_new: false,
        is_marked: false,
        is_shifted: false,
        is_novel: false,
        letters: None,
        author: None,
        small_pages: std::path::PathBuf::new(),
        copies: Vec::new(),
    }
}

/// Chapters of a series, with the first ones read.
fn series(name: &str, first_id: i64, chapters: usize, read: usize) -> Series {
    let books = (0..chapters)
        .map(|index| {
            let mut book = book(first_id + index as i64, &format!("{name}/{index}"));
            book.number = Some(Number {
                kind: Kind::Chapter,
                value: (index + 1).to_string(),
                volume: None,
                declared: false,
            });
            if index < read {
                book.progress = Progress {
                    opened: Some(index as i64),
                    ..Progress::read()
                };
            }
            book
        })
        .collect();
    Series {
        folder: format!("/l/{name}").into(),
        name: name.to_string(),
        books,
        gaps: Vec::new(),
        choice: SeriesChoice::default(),
        skipped: Vec::new(),
        has_chosen_cover: false,
    }
}

fn alone(id: i64) -> Series {
    let name = format!("Alone {id}");
    Series {
        folder: format!("/l/{name}").into(),
        books: vec![book(id, &format!("{name}/{name}"))],
        name,
        gaps: Vec::new(),
        choice: SeriesChoice::default(),
        skipped: Vec::new(),
        has_chosen_cover: false,
    }
}

fn library(series: Vec<Series>) -> Library {
    Library {
        series,
        ..Library::default()
    }
}

fn plan_with(
    library: &Library,
    size: (f32, f32),
    opened: Option<&Shelf>,
    shown: &[(Shelf, BookId)],
) -> Plan {
    Plan::new(
        library,
        &Room {
            size: size.into(),
            header: 72.0,
            typo: Typography::current(),
            opened,
            starts: &HashMap::new(),
            unbound: None,
            shown,
        },
    )
}

fn plan(library: &Library, size: (f32, f32)) -> Plan {
    plan_with(library, size, None, &[])
}

/// The shelves of the approved drawing, at its size.
#[test]
fn the_drawing_is_followed_to_the_pixel() {
    let library = library(vec![series("A", 1, 80, 11), alone(200), alone(201)]);
    let plan = plan(&library, (782.0, 560.0));
    let bases: Vec<f32> = plan.rows.iter().map(|row| row.base).collect();
    assert_eq!(bases, [264.0, 472.0]);

    let first = &plan.rows[0].runs[0].books[0];
    assert!(first.facing);
    let cover = Rectangle::new(Point::new(44.0, 104.0), Size::new(112.0, 160.0));
    assert_eq!(first.bounds, cover);

    let run = &plan.rows[1].runs[0];
    assert_eq!(run.books[0].bounds.position(), Point::new(44.0, 356.0));
    assert_eq!(run.books[0].bounds.size(), Size::new(20.0, 116.0));
    assert!(run.visible.contains(&10) && run.visible.contains(&11));
}

#[test]
fn a_long_series_shows_the_place_being_read() {
    let library = library(vec![series("A", 1, 1_000, 500)]);
    let plan = plan(&library, (782.0, 560.0));
    let run = plan.run(&Shelf::Series("/l/A".into())).unwrap();
    assert!(run.visible.contains(&499) && run.visible.contains(&500));
    assert!(run.books.len() < 40, "only what shows is there");
    assert_eq!(run.all.len(), 1_000);
    // The rest is bound on both sides, and each book is somewhere.
    let (first, last) = (&run.books[0], &run.books[run.books.len() - 1]);
    assert!(first.is_volume() && last.is_volume());
    assert_eq!((first.ranks.start, last.ranks.end), (0, 1_000));
    let words = |standing: &Standing| match &standing.words {
        Words::Spine { number, .. } => number.clone(),
        Words::Cover { .. } => panic!("a spine"),
    };
    assert_eq!(words(first), format!("1-{}", first.ranks.end));
    assert_eq!(words(last), format!("{}-1000", last.ranks.start + 1));
    let id = |index: usize| library.series[0].books[index].id;
    let shelf = Shelf::Series("/l/A".into());
    assert_eq!(plan.find(&shelf, id(3)).unwrap().2.id, id(0));
}

#[test]
fn every_book_of_a_series_is_on_the_shelf_at_any_width() {
    let shelf = Shelf::Series("/l/A".into());
    for count in [15, 80, 1_000] {
        let library = library(vec![series("A", 1, count, count / 2)]);
        for width in [200.0, 320.0, 782.0, 1_160.0, 1_920.0, 3_840.0] {
            for scale in [0.72, 1.0, 1.68] {
                let typo = Typography {
                    scale,
                    ..Typography::current()
                };
                let room = Room {
                    size: Size::new(width, 700.0),
                    header: 72.0,
                    typo,
                    opened: None,
                    starts: &HashMap::new(),
                    unbound: None,
                    shown: &[],
                };
                let plan = Plan::new(&library, &room);
                let run = plan.run(&shelf).unwrap();
                let mut next = 0;
                for standing in &run.books {
                    assert_eq!(standing.ranks.start, next, "{count} in {width}");
                    next = standing.ranks.end;
                }
                assert_eq!(next, count, "{count} in {width} at {scale}");
                let last = run.books.last().unwrap().bounds;
                assert!(last.x + last.width <= width - BOARD_MARGIN + 1.0);
            }
        }
    }
}

/// "It opens across the width", as every book of the volume does.
#[test]
fn an_opened_volume_shows_all_its_books_on_shelves_of_their_own() {
    let mut library = library(vec![series("A", 1, 80, 70), alone(200)]);
    library.series[0].books[79].is_new = true;
    let shelf = Shelf::Series("/l/A".into());
    let run = |plan: &Plan| plan.run(&shelf).unwrap().books[0].clone();
    for width in [200.0, 782.0, 1_160.0, 3_840.0] {
        let closed = plan(&library, (width, 700.0));
        let first = run(&closed);
        assert!(first.is_volume() || width != 782.0, "{width}");
        let books = &library.series[0].books[first.ranks];
        let opened = Unbound {
            shelf: shelf.clone(),
            books: books.iter().map(|book| book.id).collect(),
        };
        let room = Room {
            size: Size::new(width, 700.0),
            header: 72.0,
            typo: Typography::current(),
            opened: None,
            starts: &HashMap::new(),
            unbound: Some(&opened),
            shown: &[],
        };
        let plan = Plan::new(&library, &room);
        let rows = plan.rows.iter().filter(|row| row.runs[0].shelf == shelf);
        let rows: Vec<&Row> = rows.collect();
        assert!(rows.iter().all(|row| row.runs.len() == 1), "on its own");
        for id in &opened.books {
            let (.., standing) = plan.find(&shelf, *id).unwrap();
            assert!(!standing.is_volume(), "{id:?} in {width}");
        }
        assert!(!rows[0].runs[0].label.is_empty() || width < 300.0);
        assert!(rows[1..].iter().all(|row| row.runs[0].label.is_empty()));
    }
}

#[test]
fn an_absent_chapter_leaves_its_place_empty() {
    let mut library = library(vec![series("A", 1, 12, 3)]);
    library.series[0].gaps = vec![crate::library::Gap {
        before: 5,
        numbers: "5-6".into(),
        count: 2,
    }];
    let shelf = Shelf::Series("/l/A".into());
    for opened in [None, Some(&Shelf::Series("/l/A".into()))] {
        let plan = plan_with(&library, (1_160.0, 700.0), opened, &[]);
        let run = plan.run(&shelf).unwrap();
        let (place, numbers) = &run.gaps[0];
        assert_eq!(numbers, "5-6");
        let (before, after) = (&run.books[4].bounds, &run.books[5].bounds);
        assert!(before.x + before.width < place.x && place.x + place.width < after.x + 0.6);
        assert_eq!(run.books.len(), 12);
    }
}

/// What the reader has to see is never hidden in a volume while there is room.
#[test]
fn a_new_a_marked_and_a_lost_chapter_stand_out_of_the_volumes() {
    let mut library = library(vec![series("A", 1, 200, 150)]);
    let books = &mut library.series[0].books;
    books[199].is_new = true;
    books[20].is_marked = true;
    books[90].presence = Presence::Missing;
    let plan = plan(&library, (1_160.0, 700.0));
    let run = plan.run(&Shelf::Series("/l/A".into())).unwrap();
    for index in [20, 90, 199] {
        let standing = run.books.iter().find(|book| book.ranks.contains(&index));
        assert!(!standing.unwrap().is_volume(), "{index}");
    }
}

/// A volume says which of its chapters are lost, and where.
#[test]
fn a_volume_shows_the_chapters_it_does_not_have() {
    let mut library = library(vec![series("A", 1, 80, 70)]);
    let books = &mut library.series[0].books;
    for index in [10, 11, 30] {
        books[index].presence = Presence::Missing;
        books[index + 1].is_marked = true;
    }
    library.series[0].gaps = vec![crate::library::Gap {
        before: 20,
        numbers: "20-22".into(),
        count: 3,
    }];
    let plan = plan(&library, (260.0, 700.0));
    let run = plan.run(&Shelf::Series("/l/A".into())).unwrap();
    let volume = &run.books[0];
    assert!(volume.ranks.start <= 10 && volume.ranks.end > 31);
    let lost: Vec<Lost> = volume.holes.iter().map(|hole| hole.what).collect();
    assert_eq!(lost, [Lost::Gone, Lost::Absent, Lost::Gone]);
    assert_eq!(volume.absent, 3);
    let places: Vec<f32> = volume
        .holes
        .iter()
        .flat_map(|hole| [hole.across.start, hole.across.end])
        .collect();
    assert!(places.is_sorted() && places[5] <= 1.0, "{places:?}");
}

#[test]
fn nothing_leaves_the_boards_at_any_width() {
    let mut all = vec![series("A", 1, 80, 11), series("B", 100, 3, 0)];
    all.extend((200..240).map(alone));
    let library = library(all);
    for width in [120.0, 200.0, 420.0, 782.0, 1_294.0, 3_840.0] {
        let plan = plan(&library, (width, 900.0));
        for run in plan.rows.iter().flat_map(|row| &row.runs) {
            assert!(!run.books.is_empty(), "{width}");
            for pair in run.books.windows(2) {
                let end = pair[0].bounds.x + pair[0].bounds.width;
                assert!(end <= pair[1].bounds.x + 0.6, "{width}: books overlap");
            }
            let last = run.books.last().unwrap().bounds;
            // One book shows even where it does not fit.
            let fits = last.x + last.width <= width - BOARD_MARGIN + 1.0;
            assert!(fits || run.books.len() == 1, "{width}: {last:?}");
        }
    }
}

#[test]
fn a_book_that_must_show_moves_its_run() {
    let library = library(vec![series("A", 1, 80, 0)]);
    let shelf = Shelf::Series("/l/A".into());
    for index in [0, 40, 79] {
        let id = library.series[0].books[index].id;
        let plan = plan_with(&library, (782.0, 560.0), None, &[(shelf.clone(), id)]);
        assert!(plan.find(&shelf, id).is_some(), "{index}");
    }
    // The end of the series fills the shelf to its end.
    let last = library.series[0].books[79].id;
    let plan = plan_with(&library, (782.0, 560.0), None, &[(shelf.clone(), last)]);
    assert!(plan.run(&shelf).unwrap().books.len() > 20);
}

#[test]
fn a_whole_series_shows_every_book_once() {
    let library = library(vec![series("A", 1, 80, 11), alone(200)]);
    let plan = plan_with(
        &library,
        (782.0, 560.0),
        Some(&Shelf::Series("/l/A".into())),
        &[],
    );
    let shown: Vec<BookId> = plan
        .rows
        .iter()
        .flat_map(|row| &row.runs)
        .flat_map(|run| run.books.iter().map(|standing| standing.id))
        .collect();
    let all: Vec<BookId> = library.series[0].books.iter().map(|book| book.id).collect();
    assert_eq!(shown, all);
    assert!(plan.rows.len() > 1);
}

/// A ribbon as long as the part above the words touches none of them.
#[test]
fn the_number_of_a_spine_is_whole_and_leaves_room_for_the_ribbon() {
    let mut names = library(
        ["Lookism", "나 혼자만 레벨업", "The Beginning After the End"]
            .into_iter()
            .enumerate()
            .flat_map(|(index, name)| {
                let first = index as i64 * 200;
                [series(name, first, 112, 0), alone(first + 150)]
            })
            .collect(),
    );
    for series in &mut names.series {
        let last = series.books.last_mut().unwrap();
        last.progress.opened = Some(1);
        last.progress.share = 0.5;
    }
    for (scale, width) in [(1.0, 1_160.0), (1.68, 1_160.0), (1.68, 3_440.0)] {
        let typo = Typography {
            scale,
            ..Typography::current()
        };
        let plan = Plan::new(
            &names,
            &Room {
                size: Size::new(width, 900.0),
                header: 72.0,
                typo,
                opened: None,
                starts: &HashMap::new(),
                unbound: None,
                shown: &[],
            },
        );
        let first = &plan.rows[0].runs[0];
        for standing in first.books.iter().filter(|standing| !standing.facing) {
            let Words::Spine {
                number,
                title,
                free,
                ..
            } = &standing.words
            else {
                panic!("a spine");
            };
            assert!(number == "112" || number.is_empty() && !title.is_empty());
            let title = title.join(" ");
            assert!(!title.contains(' ') || !is_upright(&title));
            assert!(*free >= 14.0 * plan.unit, "{standing:?}");
        }
    }
}

#[test]
fn a_cover_names_its_series_then_the_book() {
    let mut library = library(vec![series("Omniscient Reader", 1, 9, 0), alone(200)]);
    for (index, book) in [(0, 6), (1, 0)] {
        library.series[index].books[book].progress.opened = Some(index as i64);
        library.series[index].books[book].progress.share = 0.2;
    }
    let plan = plan(&library, (782.0, 560.0));
    let words: Vec<_> = plan.rows[0].runs[0]
        .books
        .iter()
        .map(|standing| match &standing.words {
            Words::Cover { series, book } => (series.join(" "), book.join(" ")),
            Words::Spine { .. } => panic!("a cover"),
        })
        .collect();
    assert_eq!(words[0], (String::new(), "Alone 200".into()));
    assert_eq!(words[1].0, "Omniscient Reader");
    assert!(words[1].1.ends_with('7'));
}

#[test]
fn up_and_down_go_straight_to_the_nearest_book() {
    let library = library(vec![series("A", 1, 80, 11), alone(200)]);
    let plan = plan(&library, (782.0, 560.0));
    let cover = plan.rows[0].runs[0].books[0].clone();
    let (shelf, below) = plan.across(&Shelf::Reading, cover.id, true).unwrap();
    let under = plan.find(&shelf, below).unwrap().2.bounds.center_x();
    assert!((under - cover.bounds.center_x()).abs() <= 11.0);
    assert_eq!(plan.across(&shelf, below, true), None);
    assert_eq!(plan.across(&shelf, below, false).unwrap().0, Shelf::Reading);
}

fn novel(id: i64, path: &str, letters: u64) -> Series {
    let book = Book {
        path: path.into(),
        is_novel: true,
        letters: Some(letters),
        ..book(id, path)
    };
    Series {
        folder: path.into(),
        name: book.title.clone(),
        books: vec![book],
        ..alone(id)
    }
}

/// For a novel, the title is the only name on the spine.
#[test]
fn a_long_title_uses_the_height_of_its_spine() {
    let titled = |id, title: &str, letters| {
        let mut series = novel(id, &format!("/l/Mer/{id}.epub"), letters);
        series.books[0].title = title.into();
        series
    };
    let long = "Vingt mille lieues sous les mers";
    let mut library = library(vec![
        titled(1, "Le Retour", 200_000),
        titled(2, long, 200_000),
        titled(3, long, 3_000_000),
        titled(4, long, 3_000_000),
    ]);
    library.series[3].books[0].is_new = true;
    let plan = plan(&library, (900.0, 560.0));
    let run = plan.run(&Shelf::Novels("/l/Mer".into())).unwrap();
    let words = |rank: usize| match &run.books[rank].words {
        Words::Spine { title, free, .. } => (title.join(" "), title.len(), *free),
        Words::Cover { .. } => panic!("a spine"),
    };
    assert_eq!(words(0).0, "Le Retour");
    let kept = |rank| words(rank).0.trim_end_matches('…').trim_end().len();
    assert!(kept(1) >= "Vingt mille".len(), "{:?}", words(1));
    assert!(kept(2) >= "Vingt mille lieues".len(), "{:?}", words(2));
    assert_eq!(words(2).1, 2, "on a thick spine");
    for (rank, above) in [(1, UNDER_BAND), (2, UNDER_BAND), (3, ABOVE_WORDS)] {
        assert!(
            words(rank).2 >= (above - 0.5) * plan.unit,
            "{:?}",
            words(rank)
        );
    }
}

/// Novels stand under the name of their folder, as thick as they are long.
#[test]
fn novels_stand_by_folder_and_are_as_thick_as_they_are_long() {
    let mut library = library(vec![
        novel(1, "/l/Mer/a.epub", 200_000),
        novel(2, "/l/Mer/b.epub", 900_000),
        novel(3, "/l/Mer/c.epub", 5_000_000),
        novel(4, "/l/d.epub", 300_000),
        novel(5, "/l/Auteur/Titre/e.epub", 300_000),
        alone(6),
    ]);
    library.folders.push(crate::library::Folder {
        path: "/l".into(),
        available: true,
        watched: true,
    });
    let plan = plan(&library, (900.0, 560.0));
    let ids = |shelf: Shelf| -> Vec<BookId> { plan.run(&shelf).unwrap().all.clone() };
    let known =
        |ids: &[i64]| -> Vec<BookId> { ids.iter().map(|id| BookId::for_tests(*id)).collect() };
    let folder = Shelf::Novels("/l/Mer".into());
    assert_eq!(ids(folder.clone()), known(&[1, 2, 3]));
    let count = wording::counted("count_novels", 3);
    assert_eq!(plan.run(&folder).unwrap().label, format!("Mer, {count}"));
    assert_eq!(ids(Shelf::Novels(PathBuf::new())), known(&[4, 5]));
    assert_eq!(ids(Shelf::Alone), known(&[6]));

    let books = &plan.run(&folder).unwrap().books;
    let widths: Vec<f32> = books.iter().map(|standing| standing.bounds.width).collect();
    assert!(widths[0] < widths[1] && widths[1] < widths[2], "{widths:?}");
    assert!(widths[2] < 2.0 * widths[0], "a logarithm");

    // A folder of novels that is only called so.
    let name = t("shelf_novels").to_uppercase();
    let path = |rank| format!("/l/{name}/{rank}.epub");
    let own = self::library(vec![novel(1, &path(1), 1), novel(2, &path(2), 1)]);
    let own = self::plan(&own, (900.0, 560.0));
    assert_eq!(own.rows[0].runs[0].label, name);

    // The whole shelf, with a height for each.
    let opened = plan_with(&library, (260.0, 560.0), Some(&folder), &[]);
    let shown = opened.rows.iter().flat_map(|row| &row.runs);
    assert_eq!(shown.map(|run| run.books.len()).sum::<usize>(), 3);
    assert!(has(&library, &folder) && !has(&library, &Shelf::Novels("/l/x".into())));
    let found = found(&library, "c");
    assert!(found.contains(&(folder, BookId::for_tests(3))));
}
