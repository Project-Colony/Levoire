use super::*;

const VIEW: (f32, f32) = (1_000.0, 800.0);

fn size(width: u32, height: u32) -> Option<PageSize> {
    Some(PageSize { width, height })
}

/// In this window, a strip of pages 400 wide has a column of 600.
fn reading(mode: Mode, sizes: &[(u32, u32)]) -> Reading {
    let mut reading = Reading::new(
        sizes.len(),
        mode,
        Direction::LeftToRight,
        Position::default(),
    );
    reading.set_view(VIEW.0, VIEW.1, 1.0);
    reading.set_sizes(
        sizes
            .iter()
            .enumerate()
            .map(|(page, (width, height))| (page, size(*width, *height))),
    );
    reading
}

fn at(page: usize, offset: f64) -> Position {
    Position { page, offset }
}

fn placed(page: usize, x: f32, y: f32, width: f32, height: f32) -> Placed {
    Placed {
        page,
        x,
        y,
        width,
        height,
    }
}

fn close(left: Position, right: Position) {
    assert_eq!(left.page, right.page);
    assert!(
        (left.offset - right.offset).abs() < 1e-3,
        "{left:?} {right:?}"
    );
}

#[test]
fn a_strip_joins_its_pages() {
    let strip = reading(
        Mode::Strip,
        &[(400, 200), (800, 400), (100, 50), (400, 4_000), (400, 10)],
    );
    assert_eq!(
        strip.visible(),
        [
            placed(0, 200.0, 0.0, 600.0, 300.0),
            placed(1, 200.0, 300.0, 600.0, 300.0),
            placed(2, 425.0, 600.0, 150.0, 75.0),
            placed(3, 200.0, 675.0, 600.0, 6_000.0),
        ],
        "the notice on the third page is not stretched"
    );
}

/// The hairlines seen in other readers come from edges between two pixels.
#[test]
fn joined_pages_share_a_whole_pixel_at_every_width_and_scale() {
    let sizes: Vec<_> = (0..40).map(|page| (400, 151 + page * 7)).collect();
    for scale in [1.0, 1.25, 1.5, 1.6, 2.0] {
        let mut strip = reading(Mode::Strip, &sizes);
        for width in (300..1_500).step_by(41) {
            strip.set_view(width as f32, 555.0, scale);
            strip.go_to(Position::default());
            while strip.scroll_by(123.4) {
                let pages = strip.visible();
                for page in &pages {
                    for edge in [page.x, page.y, page.width, page.height] {
                        let pixels = edge * scale;
                        assert!((pixels - pixels.round()).abs() < 0.01, "{page:?}");
                    }
                }
                for pair in pages.windows(2) {
                    let edge = (pair[0].y + pair[0].height - pair[1].y) * scale;
                    assert!(edge.abs() < 0.01, "a line of {edge} px at {width}");
                }
            }
        }
    }
}

/// A page that changed height by a pixel while moving would shimmer.
#[test]
fn a_page_keeps_its_size_while_the_strip_moves() {
    let mut strip = reading(Mode::Strip, &[(400, 333); 10]);
    strip.set_view(777.0, 500.0, 1.25);
    let heights: Vec<f32> = (0..200)
        .filter_map(|_| {
            strip.scroll_by(1.3);
            let page = strip.visible().into_iter().find(|placed| placed.page == 1);
            page.map(|page| page.height)
        })
        .collect();
    assert!(heights.windows(2).all(|pair| pair[0] == pair[1]));
}

#[test]
fn a_size_that_arrives_late_does_not_move_the_page_being_read() {
    let mut strip = Reading::new(100, Mode::Strip, Direction::LeftToRight, at(50, 0.25));
    strip.set_view(VIEW.0, VIEW.1, 1.0);
    strip.set_sizes([(50, size(400, 600))]);
    let before = strip.visible()[0];

    strip.set_sizes((0..50).map(|page| (page, size(400, 6_000))));
    strip.set_sizes([(51, size(400, 100)), (99, None)]);

    assert_eq!(strip.visible()[0], before);
    assert_eq!(strip.position(), at(50, 0.25));
}

