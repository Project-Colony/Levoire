//! What was read in a file: its facts, the table of its pages, and where the
//! places kept in it are once it has changed.

use super::codes::problem_code;
use super::{Store, follow_twin};
use crate::archive::{self, BookError, PageKey};
use crate::library::BookId;
use crate::library::examine::Examined;
use crate::picture::PageSize;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

/// The size in bytes of a page, and its dimensions once they were read.
pub type KnownPage = (u64, Option<PageSize>);

impl Store {
    /// Records what was read in a file, unless the file changed meanwhile. The
    /// places in it go to where their page is now.
    pub fn set_facts(
        &mut self,
        id: BookId,
        fingerprint: u32,
        examined: &Result<Examined, BookError>,
    ) -> rusqlite::Result<()> {
        let problem = examined.as_ref().err().map(problem_code);
        let examined = examined.as_ref().ok();
        let facts = examined.map(|examined| &examined.facts);
        let colour = facts
            .and_then(|facts| facts.colour)
            .map(|[red, green, blue]| u32::from_be_bytes([0, red, green, blue]));

        let change = self.db.transaction()?;
        let written = change
            .prepare_cached(
                "UPDATE books SET pages = ?3, problem = ?4, title = ?5, number = ?6, volume = ?7,
                    cover = ?8, colour = ?9, pages_key = coalesce(?10, pages_key)
                    WHERE id = ?1 AND fingerprint = ?2",
            )?
            .execute(params![
                id.0,
                fingerprint,
                facts.map_or(0, |facts| facts.pages),
                problem,
                facts.and_then(|facts| facts.title.as_deref()),
                facts.and_then(|facts| facts.number.as_deref()),
                facts.and_then(|facts| facts.volume.as_deref()),
                facts.is_some_and(|facts| facts.cover),
                colour,
                examined.map(|examined| archive::pages_key(&examined.pages)),
            ])?;
        if written > 0
            && let Some(examined) = examined
        {
            replace_pages(&change, id, &examined.pages)?;
            follow_twin(&change, id)?;
        }
        change.commit()
    }

    /// What is known of each page, to lay a book out without reading them.
    pub fn known_pages(&self, id: BookId) -> rusqlite::Result<Vec<KnownPage>> {
        self.db
            .prepare_cached("SELECT size, width, height FROM pages WHERE book = ?1 ORDER BY page")?
            .query_map([id.0], |row| {
                let size = |width, height| PageSize { width, height };
                let (width, height): (Option<u32>, Option<u32>) = (row.get(1)?, row.get(2)?);
                Ok((row.get(0)?, width.zip(height).map(|(w, h)| size(w, h))))
            })?
            .collect()
    }

    /// Keeps the dimensions of pages that were read, each with its number and
    /// its size in bytes.
    pub fn keep_sizes(
        &mut self,
        id: BookId,
        sizes: &[(usize, u64, PageSize)],
    ) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        for (page, bytes, size) in sizes {
            change
                .prepare_cached(
                    "UPDATE pages SET width = ?4, height = ?5
                        WHERE book = ?1 AND page = ?2 AND size = ?3",
                )?
                .execute(params![id.0, page, bytes, size.width, size.height])?;
        }
        change.commit()
    }
}

/// What finds a page again: its checksum, or its name in a folder of pictures.
#[derive(PartialEq, Eq, Hash)]
struct Mark<'a>(Option<u32>, Option<&'a str>, u64);

impl<'a> From<&'a PageKey> for Mark<'a> {
    fn from(page: &'a PageKey) -> Self {
        let name = page.checksum.is_none().then_some(page.name.as_str());
        Self(page.checksum, name, page.size)
    }
}

/// Writes the table of the pages of a file, and moves the places in it when it
/// was another one before.
fn replace_pages(db: &Connection, id: BookId, pages: &[PageKey]) -> rusqlite::Result<()> {
    let before = db
        .prepare_cached(
            "SELECT name, checksum, size, width, height FROM pages WHERE book = ?1 ORDER BY page",
        )?
        .query_map([id.0], |row| {
            let page = PageKey {
                name: row.get(0)?,
                checksum: row.get(1)?,
                size: row.get(2)?,
            };
            Ok((page, (row.get(3)?, row.get(4)?)))
        })?
        .collect::<rusqlite::Result<Vec<(PageKey, (Option<u32>, Option<u32>))>>>()?;
    let sizes: HashMap<Mark, _> = before
        .iter()
        .map(|(page, size)| (Mark::from(page), *size))
        .collect();

    db.execute("DELETE FROM pages WHERE book = ?1", [id.0])?;
    let mut insert = db.prepare_cached(
        "INSERT INTO pages (book, page, name, checksum, size, width, height)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (number, page) in pages.iter().enumerate() {
        let (width, height) = sizes.get(&Mark::from(page)).copied().unwrap_or_default();
        insert.execute(params![
            id.0,
            number,
            page.name,
            page.checksum,
            page.size,
            width,
            height
        ])?;
    }

    let before: Vec<PageKey> = before.into_iter().map(|(page, _)| page).collect();
    move_places(db, id, &before, pages)
}

