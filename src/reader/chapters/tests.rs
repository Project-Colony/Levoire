use super::*;
use crate::picture::{Margins, PageSize};
use crate::reader::Direction;

/// A chapter of pages 600 by 1 000 in a window of 600 by 900, so that the
/// band is 300 high.
fn chapter(pages: usize) -> Reading {
    let mut reading = Reading::new(
        pages,
        Mode::Strip,
        Direction::LeftToRight,
        Position::default(),
    );
    reading.set_view(600.0, 900.0, 1.0);
    reading.set_fit(crate::reader::Fit::Width);
    let size = PageSize {
        width: 600,
        height: 1_000,
    };
    reading.set_sizes((0..pages).map(|page| (page, Some(size))));
    reading
}

fn three(pages: [usize; 3]) -> Chapters {
    let [before, current, after] = pages.map(chapter);
    let mut chapters = Chapters::new(current);
    chapters.set_neighbour(Which::Before, before);
    chapters.set_neighbour(Which::After, after);
    chapters
}

fn tops(chapters: &Chapters) -> Vec<(Which, usize, f32)> {
    chapters
        .visible()
        .iter()
        .map(|(which, page)| (*which, page.page, page.y))
        .collect()
}

#[test]
fn scrolling_goes_from_one_chapter_to_the_next_without_a_jump() {
    let mut chapters = three([1, 2, 2]);
    assert_eq!(chapters.scroll_by(1_900.0), (true, None));
    assert_eq!(
        tops(&chapters),
        [(Which::Current, 1, -900.0), (Which::After, 0, 400.0)]
    );
    assert_eq!(
        chapters.bands(),
        [Band {
            under: Which::Current,
            y: 100.0,
            height: 300.0
        }]
    );
    assert!(chapters.current().is_read());

    assert_eq!(chapters.scroll_by(500.0), (true, Some(Crossed::Next)));
    assert_eq!(tops(&chapters), [(Which::Current, 0, -100.0)]);
    assert!(chapters.get(Which::After).is_none());
    assert_eq!(chapters.get(Which::Before).unwrap().progress(), 1.0);

    assert_eq!(chapters.scroll_by(-500.0), (true, Some(Crossed::Previous)));
    assert_eq!(
        tops(&chapters),
        [(Which::Current, 1, -900.0), (Which::After, 0, 400.0)]
    );
}

#[test]
fn the_next_chapter_is_the_one_to_name_once_it_is_in_the_middle() {
    // The band goes from 2 000 to 2 300, and the window is 900 high.
    let mut chapters = three([1, 2, 2]);
    chapters.scroll_by(1_690.0);
    assert_eq!(chapters.in_the_middle(), Which::Current);
    chapters.scroll_by(20.0);
    assert_eq!(chapters.in_the_middle(), Which::After);
    let distance = chapters.distance_to_next();
    assert_eq!(chapters.scroll_by(distance), (true, Some(Crossed::Next)));
    assert_eq!(chapters.in_the_middle(), Which::Current);
    assert_eq!(chapters.current().current_pages(), (0, 0));
}

#[test]
fn going_up_enters_the_end_of_the_chapter_before() {
    let mut chapters = three([2, 1, 1]);
    assert_eq!(chapters.scroll_by(-400.0), (true, Some(Crossed::Previous)));
    assert_eq!(
        tops(&chapters),
        [(Which::Current, 1, -900.0), (Which::After, 0, 400.0)]
    );
    // Nothing is known before this one yet.
    while chapters.scroll_by(-400.0).0 {}
    assert_eq!(tops(&chapters)[0], (Which::Current, 0, 0.0));
}

#[test]
fn the_last_chapter_ends_with_its_band_at_the_bottom() {
    let mut chapters = Chapters::new(chapter(2));
    while chapters.scroll_by(700.0).0 {}
    assert_eq!(chapters.bands()[0].y, 600.0);
    assert!(chapters.current().is_read());
    assert_eq!(chapters.stride(true).distance, 0.0);
}

/// Makes a step at once, as with reduced motion.
fn step(chapters: &mut Chapters, forward: bool) -> (bool, Option<Crossed>) {
    let stride = chapters.stride(forward);
    match stride.to {
        Some(stop) => {
            let moved = stride.distance != 0.0;
            (moved, chapters.return_to(stop).1)
        }
        None => chapters.scroll_by(stride.distance),
    }
}