#[test]
fn the_place_survives_the_window_the_zoom_and_the_mode() {
    let mut book = reading(Mode::Strip, &[(400, 2_000); 10]);
    book.go_to(at(4, 0.5));
    book.set_view(300.0, 500.0, 2.0);
    book.set_fit(Fit::Width);
    assert_eq!(book.position(), at(4, 0.5));
    book.set_mode(Mode::Page);
    book.set_mode(Mode::Strip);
    assert_eq!(book.position(), at(4, 0.5));
}

#[test]
fn leaving_the_strip_opens_the_page_in_the_middle_of_the_window() {
    let mut book = reading(Mode::Strip, &[(400, 600); 5]);
    book.go_to(at(1, 0.9));
    book.set_mode(Mode::Page);
    assert_eq!(book.position(), at(2, 0.0));
}

#[test]
fn a_strip_has_a_comfortable_width_and_stays_in_the_window() {
    let width = |view: f32, native: u32, fit| {
        let mut strip = reading(Mode::Strip, &[(native, 1_000); 3]);
        strip.set_view(view, 800.0, 1.0);
        strip.set_fit(fit);
        strip.visible()[0].width
    };
    assert_eq!(width(1_000.0, 800, Fit::Page), 680.0);
    assert_eq!(width(3_840.0, 800, Fit::Page), 1_200.0, "not too blurred");
    assert_eq!(width(600.0, 800, Fit::Page), 480.0);
    assert_eq!(width(200.0, 800, Fit::Page), 200.0);
    assert_eq!(width(3_840.0, 800, Fit::Width), 3_840.0);

    let mut strip = reading(Mode::Strip, &[(800, 1_000); 3]);
    strip.set_zoom(4.0, (0.0, 0.0));
    assert_eq!(strip.visible()[0].width, 1_000.0);
    assert!(strip.zoom() < 1.5, "so that one step back shows");
}

#[test]
fn the_zoom_keeps_the_point_under_the_pointer() {
    for (mode, zooms) in [
        (Mode::Strip, [0.5, 1.4, 0.9]),
        (Mode::Page, [1.5, 3.0, 1.2]),
    ] {
        let mut book = reading(mode, &[(400, 600); 6]);
        if mode == Mode::Page {
            book.set_fit(Fit::Width);
        }
        book.scroll_by(2_500.0);
        let point = |book: &Reading| {
            let pages = book.visible();
            let page = pages.iter().rfind(|page| page.y <= 400.0).unwrap();
            (
                (500.0 - page.x) / page.width,
                (400.0 - page.y) / page.height,
            )
        };
        let before = point(&book);
        for zoom in zooms {
            book.set_zoom(zoom, (500.0, 400.0));
            let after = point(&book);
            assert!((after.0 - before.0).abs() < 0.01, "{mode:?} {zoom}");
            assert!((after.1 - before.1).abs() < 0.01, "{mode:?} {zoom}");
        }
    }
}

#[test]
fn each_mode_keeps_its_own_zoom() {
    let mut book = reading(Mode::Strip, &[(400, 600); 3]);
    book.set_zoom(0.5, (0.0, 0.0));
    book.set_mode(Mode::Page);
    assert_eq!(book.zoom(), 1.0);
    book.set_zoom(3.0, (0.0, 0.0));
    book.next_page();
    assert_eq!(book.zoom(), 3.0, "from one page to the next");
    book.set_mode(Mode::Strip);
    assert_eq!(book.zoom(), 0.5);
}

#[test]
fn a_page_is_shown_whole_or_as_wide_as_the_window() {
    let mut book = reading(Mode::Page, &[(800, 1_600), (1_600, 800)]);
    assert_eq!(book.visible(), [placed(0, 300.0, 0.0, 400.0, 800.0)]);
    book.set_fit(Fit::Width);
    assert_eq!(book.visible(), [placed(0, 0.0, 0.0, 1_000.0, 2_000.0)]);
    book.next_page();
    assert_eq!(book.visible(), [placed(1, 0.0, 150.0, 1_000.0, 500.0)]);
}

