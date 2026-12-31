//! Deleting for good what the reader forgot.

use super::codes::{path_bytes, path_from};
use super::{OF_A_SERIES, Store, TWINS};
use crate::library::{BookId, arrange, file_stem, numbering};
use rusqlite::{Transaction, params};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The size, the fingerprint and the path of a file whose book is deleted.
type Gone = (u64, u32, Option<PathBuf>);

const GONE: &str = "RETURNING size, fingerprint, path";

fn read(row: &rusqlite::Row) -> rusqlite::Result<Gone> {
    let path: Option<Vec<u8>> = row.get(2)?;
    Ok((row.get(0)?, row.get(1)?, path.map(path_from)))
}

impl Store {
    /// Deletes for good the books that were forgotten and whose file is gone,
    /// with their bookmarks: these ones with their copies, or all of them. With
    /// the last book of a series goes all the rest that is known of it. Gives the
    /// size and the fingerprint of the files that no book has any more.
    pub fn remove_forgotten(
        &mut self,
        books: Option<&[BookId]>,
    ) -> rusqlite::Result<Vec<(u64, u32)>> {
        const FORGOTTEN: &str = "DELETE FROM books WHERE forgotten AND missing";
        let change = self.db.transaction()?;
        let mut gone: Vec<Gone> = Vec::new();
        match books {
            None => {
                let mut delete = change.prepare(&format!("{FORGOTTEN} {GONE}"))?;
                for row in delete.query_map([], read)? {
                    gone.push(row?);
                }
            }
            Some(books) => {
                let mut delete = change.prepare(&format!("{FORGOTTEN} AND {TWINS} {GONE}"))?;
                for id in books {
                    for row in delete.query_map([id.0], read)? {
                        gone.push(row?);
                    }
                }
            }
        }
        if !gone.is_empty() {
            gone.extend(remove_series(&change, &gone)?);
        }
        let mut unused = Vec::new();
        {
            let mut used =
                change.prepare("SELECT 1 FROM books WHERE size = ?1 AND fingerprint = ?2")?;
            for (size, fingerprint, _) in gone {
                if !used.exists(params![size, fingerprint])? {
                    unused.push((size, fingerprint));
                }
            }
        }
        change.commit()?;
        Ok(unused)
    }
}

/// Deletes what was chosen for the series that lost their last book with these
/// ones, and their books that nobody opened and whose file is gone: they are on no
/// shelf, and nobody could forget them.
fn remove_series(change: &Transaction, gone: &[Gone]) -> rusqlite::Result<Vec<Gone>> {
    let (mut left, mut hidden) = (Vec::new(), Vec::new());
    let mut books = change.prepare(
        "SELECT path, missing AND opened IS NULL AND NOT finished
                AND NOT EXISTS (SELECT 1 FROM bookmarks WHERE book = books.id)
            FROM books WHERE path IS NOT NULL",
    )?;
    let books = books.query_map([], |row| Ok((path_from(row.get(0)?), row.get(1)?)))?;
    for book in books {
        let (path, is_hidden): (PathBuf, bool) = book?;
        (if is_hidden { &mut hidden } else { &mut left }).push(path);
    }
    let paths = gone.iter().filter_map(|(.., path)| path.clone());
    let (series, hidden) = without_books(&paths.collect::<Vec<_>>(), &left, &hidden);

    for folder in series {
        for (table, _) in OF_A_SERIES {
            change
                .prepare_cached(&format!("DELETE FROM {table} WHERE folder = ?1"))?
                .execute([path_bytes(&folder)])?;
        }
    }
    let mut delete = change.prepare(&format!("DELETE FROM books WHERE path = ?1 {GONE}"))?;
    let mut others = Vec::new();
    for path in hidden {
        for row in delete.query_map([path_bytes(&path)], read)? {
            others.push(row?);
        }
    }
    Ok(others)
}

/// The names under which `arrange.rs` puts the books that are `gone` in series, and
/// that none of those `left` has. With them, the `hidden` books of these series.
fn without_books(
    gone: &[PathBuf],
    left: &[PathBuf],
    hidden: &[PathBuf],
) -> (HashSet<PathBuf>, Vec<PathBuf>) {
    // A book on its own has the name of its file.
    let mut series: HashSet<PathBuf> = gone.iter().cloned().collect();
    let mut others = Vec::new();
    let folders: HashSet<&Path> = gone.iter().filter_map(|path| path.parent()).collect();
    for folder in folders {
        let [gone, left, hidden] = [gone, left, hidden].map(|books| {
            let books = books.iter();
            let books = books.filter(|path| path.parent() == Some(folder));
            books.collect::<Vec<&PathBuf>>()
        });
        if left.is_empty() {
            series.insert(folder.to_path_buf());
        }
        // The names of some books change what those of the others say, so they are
        // read together and apart.
        let together = families(folder, &[&gone[..], &left[..]].concat());
        let (of_gone, of_left) = together.split_at(gone.len());
        let apart = families(folder, &left);
        let stay: HashSet<&PathBuf> = apart.iter().chain(of_left).collect();
        let alone = families(folder, &gone);
        let leave = alone.iter().chain(of_gone);
        let leave: HashSet<PathBuf> = leave.filter(|name| !stay.contains(name)).cloned().collect();
        let all = families(folder, &[&hidden[..], &gone[..], &left[..]].concat());
        for (path, name) in hidden.into_iter().zip(all) {
            if left.is_empty() || leave.contains(&name) {
                others.push(path.clone());
            }
        }
        series.extend(leave);
    }
    (series, others)
}

/// What stands for the folder of the series of each book, if this folder is one
/// that the reader chose. Elsewhere, no series has such a name.
fn families(folder: &Path, books: &[&PathBuf]) -> Vec<PathBuf> {
    let stems: Vec<String> = books.iter().map(|path| file_stem(path)).collect();
    let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
    let families = numbering::families(&stems).into_iter();
    let names = families.map(|family| arrange::family_folder(folder, &family.key));
    names.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(paths: &[&str]) -> Vec<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_series_is_without_books_only_when_its_last_one_is_gone() {
        let gone = paths(&["/l/Tower/1.cbz", "/l/Sea 1.cbz", "/l/Wind 1.cbz"]);
        let left = paths(&["/l/Sea 2.cbz", "/l/Other/1.cbz"]);
        let hidden = paths(&["/l/Tower/2.cbz", "/l/Sea 3.cbz", "/l/Wind 2.cbz"]);
        let (series, others) = without_books(&gone, &left, &hidden);
        let has = |name: &str| series.contains(Path::new(name));
        assert!(has("/l/Tower") && has("/l/wind\0") && has("/l/Wind 1.cbz"));
        assert!(!has("/l/sea\0") && !has("/l") && !has("/l/Other"));
        let others: HashSet<PathBuf> = others.into_iter().collect();
        let expected = paths(&["/l/Tower/2.cbz", "/l/Wind 2.cbz"]);
        assert_eq!(others, expected.into_iter().collect());
    }
}
