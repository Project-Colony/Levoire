//! PDF files. A hostile one can ask for all the memory or take for ever, and
//! the library that draws them has no limit of its own. So another process does
//! it: it gets one open file and a few orders, and the system ends it when it
//! takes too much. Levoire only sees words, numbers and pixels, and checks how
//! many there are.
//!
//! Only Linux has these limits, so PDF files are only read there for now.

#[cfg(not(target_os = "linux"))]
mod absent;
#[cfg(target_os = "linux")]
mod contents;
#[cfg(target_os = "linux")]
mod line;
#[cfg(target_os = "linux")]
mod process;
mod search;
mod watch;
#[cfg(target_os = "linux")]
mod words;
#[cfg(target_os = "linux")]
mod worker;

#[cfg(not(target_os = "linux"))]
pub use absent::Pdf;
#[cfg(target_os = "linux")]
pub use process::Pdf;
#[cfg(all(test, target_os = "linux"))]
pub use process::tests::{LOCKED, Paper, deadly};
pub use search::{Found, MOST_FOUND, Search, Words};
pub use watch::changes;
#[cfg(target_os = "linux")]
pub use worker::run as run_worker;

use serde::{Deserialize, Serialize};

/// Starts Levoire as the process that reads one file.
#[cfg(target_os = "linux")]
pub const WORKER: &str = "--pdf-worker";
/// How a PDF file starts. Some have other bytes before.
pub const HEADER: &[u8] = b"%PDF-";
/// How far the start can be.
pub const HEADER_WITHIN: u64 = 1024;

/// A line of the table of contents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// 0 for a chapter, 1 for a part of it, and so on.
    pub level: u8,
    pub name: String,
    pub page: usize,
    /// How far down the page, from 0 to 1.
    pub offset: f64,
}

/// A part of a page: left, top, right and bottom, as shares of it.
pub type Area = [f32; 4];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub area: Area,
    pub to: To,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum To {
    /// A page of the file, and how far down it in thousandths.
    Page(usize, u16),
    /// Outside of the file.
    Address(String),
}

/// The words of a page, line by line.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
    /// Where each letter of `text` is, in 65535ths of the page. The spaces that
    /// were added between the words have none.
    pub places: Vec<[u16; 4]>,
}