#[test]
fn the_space_bar_goes_through_a_tall_page_and_back() {
    let mut book = reading(Mode::Page, &[(1_000, 1_500), (1_000, 1_500)]);
    book.set_fit(Fit::Width);

    assert_eq!(book.step(true), Step::Moved);
    assert_eq!(book.position().page, 0);
    assert_eq!(book.step(true), Step::Moved);
    assert_eq!(book.position(), at(1, 0.0));
    assert_eq!(book.step(true), Step::Moved);
    assert_eq!(book.progress(), 1.0);
    assert_eq!(book.step(true), Step::End);

    while book.position().page == 1 {
        assert_eq!(book.step(false), Step::Moved);
    }
    assert_eq!(book.visible()[0].y, -700.0, "the bottom of the page before");
    assert_eq!(book.step(false), Step::Moved);
    assert_eq!(book.step(false), Step::Start);
    assert_eq!(book.position(), at(0, 0.0));
}

#[test]
fn a_zoomed_page_is_crossed_in_the_reading_direction() {
    let mut book = reading(Mode::Page, &[(1_000, 800), (1_000, 800), (1_000, 800)]);
    book.set_direction(Direction::RightToLeft);
    book.set_zoom(2.0, (500.0, 400.0));
    book.next_page();
    let corner = |book: &Reading| (book.visible()[0].x, book.visible()[0].y);
    assert_eq!(corner(&book), (-1_000.0, 0.0), "the top right one");

    let mut corners = Vec::new();
    while book.position().page == 1 {
        book.step(true);
        corners.push(corner(&book));
    }
    assert_eq!(
        corners,
        [
            (-120.0, 0.0),
            (0.0, 0.0),
            (-1_000.0, -704.0),
            (-120.0, -704.0),
            (0.0, -704.0),
            (-1_000.0, -800.0),
            (-120.0, -800.0),
            (0.0, -800.0),
            (-1_000.0, 0.0),
        ]
    );
    book.previous_page();
    assert_eq!(corner(&book), (0.0, -800.0), "where the reading stopped");
}

#[test]
fn a_book_is_read_by_reading_it_and_not_by_opening_or_jumping() {
    let end = at(1, 1.0);
    let mut strip = Reading::new(2, Mode::Strip, Direction::LeftToRight, end);
    strip.set_view(VIEW.0, VIEW.1, 1.0);
    strip.scroll_by(10.0);
    assert!(strip.progress() < 1.0, "a size to come can push the end");
    strip.set_sizes([(0, size(400, 600)), (1, None)]);
    assert!(!strip.is_read(), "only opened there");
    assert_eq!(strip.current_pages(), (1, 1));
    strip.scroll_by(10.0);
    assert_eq!(strip.progress(), 1.0);

    let mut strip = reading(Mode::Strip, &[(400, 2_000); 4]);
    strip.go_to(at(3, 1.0));
    assert!(strip.is_at_end() && !strip.is_read());
    strip.rest();
    assert!(!strip.is_read(), "a jump is not reading");
    strip.go_to(at(0, 0.0));
    while strip.scroll_by(5_000.0) {}
    assert!(strip.is_read(), "however fast");
    // Back up at once, before anything is saved.
    strip.scroll_by(-100.0);
    assert!(strip.is_read() && strip.progress() == 1.0);
    strip.scroll_by(-3_000.0);
    assert!(strip.is_read() && strip.progress() < 1.0);
}

#[test]
fn a_chapter_shorter_than_the_window_is_read_after_a_rest() {
    let mut strip = reading(Mode::Strip, &[(400, 200)]);
    assert_eq!(strip.visible()[0].y, 250.0, "in the middle");
    assert!(strip.is_at_end() && !strip.is_read());
    strip.rest();
    assert_eq!(strip.progress(), 1.0);
    assert!(!strip.scroll_by(-50.0) && !strip.scroll_by(50.0));
}