#[test]
fn a_step_stops_at_the_start_of_the_next_chapter() {
    let mut chapters = three([1, 1, 3]);
    assert_eq!(step(&mut chapters, true), (true, None));
    assert_eq!(step(&mut chapters, true), (true, Some(Crossed::Next)));
    assert_eq!(tops(&chapters)[0], (Which::Current, 0, 0.0));
    assert!(step(&mut chapters, true).0);
    assert_eq!(step(&mut chapters, false), (true, None));
    let back = step(&mut chapters, false);
    assert_eq!(back, (true, Some(Crossed::Previous)));
}

/// The spaces between the drawings of a real page are anywhere, and the steps
/// back from them could stop elsewhere.
#[test]
fn a_thousand_steps_are_undone_exactly() {
    let mut chapters = Chapters::new(chapter(1));
    let bands = |page: usize| {
        let band = |start: f32| crate::picture::Band {
            start,
            end: start + 0.031,
            rows: 31,
            colour: [255; 3],
        };
        let shift = (page * 37 % 29) as f32 / 100.0;
        [band(0.07 + shift), band(0.53 + shift)]
    };
    let long = || {
        let mut reading = chapter(300);
        for page in 0..300 {
            reading.set_drawing(page, &bands(page), Margins::default());
        }
        reading
    };
    chapters.set_neighbour(Which::Current, long());
    let mut stops = Vec::new();
    for count in 0..1_000 {
        if chapters.get(Which::After).is_none() {
            chapters.set_neighbour(Which::After, long());
        }
        stops.push(chapters.stop());
        // In whole pixels or not, as a glide leaves it.
        let stride = chapters.stride(true);
        if count % 3 == 0 {
            chapters.scroll_by(stride.distance);
        } else {
            chapters.return_to(stride.to.unwrap());
        }
    }
    assert_eq!(chapters.number, 2);
    while let Some(stop) = stops.pop() {
        if chapters.get(Which::Before).is_none() && chapters.number > 0 {
            chapters.set_neighbour(Which::Before, long());
        }
        step(&mut chapters, false);
        assert_eq!(chapters.stop(), stop, "with {} left", stops.len());
    }
}

/// Another move makes the next step back one of its own.
#[test]
fn a_step_back_after_another_move_is_not_an_undo() {
    let mut chapters = Chapters::new(chapter(9));
    step(&mut chapters, true);
    chapters.scroll_by(70.0);
    step(&mut chapters, false);
    assert_eq!(tops(&chapters)[0].2, -70.0);
}

#[test]
fn a_step_that_cuts_a_drawing_shows_where_the_last_one_ended() {
    let mut chapters = three([1, 9, 1]);
    let stride = chapters.stride(true);
    let cut = stride.cut.unwrap();
    assert_eq!(chapters.y_of(cut), Some(900.0));
    chapters.scroll_by(stride.distance);
    assert_eq!(chapters.y_of(cut), Some(900.0 - stride.distance));

    // Nothing is cut when the step ends between two drawings, or chapters.
    let band = crate::picture::Band {
        start: 0.7,
        end: 0.8,
        rows: 100,
        colour: [0; 3],
    };
    let mut chapters = three([1, 1, 1]);
    chapters.update(Which::Current, |reading| {
        reading.set_drawing(0, &[band], Margins::default());
    });
    let stride = chapters.stride(true);
    assert_eq!((stride.distance, stride.cut), (792.0, None));
    chapters.return_to(stride.to.unwrap());
    assert_eq!(chapters.stride(true).cut, None);
}

/// Chapters of one drawing must not be crossed by themselves.
#[test]
fn very_short_chapters_are_crossed_one_at_a_time() {
    let mut chapters = three([1, 1, 1]);
    let mut crossed = 0;
    for _ in 0..13 {
        crossed += usize::from(chapters.scroll_by(100.0).1.is_some());
    }
    assert_eq!(crossed, 1);
}

#[test]
fn a_size_that_comes_for_the_chapter_above_moves_nothing() {
    let mut chapters = three([3, 2, 2]);
    chapters.scroll_by(500.0);
    let before = tops(&chapters);
    let size = PageSize {
        width: 600,
        height: 9_000,
    };
    chapters.update(Which::Before, |reading| {
        reading.set_sizes([(0, Some(size))]);
    });
    assert_eq!(tops(&chapters), before);
}

