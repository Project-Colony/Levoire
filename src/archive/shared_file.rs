//! One open file that several threads read at once, each at its own place.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

/// Each clone keeps its own position over the same open file. The file stays
/// readable on Linux and macOS after it was moved or deleted.
#[derive(Debug, Clone)]
pub struct SharedFile {
    file: Arc<File>,
    length: u64,
    position: u64,
    /// How many bytes this clone can still read, when it is limited.
    left: Option<u64>,
}

impl SharedFile {
    pub fn new(file: File) -> io::Result<Self> {
        let length = file.metadata()?.len();
        Ok(Self {
            file: Arc::new(file),
            length,
            position: 0,
            left: None,
        })
    }

    pub fn length(&self) -> u64 {
        self.length
    }

    /// The same file, of which only `most` bytes can be read in all. One more
    /// is an error of the kind `FileTooLarge`.
    pub fn limited(&self, most: u64) -> Self {
        Self {
            left: Some(most),
            ..self.clone()
        }
    }
}

impl Read for SharedFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(&*self.file, buffer, self.position)?;
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(&*self.file, buffer, self.position)?;
        if let Some(left) = &mut self.left {
            *left = left
                .checked_sub(read as u64)
                .ok_or(io::ErrorKind::FileTooLarge)?;
        }
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for SharedFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.length.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}
