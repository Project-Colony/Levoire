//! What reading a book can cost. The file comes from anywhere, and 30 KB of it can
//! hold 20 MB of tags: each document is within its limit, and what is made of them
//! still would fill the memory.

use crate::archive::BookError;
use std::io;

/// The memory for all that is made from the documents of a book, in bytes. The
/// longest novels, with 60 MB of text in 600,000 paragraphs, need 170 MB.
const MEMORY: usize = 256 << 20;
/// How many times a rule of a style sheet is compared with an element. After that,
/// the sheets do not count any more: the text is all there without them.
const TRIES: u32 = 100_000_000;
/// The question whether somebody still waits is asked once in so many tags.
const BETWEEN_QUESTIONS: u32 = 1_024;

pub struct Budget<'a> {
    is_wanted: &'a dyn Fn() -> bool,
    memory: usize,
    pub tries: u32,
    steps: u32,
}

impl<'a> Budget<'a> {
    pub fn new(is_wanted: &'a dyn Fn() -> bool) -> Self {
        Self {
            is_wanted,
            memory: MEMORY,
            tries: TRIES,
            steps: 0,
        }
    }

    /// Takes so much memory. False when there is none left.
    pub fn take(&mut self, bytes: usize) -> bool {
        let left = self.memory.checked_sub(bytes);
        self.memory = left.unwrap_or(0);
        left.is_some()
    }

    /// To call for each tag. An error once nobody waits for the book.
    pub fn go_on(&mut self) -> Result<(), BookError> {
        self.steps = self.steps.wrapping_add(1);
        if self.steps % BETWEEN_QUESTIONS == 1 {
            self.ask()?;
        }
        Ok(())
    }

    pub fn ask(&self) -> Result<(), BookError> {
        if (self.is_wanted)() {
            Ok(())
        } else {
            Err(io::Error::from(io::ErrorKind::Interrupted).into())
        }
    }
}
