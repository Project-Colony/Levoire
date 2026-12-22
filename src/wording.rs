//! How the books are named and described in the window.

use crate::i18n::{t, t_with};
use crate::library::{Book, Kind, Library, Presence, Series};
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

/// For the middle of a sentence.
pub fn lowercase_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

/// "80 chapters", for a series.
pub fn count(series: &Series) -> String {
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
    counted(key, series.books.len())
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
        (Presence::Here, Some(problem)) => return problem.message(),
        (Presence::Here, None) => {}
    }
    let progress = &book.progress;
    if progress.is_under_way() {
        return t_with("state_reading", &[("percent", &percent(progress.share))]);
    }
    t(if progress.finished {
        "state_read"
    } else {
        "state_unread"
    })
    .to_string()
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
    (others > 0).then(|| counted("other_formats", others).replace("{formats}", &names.join(", ")))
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
            "action_all_before",
            "found_new",
        ] {
            assert_ne!(counted(key, 1), format!("{key}_one"));
            assert!(counted(key, 80).contains("80"), "{key}");
        }
    }
}