#[test]
fn the_line_leads_to_the_place_it_shows() {
    let strip = reading(Mode::Strip, &[(400, 3_000), (400, 300), (400, 900)]);
    for share in [0.0, 0.5, 1.0] {
        let place = strip.at_share(share);
        assert!((strip.share_of(place) - share).abs() < 1e-9);
    }
    // Page by page, each one has a part of the line.
    let book = reading(Mode::Page, &[(400, 600); 4]);
    for (share, page) in [(0.0, 0), (0.24, 0), (0.26, 1), (0.9, 3), (1.0, 3)] {
        assert_eq!(book.at_share(share), at(page, 0.0));
    }
    assert_eq!(book.share_of(at(1, 0.0)), 0.375, "its middle");
    for book in [&strip, &book] {
        assert_eq!(book.at_share(-3.0), at(0, 0.0));
    }
    let short = reading(Mode::Strip, &[(400, 100)]);
    assert_eq!(short.at_share(1.0), at(0, 0.0));
}

#[test]
fn only_the_pages_near_the_window_are_wanted_and_the_visible_ones_first() {
    let mut strip = reading(Mode::Strip, &[(600, 700); 1_000]);
    // The column is 680 wide, so a page is 793 high.
    strip.go_to(at(500, 0.5));
    let wanted = strip.wanted();
    let pages: Vec<usize> = wanted.iter().map(|wanted| wanted.page).collect();
    assert_eq!(pages, [500, 501, 502, 503, 504, 499]);
    assert_eq!(wanted.iter().filter(|page| page.visible).count(), 2);
    assert_eq!(strip.screens_left().round(), 494.0);

    let mut book = reading(Mode::Page, &[(600, 700); 10]);
    book.set_view(600.0, 700.0, 2.0);
    let first = book.wanted()[0];
    assert_eq!((first.width, first.height), (1_200, 1_400), "real pixels");
    for (page, expected) in [(0, vec![0, 1, 2]), (5, vec![5, 6, 7, 4]), (9, vec![9, 8])] {
        book.go_to(at(page, 0.0));
        let pages: Vec<usize> = book.wanted().iter().map(|wanted| wanted.page).collect();
        assert_eq!(pages, expected);
    }
}

#[test]
fn a_saved_place_that_makes_no_sense_is_brought_back_in_the_book() {
    let mut book = reading(Mode::Strip, &[(400, 700); 3]);
    for (position, expected) in [
        (at(99, 0.5), at(2, 0.5)),
        (at(1, f64::NAN), at(1, 0.0)),
        (at(1, -4.0), at(1, 0.0)),
    ] {
        book.go_to(position);
        assert_eq!(book.position(), expected);
    }
    let empty = Reading::new(0, Mode::Page, Direction::LeftToRight, at(3, 0.0));
    assert_eq!(empty.page_count(), 1);
}

/// Ten thousand very long pages: 180 million pixels.
#[test]
fn the_end_of_a_huge_strip_is_still_placed_to_the_pixel() {
    let mut strip = reading(Mode::Strip, &[(400, 12_000); 10_000]);
    strip.go_to(at(9_999, 0.5));
    let before = strip.visible()[0].y;
    strip.scroll_by(1.0);
    assert_eq!(strip.visible()[0].y, before - 1.0);
    close(strip.position(), at(9_999, 9_001.0 / 18_000.0));
}

fn band(start: f32, end: f32, rows: u32, colour: u8) -> Band {
    Band {
        start,
        end,
        rows,
        colour: [colour; 3],
    }
}

/// Where a step down from `top` stops, in a window 800 high.
fn step_down(strip: &Reading, top: f64) -> Option<f64> {
    let (target, found) = strip.step_from(top, true);
    found.then_some(target.round())
}

