//! How the books are named and described in the window.

use crate::archive::PDF_EXTENSION;
use crate::i18n::{t, t_with};
use crate::library::{Book, Kind, Library, Moment, Presence, Series};
use colony_ui::Typography;
use colony_ui::fonts::is_dyslexia_font;
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{self, Paragraph as _};
use iced::{Font, Pixels, Size};
use std::io;

/// For a cover: "Ch. 12", "Vol. 3", or the title of a book without a number.
pub fn short_name(book: &Book) -> String {
    match &book.number {
        Some(number) => {
            let key = match number.kind {
                Kind::Chapter => "short_chapter",
                Kind::Volume => "short_volume",
                Kind::Unknown => "short_number",
            };
            t_with(key, &[("number", &number.value)])
        }
        None => book.title.clone(),
    }
}

/// For a sentence: "Chapter 12".
pub fn name(book: &Book) -> String {
    match &book.number {
        Some(number) => {
            let key = match number.kind {
                Kind::Chapter => "name_chapter",
                Kind::Volume => "name_volume",
                Kind::Unknown => "short_number",
            };
            t_with(key, &[("number", &number.value)])
        }
        None => book.title.clone(),
    }
}

/// With the series it is from: "Series A, chapter 12".
pub fn full_name(series: Option<&Series>, book: &Book) -> String {
    match (series, &book.number) {
        (Some(series), Some(_)) if !series.is_alone() => t_with(
            "name_in_series",
            &[
                ("series", &series.name),
                ("book", &lowercase_first(&name(book))),
            ],
        ),
        _ => book.title.clone(),
    }
}

/// "Series A, chapters 1 to 60", for chapters bound together.
pub fn volume_name(series: &Series, first: &Book, last: &Book) -> String {
    let (Some(from), Some(to)) = (&first.number, &last.number) else {
        return series.name.clone();
    };
    let key = match (from.kind, to.kind) {
        (Kind::Chapter, Kind::Chapter) => "bound_chapters",
        (Kind::Volume, Kind::Volume) => "bound_volumes",
        _ => "bound_books",
    };
    let vars = [
        ("series", series.name.as_str()),
        ("first", &from.value),
        ("last", &to.value),
    ];
    t_with(key, &vars)
}

/// How many of these books are read.
pub fn count_read(books: &[Book]) -> String {
    match books.iter().filter(|book| book.progress.finished).count() {
        0 => t("state_unread_all").to_string(),
        read if read == books.len() => t("state_read_all").to_string(),
        read => counted("count_read", read),
    }
}

/// What else there is to know of books bound together: "6 new, 15 files gone".
/// `absent` is how many numbers are not there. `None` when all is well.
pub fn volume_facts(books: &[Book], absent: usize) -> Option<String> {
    let count = |is_so: fn(&Book) -> bool| books.iter().filter(|book| is_so(book)).count();
    let facts: Vec<String> = [
        ("volume_new", count(|book| book.is_new)),
        ("volume_begun", count(|book| book.progress.is_under_way())),
        ("volume_marked", count(|book| book.is_marked)),
        (
            "volume_gone",
            count(|book| book.presence == Presence::Missing),
        ),
        ("volume_absent", absent),
        ("volume_damaged", count(Book::is_damaged)),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .map(|(key, count)| counted(key, count))
    .collect();
    (!facts.is_empty()).then(|| facts.join(", "))
}

/// A sentence between quotes, unless it has its own.
pub fn quoted(words: &str) -> String {
    if words.starts_with(['«', '“', '"', '„', '「', '『']) {
        words.to_string()
    } else {
        t_with("novel_quote", &[("words", words)])
    }
}

/// A page of a paperback has around so many letters.
pub const LETTERS_OF_A_PAGE: u64 = 1_800;

/// "about 320 printed pages", for the length of a novel.
pub fn length(letters: u64) -> String {
    let pages = letters.div_ceil(LETTERS_OF_A_PAGE).max(1);
    // Nobody counts them one by one.
    let pages = if pages > 50 {
        (pages + 5) / 10 * 10
    } else {
        pages
    };
    counted("count_printed_pages", pages as usize)
}

/// For a damaged file that lost some of its pages, with how many are left.
pub fn damage(pages: usize) -> String {
    counted("book_partial", pages)
}

/// "yesterday at 21:04", for the middle of a sentence.
pub fn moment(moment: &Moment) -> String {
    let time = ("time", moment.time.as_str());
    match moment.days_ago {
        0 => t_with("moment_today", &[time]),
        1 => t_with("moment_yesterday", &[time]),
        _ => t_with("moment_day", &[time, ("day", &day(&moment.day))]),
    }
}

/// A day written as "2026-12-22", the way people write it.
pub fn day(day: &str) -> String {
    let mut parts = day.splitn(3, '-');
    let year = parts.next().unwrap_or_default();
    let month: Option<usize> = parts.next().and_then(|month| month.parse().ok());
    let number = parts.next().unwrap_or_default().trim_start_matches('0');
    let mut months = t("months").split(' ');
    match month.and_then(|month| months.nth(month.checked_sub(1)?)) {
        Some(month) => t_with("date", &[("day", number), ("month", month), ("year", year)]),
        None => day.to_string(),
    }
}

/// For the middle of a sentence.
pub fn lowercase_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

/// "80 chapters", for a series.
pub fn count(series: &Series) -> String {
    count_as(series, series.books.len())
}

/// So many of the books of a series: "59 chapters".
pub fn count_as(series: &Series, count: usize) -> String {
    let all = |kind| {
        let mut numbers = series.books.iter().map(|book| &book.number);
        numbers.all(|number| number.as_ref().is_some_and(|number| number.kind == kind))
    };
    let key = if all(Kind::Chapter) {
        "count_chapters"
    } else if all(Kind::Volume) {
        "count_volumes"
    } else {
        "count_books"
    };
    counted(key, count)
}

/// A string that has another form for one. Its key then ends with `_one`.
pub fn counted(key: &str, count: usize) -> String {
    let value = [("count", count.to_string())];
    let [(name, value)] = &value;
    if count == 1 {
        t_with(&format!("{key}_one"), &[(name, value)])
    } else {
        t_with(key, &[(name, value)])
    }
}

/// Why the system refused something, in the active language when it is one of
/// the usual reasons.
pub fn reason(error: &io::Error) -> String {
    use io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem, StorageFull};
    match error.kind() {
        StorageFull => t("reason_disk_full").to_string(),
        PermissionDenied | ReadOnlyFilesystem => t("reason_refused").to_string(),
        _ => error.to_string(),
    }
}

