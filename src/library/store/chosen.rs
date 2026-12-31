//! The covers that the reader chose for a series. They are kept whole: the file
//! they come from can go.

use super::Store;
use super::codes::{colour_code, colour_from, path_bytes, path_from};
use rusqlite::params;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenCover {
    /// A JPEG.
    pub picture: Vec<u8>,
    /// For the spines, unless the picture has none.
    pub colour: Option<[u8; 3]>,
}

impl Store {
    /// The series that have one, with it.
    pub fn chosen_covers(&self) -> rusqlite::Result<Vec<(PathBuf, ChosenCover)>> {
        self.db
            .prepare_cached("SELECT folder, picture, colour FROM covers")?
            .query_map([], |row| {
                let cover = ChosenCover {
                    picture: row.get(1)?,
                    colour: row.get::<_, Option<u32>>(2)?.map(colour_from),
                };
                Ok((path_from(row.get(0)?), cover))
            })?
            .collect()
    }

    /// Gives a series a cover, or with `None` those of its books again.
    pub fn set_cover(&self, folder: &Path, cover: Option<&ChosenCover>) -> rusqlite::Result<()> {
        let folder = path_bytes(folder);
        match cover {
            Some(cover) => self.db.execute(
                "INSERT OR REPLACE INTO covers (folder, picture, colour) VALUES (?1, ?2, ?3)",
                params![folder, cover.picture, cover.colour.map(colour_code)],
            ),
            None => self
                .db
                .execute("DELETE FROM covers WHERE folder = ?1", [folder]),
        }?;
        Ok(())
    }
}
