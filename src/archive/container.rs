//! What a file really is, by its first bytes. Comics go around with the wrong
//! extension, and bsdtar must never see a file that only pretends: one of the
//! formats it reads is a text that names other files of the disk.

use super::shared_file::SharedFile;
use crate::pdf;
use std::io::{self, Read};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// What a CBZ is, and anything not recognised: the reader of ZIP archives
    /// says what is wrong with it.
    Zip,
    /// What a CBT is. Its pages are read in place.
    Tar,
    /// A RAR or 7-Zip archive, which has to be unpacked first.
    Packed,
    /// Its pages are drawn, by another process.
    Pdf,
}

const RAR: &[u8] = b"Rar!\x1a\x07";
const SEVEN_ZIP: &[u8] = b"7z\xbc\xaf\x27\x1c";
/// The word that a TAR archive has after its first name.
const TAR: (usize, &[u8]) = (257, b"ustar");

impl Container {
    pub fn of(file: &SharedFile) -> io::Result<Self> {
        let mut start = Vec::new();
        file.clone()
            .take(pdf::HEADER_WITHIN)
            .read_to_end(&mut start)?;
        Ok(Self::from_start(&start))
    }

    fn from_start(start: &[u8]) -> Self {
        if start.starts_with(RAR) || start.starts_with(SEVEN_ZIP) {
            Self::Packed
        } else if start.starts_with(b"PK") {
            Self::Zip
        } else if start.get(TAR.0..).is_some_and(|end| end.starts_with(TAR.1)) {
            Self::Tar
        } else if start
            .windows(pdf::HEADER.len())
            .any(|part| part == pdf::HEADER)
        {
            Self::Pdf
        } else {
            Self::Zip
        }
    }
}
