//! What was read in a file: its facts, the table of its pages, and where the
//! places kept in it are once it has changed.

use super::codes::{colour_code, problem_code};
use super::{Store, follow_twin};
use crate::archive::{BookError, PageKey};
use crate::library::BookId;
use crate::library::examine::Examined;
use crate::picture::PageSize;
use rusqlite::{Connection, OptionalExtension, Row, params};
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
        let colour = facts.and_then(|facts| facts.colour).map(colour_code);

        let change = self.db.transaction()?;
        let written = change
            .prepare_cached(
                "UPDATE books SET pages = ?3, problem = ?4, title = ?5, number = ?6, volume = ?7,
                    cover = ?8, colour = ?9, pages_key = coalesce(?10, pages_key),
                    is_partial = ?11, letters = ?12, author = ?13, series = ?14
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
                examined.map(|examined| examined.pages_key),
                facts.is_some_and(|facts| facts.is_partial),
                facts.and_then(|facts| facts.letters),
                facts.and_then(|facts| facts.author.as_deref()),
                facts.and_then(|facts| facts.series.as_deref()),
            ])?;
        if written > 0
            && let Some(examined) = examined
        {
            replace_pages(&change, id, &examined.pages)?;
            follow_twin(&change, id)?;
        }
        change.commit()
    }

    /// A document that ends the process that reads it. Its file is only looked at
    /// again once it changes.
    pub fn refuse(&self, id: BookId) -> rusqlite::Result<()> {
        self.db
            .prepare_cached("UPDATE books SET pages = 0, problem = ?2 WHERE id = ?1")?
            .execute(params![id.0, problem_code(&BookError::Dangerous)])?;
        Ok(())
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

/// The page of a place or of a bookmark, as it was saved.
struct Kept {
    page: usize,
    checksum: Option<u32>,
    size: Option<u64>,
    /// Set while the file does not have that page.
    name: Option<String>,
}

impl Kept {
    /// Reads it from the first columns of a row.
    fn from_row(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            page: row.get(0)?,
            checksum: row.get(1)?,
            size: row.get(2)?,
            name: row.get(3)?,
        })
    }

    /// The page in the table of the file as it was before. Version 0.1.0 had no
    /// such table, and a page that was already gone is not in it.
    fn known<'a>(&self, before: &'a [PageKey]) -> Option<&'a PageKey> {
        before.get(self.page).filter(|page| {
            let is_named = self.name.as_ref().is_none_or(|name| *name == page.name);
            is_named && (self.checksum.is_none() || self.checksum == page.checksum)
        })
    }
}

/// Moves the places to where their page is now. One whose page is gone keeps its
/// number and its name: a folder that is copied slowly, or a file that is
/// replaced, can have the page again.
fn move_places(
    db: &Connection,
    id: BookId,
    before: &[PageKey],
    pages: &[PageKey],
) -> rusqlite::Result<()> {
    let place = db
        .prepare_cached(
            "SELECT page, page_checksum, page_size, page_name FROM books
                WHERE id = ?1 AND opened IS NOT NULL",
        )?
        .query_row([id.0], Kept::from_row)
        .optional()?;
    if let Some(kept) = place {
        let known = kept.known(before);
        match new_place(known, &kept, pages) {
            Some(page) => db
                .prepare_cached(
                    "UPDATE books SET page = ?2, page_name = NULL, moved_from =
                        CASE WHEN page = ?2 THEN moved_from ELSE coalesce(moved_from, page) END
                        WHERE id = ?1",
                )?
                .execute(params![id.0, page])?,
            None => db
                .prepare_cached(
                    "UPDATE books SET page_name = coalesce(?2, page_name) WHERE id = ?1",
                )?
                .execute(params![id.0, known.map(|page| &page.name)])?,
        };
    }

    let bookmarks = db
        .prepare_cached(
            "SELECT page, page_checksum, page_size, page_name, id FROM bookmarks WHERE book = ?1",
        )?
        .query_map([id.0], |row| Ok((Kept::from_row(row)?, row.get(4)?)))?
        .collect::<rusqlite::Result<Vec<(Kept, i64)>>>()?;
    for (kept, bookmark) in bookmarks {
        let known = kept.known(before);
        match new_place(known, &kept, pages) {
            Some(page) => db
                .prepare_cached("UPDATE bookmarks SET page = ?2, page_name = NULL WHERE id = ?1")?
                .execute(params![bookmark, page])?,
            None => db
                .prepare_cached(
                    "UPDATE bookmarks SET page_name = coalesce(?2, page_name) WHERE id = ?1",
                )?
                .execute(params![bookmark, known.map(|page| &page.name)])?,
        };
    }
    Ok(())
}