/// How far the reader is, or why the book cannot be read.
pub fn state(book: &Book) -> String {
    match (book.presence, &book.problem) {
        (Presence::Away, _) => return t("state_away").to_string(),
        (Presence::Missing, _) => return t("state_missing").to_string(),
        (Presence::Here, Some(_)) if book.is_locked() => {
            if !book.progress.is_under_way() {
                return t("state_locked").to_string();
            }
        }
        (Presence::Here, Some(problem)) => return problem.message(),
        (Presence::Here, None) => {}
    }
    let progress = &book.progress;
    if progress.is_under_way() && book.is_partial {
        // Of how many pages is not known.
        return t("state_begun").to_string();
    }
    if progress.is_under_way() {
        return t_with("state_reading", &[("percent", &percent(progress.share))]);
    }
    match &book.finished_on {
        Some(end) if progress.finished => t_with("state_read_on", &[("day", &day(end))]),
        _ if progress.finished => t("state_read").to_string(),
        _ if book.is_new => t("state_new").to_string(),
        _ => t("state_unread").to_string(),
    }
}

pub fn percent(share: f64) -> String {
    format!("{:.0}", (share * 100.0).clamp(0.0, 100.0))
}

/// The sizes and fonts the user wants, to read once per frame.
pub fn typography() -> Typography {
    let mut typo = Typography::current();
    // OpenDyslexic has no bold, and iced then takes another font.
    if is_dyslexia_font() {
        typo.medium = typo.regular;
        typo.bold = typo.regular;
    }
    typo
}

pub fn width(content: &str, size: f32, font: Font) -> f32 {
    paragraph(content, size, font, Size::INFINITE).min_width()
}

fn paragraph(content: &str, size: f32, font: Font, bounds: Size) -> Paragraph {
    Paragraph::with_text(text::Text {
        content,
        bounds,
        size: Pixels(size),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Left,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: if bounds == Size::INFINITE {
            text::Wrapping::None
        } else {
            text::Wrapping::WordOrGlyph
        },
    })
}

/// `content` on one line, cut with "…" when it is wider than `room`.
pub fn fitted(content: &str, size: f32, font: Font, room: f32) -> String {
    if width(content, size, font) <= room {
        return content.to_string();
    }
    let letters: Vec<char> = content.chars().collect();
    let cut = |count: usize| {
        let mut cut: String = letters[..count].iter().collect();
        cut.truncate(cut.trim_end().len());
        cut.push('…');
        cut
    };
    let (mut fits, mut too_long) = (0, letters.len());
    while too_long - fits > 1 {
        let middle = usize::midpoint(fits, too_long);
        if width(&cut(middle), size, font) <= room {
            fits = middle;
        } else {
            too_long = middle;
        }
    }
    if fits == 0 { String::new() } else { cut(fits) }
}

