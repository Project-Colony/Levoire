//! Reading a book: how its pages are laid out, which ones are loaded, and
//! where the reader is.

mod chapters;
mod layout;
mod open;
mod pages;

pub use chapters::{Band, Chapters, Crossed, Which};
pub use layout::{Gutter, Placed, Reading, Step, Wanted};
pub use open::{OpenBook, open, page_sizes};
pub use pages::{LoadedPage, PageJob, PageState, Pages, Picture, Tile};

/// How the pages follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// One page at a time.
    Page,
    /// All the pages in one long strip, for manhwa.
    Strip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
}

/// The size of a page before the zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// As wide as the window.
    Width,
    /// Whole in the window. A strip, which is never whole, gets a comfortable
    /// width.
    Page,
}

/// A place in a book that means the same at every window size, zoom and mode.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Position {
    /// Counted from 0.
    pub page: usize,
    /// How far down this page the top of the window is, 0 at its top and 1 at
    /// its bottom.
    pub offset: f64,
}