#[test]
fn a_step_stops_where_a_drawing_starts() {
    let mut strip = reading(Mode::Strip, &[(400, 2_000); 3]);
    // A page is 3 000 high: this space is from 600 to 660.
    let bands = [band(0.0, 0.01, 20, 255), band(0.2, 0.22, 40, 255)];
    strip.set_drawing(0, &bands, Margins::default());
    assert_eq!(step_down(&strip, 0.0), Some(652.0), "8 pixels above it");
    assert_eq!(strip.step_from(652.0, true), (1_356.0, false), "88 %");
    // Back from a line that no step has reached.
    let (target, found) = strip.step_from(1_300.0, false);
    assert!(found && target.round() == 652.0);
    assert_eq!(strip.step_from(2_500.0, false), (1_796.0, false));
}

/// Nothing can be skipped, even by a space higher than the window.
#[test]
fn a_step_never_goes_past_what_was_on_the_screen() {
    let mut strip = reading(Mode::Strip, &[(400, 2_000); 3]);
    strip.set_drawing(0, &[band(0.1, 0.9, 1_600, 0)], Margins::default());
    assert_eq!(step_down(&strip, 0.0), Some(800.0));
}

#[test]
fn a_space_can_go_on_from_a_page_to_the_next() {
    let mut strip = reading(Mode::Strip, &[(400, 400); 9]);
    // A page is 600 high. Seven rows and six make a space; alone, neither does.
    strip.set_drawing(0, &[band(0.98, 1.0, 7, 255)], Margins::default());
    assert_eq!(step_down(&strip, 0.0), None);
    strip.set_drawing(1, &[band(0.0, 0.015, 6, 250)], Margins::default());
    assert_eq!(step_down(&strip, 0.0), Some(601.0));
    strip.set_drawing(1, &[band(0.0, 0.015, 6, 90)], Margins::default());
    assert_eq!(step_down(&strip, 0.0), None, "another colour");
    strip.set_drawing(1, &[band(0.01, 0.025, 6, 255)], Margins::default());
    assert_eq!(step_down(&strip, 0.0), None, "a drawing between them");

    // A page that is skipped does not cut it, and one that is empty joins it.
    strip.set_drawing(1, &[], Margins::default());
    strip.set_drawing(2, &[band(0.0, 0.015, 6, 255)], Margins::default());
    strip.set_skipped(&[1]);
    assert_eq!(step_down(&strip, 0.0), Some(619.0));
}

#[test]
fn two_pages_are_side_by_side_and_have_one_height() {
    let sizes = [(400, 600), (400, 600), (500, 600), (900, 600), (400, 600)];
    let mut book = reading(Mode::Page, &sizes);
    book.set_pairs(Pairs::Together);
    assert!(book.has_pairs());
    assert_eq!(book.visible().len(), 1, "the cover");
    book.next_page();
    // 800 high would be 1 200 wide.
    assert_eq!(
        book.visible(),
        [
            placed(1, 0.0, 67.0, 444.0, 667.0),
            placed(2, 444.0, 67.0, 556.0, 667.0)
        ]
    );
    assert_eq!(book.current_pages(), (1, 2));
    book.set_direction(Direction::RightToLeft);
    let order: Vec<(usize, f32)> = book
        .visible()
        .iter()
        .map(|page| (page.page, page.x))
        .collect();
    assert_eq!(order, [(1, 556.0), (2, 0.0)]);

    book.next_page();
    assert_eq!(book.current_pages(), (3, 3), "a wide one is alone");
    book.next_page();
    assert!(book.is_read() && book.progress() == 1.0);
    // The same pairs on the way back.
    book.previous_page();
    book.previous_page();
    assert_eq!(book.current_pages(), (1, 2));

    book.set_pairs(Pairs::Shifted);
    assert_eq!(book.current_pages(), (0, 1), "the page stays on the screen");
    book.set_view(500.0, 800.0, 1.0);
    assert_eq!(book.visible().len(), 1, "too narrow for two");
    assert!(!book.has_pairs());
}