/// Where a page is in the new version of a book: the one with the same contents,
/// with the same name when there are several, and the nearest one then. `None`
/// when it is gone.
fn new_place(before: Option<&PageKey>, kept: &Kept, pages: &[PageKey]) -> Option<usize> {
    let name = before.map(|before| &before.name).or(kept.name.as_ref());
    let is_same = |page: &PageKey| match (before, kept.checksum) {
        (Some(before), _) => Mark::from(before) == Mark::from(page),
        (None, Some(checksum)) => {
            page.checksum == Some(checksum) && kept.size.is_none_or(|size| size == page.size)
        }
        (None, None) => {
            page.checksum.is_none() && name == Some(&page.name) && kept.size == Some(page.size)
        }
    };
    let same = pages.iter().enumerate().filter(|(_, page)| is_same(page));
    let nearest = same.min_by_key(|(found, page)| {
        let other_name = name.is_some_and(|name| *name != page.name);
        (other_name, found.abs_diff(kept.page))
    });
    nearest.map(|(found, _)| found)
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

    fn kept(page: usize, checksum: Option<u32>, size: Option<u64>) -> Kept {
        Kept {
            page,
            checksum,
            size,
            name: None,
        }
    }

    /// Where the third page goes when the pages become `after`.
    fn moved(after: &[(&str, u32)]) -> Option<usize> {
        let before = pages(&[("1", 10), ("2", 20), ("3", 30), ("4", 40)]);
        let kept = kept(2, Some(30), Some(100));
        new_place(kept.known(&before), &kept, &pages(after))
    }

    #[test]
    fn a_page_is_followed_wherever_it_goes() {
        let same = [("1", 10), ("2", 20), ("3", 30), ("4", 40)];
        assert_eq!(moved(&same), Some(2));
        let added = [("0", 5), ("1", 10), ("2", 20), ("3", 30), ("4", 40)];
        assert_eq!(moved(&added), Some(3));
        assert_eq!(moved(&[("2", 20), ("3", 30)]), Some(1), "one removed");
        let renamed = [("a", 30), ("b", 40), ("c", 10), ("d", 20)];
        assert_eq!(moved(&renamed), Some(0));
        assert_eq!(moved(&[("1", 1), ("2", 2), ("3", 3)]), None, "gone");
    }

    #[test]
    fn the_name_decides_between_equal_pages() {
        let blank = [("1", 30), ("2", 30), ("x", 30), ("3", 30), ("5", 30)];
        assert_eq!(moved(&blank), Some(3));
        let other_names = [("a", 30), ("b", 1), ("c", 2), ("d", 30), ("e", 30)];
        assert_eq!(moved(&other_names), Some(3), "the nearest");
    }

    /// In a folder there is no checksum.
    #[test]
    fn the_pages_of_a_folder_go_by_their_name_and_size() {
        let page = |name: &str, size| PageKey {
            name: name.into(),
            checksum: None,
            size,
        };
        let before = [page("1.jpg", 1), page("2.jpg", 200)];
        let mut kept = kept(1, None, Some(200));
        let find = |kept: &Kept, before: &[PageKey], after: &[PageKey]| {
            new_place(kept.known(before), kept, after)
        };
        let after = [page("0.jpg", 1), page("1.jpg", 200), page("2.jpg", 200)];
        assert_eq!(find(&kept, &before, &after), Some(2));
        let edited = [page("0.jpg", 1), page("1.jpg", 9), page("2.jpg", 300)];
        assert_eq!(find(&kept, &before, &edited), None);

        // Its name is kept once it is gone: the page now at its number is another
        // one.
        kept.name = Some("2.jpg".into());
        assert_eq!(find(&kept, &edited, &edited), None);
        assert_eq!(find(&kept, &edited, &after), Some(2));
        assert_eq!(find(&kept, &before[..1], &before), Some(1));
    }

    #[test]
    fn a_place_saved_by_the_first_version_is_followed_without_a_table() {
        let after = pages(&[("0", 5), ("1", 10), ("2", 20), ("3", 30)]);
        assert_eq!(new_place(None, &kept(2, Some(30), None), &after), Some(3));
        assert_eq!(new_place(None, &kept(2, None, None), &after), None);
    }
}
