//! The pages of a TAR archive, which lie in it one after the other as they are.

use super::{BookError, Contents, Entry, MAX_ENTRIES, SharedFile};
use std::io;

/// The most that is read to list the files: their headers, not their contents.
const MAX_HEADERS: u64 = 64 << 20;

/// Lists the files of the archive. One that was cut gives those before the cut.
pub fn list(file: &SharedFile) -> Result<Contents, BookError> {
    let mut archive = tar::Archive::new(file.limited(MAX_HEADERS));
    let mut contents = Contents::default();
    for (number, entry) in archive.entries_with_seek()?.enumerate() {
        if number == MAX_ENTRIES {
            return Err(BookError::TooLarge);
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                return Err(BookError::TooLarge);
            }
            Err(error) => {
                tracing::warn!("the archive stops early: {error}");
                contents.is_partial = true;
                break;
            }
        };
        let end = entry.raw_file_position().saturating_add(entry.size());
        contents.is_partial |= end > file.length();
        // A link or a device is not a page, whatever its name.
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let place = Entry::Stored {
            start: entry.raw_file_position(),
            size: entry.size(),
        };
        contents.add(name, place, None, entry.size());
    }
    Ok(contents)
}