#[test]
fn a_bookmark_on_the_second_page_opens_both() {
    let mut book = reading(Mode::Page, &[(400, 600); 9]);
    book.set_pairs(Pairs::Together);
    book.go_to(at(4, 0.0));
    assert_eq!(book.position(), at(3, 0.0));
    book.set_pairs(Pairs::Apart);
    assert_eq!(book.current_pages(), (3, 3));
}

#[test]
fn the_margins_of_a_page_are_cut_and_those_of_a_strip_stay() {
    let mut book = reading(Mode::Page, &[(800, 1_000); 3]);
    let margins = Margins {
        left: 0.1,
        top: 0.05,
        right: 0.1,
        bottom: 0.15,
    };
    book.set_drawing(0, &[], margins);
    book.cut_margins(true);
    // What is left is 640 by 800.
    assert_eq!(book.visible(), [placed(0, 180.0, 0.0, 640.0, 800.0)]);
    let wanted = book.wanted()[0];
    assert_eq!((wanted.width, wanted.height), (800, 1_000), "all of it");
    assert_eq!(wanted.window, (50, 850));
    book.next_page();
    assert_eq!(book.visible()[0].width, 640.0, "another page has none");
    book.previous_page();
    book.set_mode(Mode::Strip);
    assert_eq!(book.visible()[0].height, 850.0);
}

#[test]
fn a_skipped_page_leaves_a_line_in_a_strip_and_nothing_between_two_pages() {
    let mut strip = reading(Mode::Strip, &[(400, 400); 9]);
    strip.go_to(at(2, 0.5));
    let line = strip.visible()[0].y;
    strip.set_skipped(&[1, 3, 99]);
    assert_eq!(strip.visible()[0].y, line, "what is read does not move");

    let mut strip = reading(Mode::Strip, &[(400, 400); 4]);
    strip.set_skipped(&[1, 3]);
    let heights: Vec<f32> = strip.visible().iter().map(|page| page.height).collect();
    assert_eq!(heights, [600.0, 18.0, 600.0]);
    assert!(strip.wanted().iter().all(|page| page.page != 1));
    // The end is that of the last page that shows.
    strip.scroll_by(600.0);
    assert!(strip.is_read());

    let mut book = reading(Mode::Page, &[(400, 400); 4]);
    book.set_skipped(&[1, 3]);
    book.next_page();
    assert_eq!(book.current_pages(), (2, 2));
    assert_eq!(book.skipped_around(), (Some(1), Some(3)));
    assert!(book.is_read());
    assert_eq!(book.next_page(), Step::End);
    book.go_to(at(1, 0.0));
    assert_eq!(
        book.current_pages(),
        (2, 2),
        "there is nothing to see there"
    );
    book.set_skipped(&[0, 1, 2, 3]);
    assert!(!book.is_skipped(0), "a book always shows something");
}

#[test]
fn a_look_at_a_detail_keeps_it_under_the_pointer() {
    for (mode, x) in [
        (Mode::Strip, 420.0),
        (Mode::Page, 420.0),
        (Mode::Page, 700.0),
    ] {
        let mut book = reading(mode, &[(400, 600); 6]);
        book.scroll_by(300.0);
        let anchor = book.anchor();
        let before = book.visible()[0];
        let across = (x - before.x) / before.width;
        let down = (333.0 - before.y) / before.height;
        for times in [2.0, 3.5] {
            book.return_to(anchor);
            book.magnify(times, (x, 333.0));
            let pages = book.visible();
            let page = pages.iter().find(|page| page.page == before.page).unwrap();
            assert!((page.width / before.width - times as f32).abs() < 0.02);
            let is_near = |left: f32, right: f32| (left - right).abs() < 0.01;
            assert!(is_near((x - page.x) / page.width, across), "{mode:?} {x}");
            assert!(is_near((333.0 - page.y) / page.height, down), "{mode:?}");
        }
    }
}