#[test]
fn the_next_chapter_is_loaded_when_the_end_comes_near() {
    let mut chapters = three([5, 5, 5]);
    chapters.scroll_by(1_500.0);
    assert!(
        !chapters
            .wanted()
            .iter()
            .any(|(which, _)| *which == Which::After)
    );
    chapters.scroll_by(2_100.0);
    let wanted: Vec<_> = chapters
        .wanted()
        .into_iter()
        .map(|(which, page)| (which, page.page, page.visible))
        .collect();
    assert_eq!(
        wanted,
        [
            (Which::Current, 3, true),
            (Which::Current, 4, true),
            (Which::After, 0, false),
            (Which::After, 1, false),
            (Which::Current, 2, false),
        ]
    );
}

fn volumes(pages: [usize; 3]) -> Chapters {
    let mut chapters = three(pages);
    chapters.update_all(|reading| {
        reading.set_mode(Mode::Page);
        reading.set_fit(crate::reader::Fit::Page);
    });
    chapters.update(Which::Before, |reading| {
        let end = Position {
            page: usize::MAX,
            offset: 1.0,
        };
        reading.go_to(end);
    });
    chapters
}

#[test]
fn page_by_page_the_words_between_two_chapters_have_a_page() {
    let mut chapters = volumes([2, 2, 2]);
    assert_eq!((chapters.visible().len(), chapters.bands().len()), (1, 0));
    assert_eq!(chapters.turn(true), (Step::Moved, None));
    assert!(chapters.current().is_read(), "its last page was turned to");
    assert_eq!(chapters.scroll_by(900.0), (false, None));

    assert_eq!(chapters.turn(true), (Step::Moved, None));
    assert!(chapters.is_past_end() && chapters.visible().is_empty());
    let band = chapters.bands()[0];
    assert_eq!((band.y, band.height), (0.0, 900.0));
    assert_eq!(chapters.turn(true), (Step::Moved, Some(Crossed::Next)));
    assert_eq!(chapters.current().position(), Position::default());
    assert!(!chapters.is_past_end());

    // And back by the same places.
    let back = chapters.turn(false);
    assert_eq!(back, (Step::Moved, Some(Crossed::Previous)));
    assert!(chapters.is_past_end());
    assert_eq!(chapters.turn(false), (Step::Moved, None));
    assert_eq!(chapters.current().position().page, 1);
    chapters.turn(false);
    assert_eq!(chapters.turn(false), (Step::Start, None), "not opened yet");
}

#[test]
fn page_by_page_the_end_of_the_last_book_is_the_end() {
    let mut chapters = volumes([1, 1, 1]);
    for _ in 0..3 {
        chapters.turn(true);
    }
    assert!(chapters.is_past_end());
    assert_eq!(chapters.turn(true), (Step::End, None));
    chapters.go_to(Position::default());
    assert!(!chapters.is_past_end());
}

#[test]
fn steps_through_tall_pages_are_undone_exactly() {
    let mut chapters = volumes([1, 4, 4]);
    chapters.update_all(|reading| {
        reading.set_fit(crate::reader::Fit::Width);
        reading.set_zoom(2.3, (300.0, 0.0));
    });
    let mut stops = Vec::new();
    while !matches!(chapters.stop().chapter, 1) || chapters.current().position().page < 2 {
        stops.push(chapters.stop());
        assert_eq!(chapters.step(true).0, Step::Moved);
    }
    assert!(stops.len() > 20);
    while let Some(stop) = stops.pop() {
        chapters.step(false);
        assert_eq!(chapters.stop(), stop);
    }
}

#[test]
fn page_by_page_the_next_chapter_is_ready_before_the_end() {
    let mut chapters = volumes([3, 4, 3]);
    let around = |chapters: &Chapters, side| -> Vec<usize> {
        let wanted = chapters.wanted().into_iter();
        let of_side = wanted.filter(|(which, _)| *which == side);
        of_side
            .map(|(_, page)| {
                assert!(!page.visible);
                page.page
            })
            .collect()
    };
    assert!(around(&chapters, Which::After).is_empty());
    assert_eq!(around(&chapters, Which::Before)[0], 2);
    chapters.turn(true);
    chapters.turn(true);
    assert_eq!(around(&chapters, Which::After)[0], 0);
    assert!(around(&chapters, Which::Before).is_empty());
}

