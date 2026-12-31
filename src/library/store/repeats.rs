//! The pages that come back from one book of a series to another: the notice of a
//! team, an advertisement. They have the same contents to the byte.

use super::Store;
use super::codes::{path_bytes, path_from};
use crate::library::BookId;
use rusqlite::params;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// In fewer books than this, it can be a drawing that is there twice.
const FEWEST_BOOKS: usize = 3;

/// What is known of the pages of a book that other books have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repeats {
    /// The pages that the reader does not want to see.
    pub skipped: Vec<usize>,
    /// Those nobody has decided about yet, the most frequent first.
    pub found: Vec<Repeat>,
}

/// A page that several books have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat {
    /// Where it is in this book.
    pub page: usize,
    pub checksum: u32,
    pub size: u64,
    /// How many books of the series have it.
    pub books: usize,
}

/// A page that the reader chose to skip in a series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub checksum: u32,
    pub size: u64,
    /// A small JPEG.
    pub picture: Vec<u8>,
}

impl Store {
    /// Looks for the pages of `book` that at least three of the books `among`
    /// have. One that is the first page of most of them is their cover.
    pub fn repeats(
        &self,
        book: BookId,
        among: &[BookId],
        folder: &Path,
    ) -> rusqlite::Result<Repeats> {
        let folder = path_bytes(folder);
        let skipped = self
            .db
            .prepare_cached(
                "SELECT page FROM pages JOIN repeats USING (checksum, size)
                    WHERE book = ?1 AND folder = ?2 AND skipped ORDER BY page",
            )?
            .query_map(params![book.0, folder], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<usize>>>()?;
        let ids: Vec<String> = among.iter().map(|book| book.0.to_string()).collect();
        let found = self
            .db
            .prepare_cached(
                // Each contents once: a book can have thousands of pages that are
                // the same, and each would meet all those of the other books.
                "WITH here AS MATERIALIZED (
                    SELECT min(page) AS page, checksum, size FROM pages
                        WHERE book = ?1 AND checksum IS NOT NULL GROUP BY checksum, size)
                SELECT here.page, here.checksum, here.size, count(DISTINCT there.book) AS books
                    FROM here CROSS JOIN pages AS there USING (checksum, size)
                    WHERE there.book IN (SELECT value FROM json_each(?2))
                        AND NOT EXISTS (SELECT 1 FROM repeats
                            WHERE folder = ?3 AND checksum = here.checksum AND size = here.size)
                    GROUP BY here.checksum, here.size
                    HAVING books >= ?4
                        AND 2 * count(DISTINCT CASE there.page WHEN 0 THEN there.book END) <= books
                    ORDER BY books DESC, here.page",
            )?
            .query_map(
                params![book.0, format!("[{}]", ids.join(",")), folder, FEWEST_BOOKS],
                |row| {
                    Ok(Repeat {
                        page: row.get(0)?,
                        checksum: row.get(1)?,
                        size: row.get(2)?,
                        books: row.get(3)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<Repeat>>>()?;
        Ok(Repeats { skipped, found })
    }

    /// Skips a page in a series, or never asks about it again.
    pub fn decide(&self, folder: &Path, page: &Skipped, skips: bool) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO repeats (folder, checksum, size, skipped, picture)
                VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                path_bytes(folder),
                page.checksum,
                page.size,
                skips,
                page.picture
            ],
        )?;
        Ok(())
    }

    /// The pages skipped in each series.
    pub fn skipped(&self) -> rusqlite::Result<HashMap<PathBuf, Vec<Skipped>>> {
        let mut skipped: HashMap<PathBuf, Vec<Skipped>> = HashMap::new();
        let mut pages = self
            .db
            .prepare_cached("SELECT folder, checksum, size, picture FROM repeats WHERE skipped")?;
        let pages = pages.query_map([], |row| {
            let page = Skipped {
                checksum: row.get(1)?,
                size: row.get(2)?,
                picture: row.get(3)?,
            };
            Ok((path_from(row.get(0)?), page))
        })?;
        for page in pages {
            let (folder, page) = page?;
            skipped.entry(folder).or_default().push(page);
        }
        Ok(skipped)
    }
}
