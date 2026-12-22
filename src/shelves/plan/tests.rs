use super::*;
use crate::library::{Kind, Number, Presence, Progress, SeriesChoice};

fn book(id: i64, name: &str) -> Book {
    Book {
        id: BookId::for_tests(id),
        path: format!("/l/{name}.cbz").into(),
        title: name.rsplit('/').next().unwrap().to_string(),
        number: None,
        pages: Some(20),
        problem: None,
        presence: Presence::Here,
        cover: None,
        colour: None,
        progress: Progress::default(),
        added: 0,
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
        choice: SeriesChoice::default(),
    }
}

fn alone(id: i64) -> Series {
    let name = format!("Alone {id}");
    Series {
        folder: format!("/l/{name}").into(),
        books: vec![book(id, &format!("{name}/{name}"))],
        name,
        choice: SeriesChoice::default(),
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
    opened: Option<&str>,
    shown: &[(Shelf, BookId)],
) -> Plan {
    Plan::new(
        library,
        &Room {
            size: size.into(),
            header: 72.0,
            typo: Typography::current(),
            opened: opened.map(Path::new),
            starts: &HashMap::new(),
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
    let plan = plan_with(&library, (782.0, 560.0), Some("/l/A"), &[]);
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