/// Any mix of moves, sizes that come late and windows that change.
#[test]
fn the_line_at_the_top_stays_through_everything_else() {
    // A generator is enough here, and the same every time.
    let mut seed = 7_u64;
    let mut random = move |most: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % most
    };
    let mut chapters = three([9, 9, 9]);
    for turn in 0..10_000 {
        for side in [Which::Before, Which::After] {
            if chapters.get(side).is_none() {
                chapters.set_neighbour(side, chapter(9));
            }
        }
        // The first page in the window, and the line of it that is at the top.
        let line = |chapters: &Chapters| {
            let seen = chapters.visible();
            let page = seen.iter().find(|(which, _)| *which == Which::Current);
            page.filter(|(_, page)| page.y <= 0.0).map(|(_, page)| {
                let share = f64::from(-page.y) / f64::from(page.height);
                (page.page as f64 + share, 1.0 / f64::from(page.height))
            })
        };
        if turn % 2 == 0 {
            chapters.scroll_by(random(3_000) as f32 - 1_400.0);
            continue;
        }
        let before = line(&chapters);
        match random(4) {
            0 => {
                let side = [Which::Before, Which::Current, Which::After][random(3) as usize];
                let here = chapters.current().position().page;
                let page = random(9) as usize;
                if side == Which::Current && page == here {
                    continue;
                }
                let size = PageSize {
                    width: 600,
                    height: 200 + random(4_000) as u32,
                };
                chapters.update(side, |reading| reading.set_sizes([(page, Some(size))]));
            }
            1 => {
                let (width, height) = (300 + random(900), 300 + random(900));
                chapters.update_all(|reading| {
                    reading.set_view(width as f32, height as f32, 1.0);
                });
            }
            2 => {
                let side = if random(2) == 0 {
                    Which::Before
                } else {
                    Which::After
                };
                chapters.set_neighbour(side, chapter(1 + random(9) as usize));
            }
            _ => {
                let zoom = 0.4 + random(100) as f64 / 90.0;
                chapters.update_all(|reading| reading.set_zoom(zoom, (100.0, 0.0)));
            }
        }
        if let (Some((line_before, pixel)), Some((line_after, other))) = (before, line(&chapters)) {
            let apart = (line_before - line_after).abs();
            assert!(apart <= 1.5 * (pixel + other), "turn {turn}: {apart}");
        }
    }
}

/// The complaint against other readers: 1 or 2 chapters in 20 stay unread.
#[test]
fn chapters_scrolled_at_any_speed_are_read_and_those_jumped_over_are_not() {
    let mut chapters = Chapters::new(chapter(12));
    for _ in 0..50 {
        chapters.set_neighbour(Which::After, chapter(12));
        while chapters.scroll_by(7_777.0).1.is_none() {}
        let left = chapters.get(Which::Before).unwrap();
        assert!(left.is_read() && left.progress() == 1.0);
        assert!(!chapters.current().is_read());
    }
    let end = chapters.current().at_share(1.0);
    chapters.go_to(end);
    chapters.rest();
    assert!(!chapters.current().is_read());
}

/// The reader of a chapter had stopped on its page 3 of 6, or never opened it, and
/// comes back up into it from the next one.
#[test]
fn a_chapter_entered_by_its_end_is_read_only_from_where_the_reading_stopped() {
    let there = Position {
        page: 2,
        offset: 0.5,
    };
    // How far up before going down again, and whether that reads it.
    for (place, up, is_read) in [
        (there, 1_000.0, false),
        (there, 3_300.0, false),
        (there, 3_700.0, true),
        (Position::default(), 5_000.0, false),
        (Position::default(), 6_300.0, true),
    ] {
        let mut chapters = three([6, 2, 1]);
        assert_eq!(chapters.scroll_by(-1.0).1, Some(Crossed::Previous));
        chapters.come_in_by_the_end(place);
        // The top of the window is now at the end of the space under the strip.
        let mut left = up;
        while left > 0.0 {
            chapters.scroll_by(-f32::min(left, 700.0));
            left -= 700.0;
        }
        chapters.rest();
        while chapters.scroll_by(700.0).1.is_none() {}
        let before = chapters.get(Which::Before).unwrap();
        assert_eq!(before.is_read(), is_read, "{place:?}, {up} higher");
        assert_eq!(before.is_seen_from_the_end(), !is_read);
    }

    // Chosen by the reader, a place is one to go on from.
    let mut chapters = three([6, 2, 1]);
    chapters.scroll_by(-1.0);
    chapters.come_in_by_the_end(there);
    chapters.read_from_here();
    chapters.scroll_by(-500.0);
    while chapters.scroll_by(700.0).1.is_none() {}
    assert!(chapters.get(Which::Before).unwrap().is_read());
}