fn move_places(
    db: &Connection,
    id: BookId,
    before: &[PageKey],
    pages: &[PageKey],
) -> rusqlite::Result<()> {
    type Kept = (usize, Option<u32>, Option<u64>);
    let find = |(page, checksum, size): Kept| {
        // What version 0.1.0 saved has no size, and no table to look in.
        let kept = before
            .get(page)
            .filter(|before| checksum.is_none() || before.checksum == checksum);
        new_place(kept, (checksum, size), page, pages)
    };
    let kept = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?));

    let place: Option<Kept> = db
        .prepare_cached(
            "SELECT page, page_checksum, page_size FROM books WHERE id = ?1 AND opened IS NOT NULL",
        )?
        .query_row([id.0], kept)
        .optional()?;
    if let Some(place) = place
        && let page = find(place)
        && page != place.0
    {
        db.prepare_cached(
            "UPDATE books SET page = ?2, moved_from = coalesce(moved_from, ?3) WHERE id = ?1",
        )?
        .execute(params![id.0, page, place.0])?;
    }
    let bookmarks = db
        .prepare_cached("SELECT page, page_checksum, page_size, id FROM bookmarks WHERE book = ?1")?
        .query_map([id.0], |row| Ok((kept(row)?, row.get(3)?)))?
        .collect::<rusqlite::Result<Vec<(Kept, i64)>>>()?;
    for (place, bookmark) in bookmarks {
        db.prepare_cached("UPDATE bookmarks SET page = ?2 WHERE id = ?1")?
            .execute(params![bookmark, find(place)])?;
    }
    Ok(())
}

/// Where a page is in the new version of a book: the one with the same contents,
/// with the same name when there are several, and the nearest one then. One that
/// is gone leaves its number, or the last page of a book that became shorter.
fn new_place(
    before: Option<&PageKey>,
    (checksum, size): (Option<u32>, Option<u64>),
    number: usize,
    pages: &[PageKey],
) -> usize {
    let is_same = |page: &PageKey| match (before, checksum) {
        (Some(before), _) => Mark::from(before) == Mark::from(page),
        (None, Some(checksum)) => {
            page.checksum == Some(checksum) && size.is_none_or(|size| size == page.size)
        }
        (None, None) => false,
    };
    let same = pages.iter().enumerate().filter(|(_, page)| is_same(page));
    let nearest = same.min_by_key(|(found, page)| {
        let other_name = before.is_none_or(|before| before.name != page.name);
        (other_name, found.abs_diff(number))
    });
    match nearest {
        Some((found, _)) => found,
        None => number.min(pages.len().saturating_sub(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(names: &[(&str, u32)]) -> Vec<PageKey> {
        let page = |(name, checksum): &(&str, u32)| PageKey {
            name: (*name).to_string(),
            checksum: Some(*checksum),
            size: 100,
        };
        names.iter().map(page).collect()
    }

    /// Where the third page goes when the pages become `after`.
    fn moved(after: &[(&str, u32)]) -> usize {
        let before = pages(&[("1", 10), ("2", 20), ("3", 30), ("4", 40)]);
        new_place(Some(&before[2]), (Some(30), Some(100)), 2, &pages(after))
    }

    #[test]
    fn a_page_is_followed_wherever_it_goes() {
        let same = [("1", 10), ("2", 20), ("3", 30), ("4", 40)];
        assert_eq!(moved(&same), 2);
        let added = [("0", 5), ("1", 10), ("2", 20), ("3", 30), ("4", 40)];
        assert_eq!(moved(&added), 3);
        assert_eq!(moved(&[("2", 20), ("3", 30)]), 1, "one removed");
        let renamed = [("a", 30), ("b", 40), ("c", 10), ("d", 20)];
        assert_eq!(moved(&renamed), 0);
    }

    #[test]
    fn the_name_decides_between_equal_pages() {
        let blank = [("1", 30), ("2", 30), ("x", 30), ("3", 30), ("5", 30)];
        assert_eq!(moved(&blank), 3);
        let other_names = [("a", 30), ("b", 1), ("c", 2), ("d", 30), ("e", 30)];
        assert_eq!(moved(&other_names), 3, "the nearest");
    }

    #[test]
    fn a_page_that_is_gone_leaves_its_number() {
        assert_eq!(moved(&[("1", 1), ("2", 2), ("3", 3), ("4", 4)]), 2);
        assert_eq!(moved(&[("1", 1), ("2", 2)]), 1, "a shorter book");
        assert_eq!(moved(&[]), 0);
    }

    /// In a folder there is no checksum.
    #[test]
    fn the_pages_of_a_folder_go_by_their_name_and_size() {
        let page = |name: &str, size| PageKey {
            name: name.into(),
            checksum: None,
            size,
        };
        let before = page("2.jpg", 200);
        let find = |pages: &[PageKey]| new_place(Some(&before), (None, Some(200)), 1, pages);
        let after = [page("0.jpg", 1), page("1.jpg", 200), page("2.jpg", 200)];
        assert_eq!(find(&after), 2);
        let edited = [page("0.jpg", 1), page("1.jpg", 9), page("2.jpg", 300)];
        assert_eq!(find(&edited), 1);
    }

    #[test]
    fn a_place_saved_by_the_first_version_is_followed_without_a_table() {
        let after = pages(&[("0", 5), ("1", 10), ("2", 20), ("3", 30)]);
        assert_eq!(new_place(None, (Some(30), None), 2, &after), 3);
        assert_eq!(new_place(None, (None, None), 2, &after), 2);
    }
}