/// `content` cut into lines no wider than `room`, between words when it can be.
/// The last of `most` lines ends with "…" when there was more.
pub fn lines(content: &str, size: f32, font: Font, room: f32, most: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = content.trim();
    while !rest.is_empty() {
        if lines.len() + 1 == most || width(rest, size, font) <= room {
            lines.push(fitted(rest, size, font, room));
            break;
        }
        let ends: Vec<usize> = rest
            .char_indices()
            .map(|(start, letter)| start + letter.len_utf8())
            .collect();
        let fitting = ends.partition_point(|end| width(&rest[..*end], size, font) <= room);
        let end = ends[fitting.saturating_sub(1)];
        let is_between_words = rest[end..].starts_with(' ');
        let cut = match rest[..end].rfind(' ') {
            Some(space) if !is_between_words => space,
            _ => end,
        };
        lines.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start();
    }
    lines
}

/// The size that `content` takes when it goes to the next line at `room`.
pub fn size_in(content: &str, size: f32, font: Font, room: f32) -> Size {
    paragraph(content, size, font, Size::new(room, 10_000.0)).min_bounds()
}

/// The folders and files that the system does not let Levoire read, a line for
/// each reason.
pub fn troubles(library: &Library) -> Vec<String> {
    let away = library.folders.iter().filter(|folder| !folder.available);
    let mut lines: Vec<String> = away
        .map(|folder| {
            let name = folder.path.file_name().unwrap_or(folder.path.as_os_str());
            t_with("folder_away", &[("folder", &name.to_string_lossy())])
        })
        .collect();
    if !library.unreadable.is_empty() {
        lines.push(counted("unreadable_places", library.unreadable.len()));
    }
    lines
}

/// How many files of the library are in a format that Levoire does not read.
pub fn other_formats(library: &Library) -> Option<String> {
    let others: usize = library.others.values().sum();
    let names: Vec<String> = library
        .others
        .keys()
        .map(|name| name.to_uppercase())
        .collect();
    let words = || {
        let words = counted("other_formats", others).replace("{formats}", &names.join(", "));
        if library.others.contains_key(PDF_EXTENSION) {
            format!("{words} {}", t("other_formats_pdf"))
        } else {
            words
        }
    };
    (others > 0).then(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_where_it_fits() {
        let font = colony_ui::ui_font();
        let name = "The very long story of a name";
        assert_eq!(fitted(name, 12.0, font, 10_000.0), name);

        let room = width("The very long", 12.0, font);
        let short = fitted(name, 12.0, font, room);
        assert!(short.ends_with('…') && name.starts_with(short.trim_end_matches('…')));
        assert!(width(&short, 12.0, font) <= room);
        assert_eq!(fitted(name, 12.0, font, 1.0), "");
    }

    #[test]
    fn a_long_name_goes_on_the_next_line() {
        let font = colony_ui::ui_font();
        let room = width("The very long", 12.0, font);
        let lines = |content, most| lines(content, 12.0, font, room, most);
        assert_eq!(
            lines("The very long story of a name", 9),
            ["The very long", "story of a", "name"]
        );
        let two = lines("The very long story of a name", 2);
        assert!(two.len() == 2 && two[1].ends_with('…'), "{two:?}");
        assert_eq!(lines("Donaudampfschiff", 2).concat(), "Donaudampfschiff");
        assert!(lines("  ", 2).is_empty());
    }

    #[test]
    fn a_moment_is_said_as_people_say_it() {
        let said = |days_ago| {
            moment(&Moment {
                day: "2026-08-03".into(),
                time: "21:04".into(),
                days_ago,
            })
        };
        assert_ne!(said(0), said(1));
        assert!(said(0).contains("21:04") && !said(0).contains("2026"));
        let day = said(9);
        assert!(day.contains('3') && !day.contains("03"), "{day}");
        assert!(day.contains("2026") && day.contains("21:04"), "{day}");
        assert_eq!(super::day("someday"), "someday");
        for locale in [crate::i18n::Locale::En, crate::i18n::Locale::Fr] {
            assert_eq!(crate::i18n::t_in(locale, "months").split(' ').count(), 12);
        }
    }

    #[test]
    fn every_counted_string_has_its_two_forms() {
        for key in [
            "count_chapters",
            "count_volumes",
            "count_books",
            "marked_read",
            "marked_unread",
            "forgotten",
            "other_formats",
            "unreadable_places",
            "copies_of_file",
            "found_new",
            "found_gone",
            "volume_new",
            "volume_begun",
            "volume_marked",
            "volume_gone",
            "volume_absent",
            "volume_damaged",
            "book_partial",
            "action_forget_series",
            "copy_books",
            "copy_series",
            "copy_read",
        ] {
            assert_ne!(counted(key, 1), format!("{key}_one"));
            assert!(counted(key, 80).contains("80"), "{key}");
        }
    }
}
