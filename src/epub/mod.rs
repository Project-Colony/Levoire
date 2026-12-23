//! Novels: EPUB 2 and 3, read without a browser.
//!
//! An EPUB is an archive of web pages. Levoire keeps their words and their
//! pictures, and runs nothing, follows no address and unpacks nothing on the
//! disk. The archive counts what comes out of it, as for a comic.

mod chapter;
mod contents;
mod markup;
mod package;
mod place;
mod search;
mod sheet;

pub use chapter::{Block, Chapter, Kind, Look, To};
pub use package::CONTAINER;
pub use search::{MOST as MOST_MATCHES, Match};
pub use sheet::Align;

use crate::archive::{Archive, BookError, ComicInfo, Opened, is_page};
use crate::picture::PageError;
use crate::reader::{Direction, Position};
use package::Package;
use sheet::Sheet;
use std::collections::HashMap;

/// The largest document of a book, and all of them together. The longest novels
/// have around 10 MB.
const MAX_CHAPTER: u64 = 20 << 20;
const MAX_TEXT: u64 = 64 << 20;
/// The largest list of files, and the largest style sheet.
const MAX_LIST: u64 = 16 << 20;
const MAX_SHEET: u64 = 1 << 20;
/// What a picture counts for in the length of a chapter, in letters.
const PICTURE: u64 = 300;
/// The cover is in one of the first documents.
const COVER_BEFORE: usize = 3;
/// A comic has at least so many pictures, at most so many letters for each, and
/// few documents with more words than this and no picture.
const FEWEST_PAGES: usize = 3;
const WORDS_OF_A_PAGE: u64 = 60;
const LONG_WORDS: usize = 100;

/// A novel whose text is in memory.
#[derive(Debug)]
pub struct Novel {
    /// For the pictures.
    pub archive: Archive,
    pub title: Option<String>,
    pub author: Option<String>,
    pub series: Option<String>,
    pub number: Option<String>,
    /// The picture for its cover.
    pub cover: Option<String>,
    direction: Option<Direction>,
    pub chapters: Vec<Chapter>,
    /// The table of contents, in the order of the book.
    pub contents: Vec<Entry>,
    /// The weight of what is before each chapter, and at the end that of the whole
    /// book. Then what is before each block, in its chapter.
    starts: Vec<u64>,
    before: Vec<Vec<u64>>,
    /// Some chapters are lost.
    pub is_partial: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub title: String,
    pub level: u8,
    pub spot: Spot,
    /// The share of the book before it.
    pub share: f64,
}

/// A place in the text that is in memory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Spot {
    pub chapter: usize,
    pub block: usize,
    /// In bytes.
    pub at: usize,
}

/// Reads a book in the archive of an EPUB: a novel, or a comic when it has
/// nothing but pictures.
pub fn open(archive: Archive) -> Result<Opened, BookError> {
    let text = |name: &str, most| archive.file(name, most).map(markup::decoded);
    if text(package::ENCRYPTION, MAX_LIST).is_ok_and(|list| package::is_locked(&list)) {
        return Err(BookError::Protected);
    }
    let root = text(CONTAINER, MAX_LIST).map_err(book_error)?;
    let root = package::root(&root).ok_or(BookError::Damaged)?;
    let package = package::read(&root, &text(&root, MAX_LIST).map_err(book_error)?);
    if package.spine.is_empty() {
        return Err(BookError::Damaged);
    }

    let mut sheets: HashMap<String, String> = HashMap::new();
    let mut chapters = Vec::with_capacity(package.spine.len());
    let mut total = 0;
    for file in &package.spine {
        let document = match archive.file(file, MAX_CHAPTER) {
            Ok(bytes) => bytes,
            Err(problem) => {
                tracing::warn!("the chapter {file} is not read: {problem:?}");
                chapters.push(Chapter {
                    file: file.clone(),
                    problem: Some(problem),
                    ..Chapter::default()
                });
                continue;
            }
        };
        total += document.len() as u64;
        if total > MAX_TEXT {
            return Err(BookError::TooLarge);
        }
        if is_page(file) {
            chapters.push(Chapter::of_a_picture(file));
            continue;
        }
        let document = markup::decoded(document);
        let mut sheet = Sheet::default();
        for name in chapter::style_sheets(file, &document) {
            let rules = sheets.entry(name).or_insert_with_key(|name| {
                text(name, MAX_SHEET).unwrap_or_else(|error| {
                    tracing::info!("the style sheet {name} is not read: {error:?}");
                    String::new()
                })
            });
            sheet.read(rules);
        }
        chapters.push(chapter::read(file, &document, sheet));
    }
    if chapters.iter().all(|chapter| chapter.problem.is_some()) {
        return Err(BookError::Damaged);
    }

    let lines = contents_of(&package, &text);
    let novel = Novel::new(archive.clone(), package, chapters, lines);
    if let Some(pages) = novel.pages_of_a_comic() {
        return novel.into_comic(pages).map(Opened::Pictures);
    }
    if novel
        .chapters
        .iter()
        .all(|chapter| chapter.blocks.is_empty())
    {
        return Err(BookError::NoText);
    }
    Ok(Opened::Text(Box::new(novel)))
}

fn contents_of(
    package: &Package,
    text: &dyn Fn(&str, u64) -> Result<String, PageError>,
) -> Vec<contents::Line> {
    let read = |file: &Option<String>, parse: fn(&str, &str) -> Vec<contents::Line>| {
        let file = file.as_ref()?;
        let lines = parse(file, &text(file, MAX_LIST).ok()?);
        (!lines.is_empty()).then_some(lines)
    };
    read(&package.nav, contents::from_nav)
        .or_else(|| read(&package.ncx, contents::from_ncx))
        .unwrap_or_default()
}

fn book_error(error: PageError) -> BookError {
    match error {
        PageError::Locked => BookError::Locked,
        PageError::TooLarge => BookError::TooLarge,
        PageError::Unreadable(reason) => BookError::Unreadable(reason),
        PageError::Damaged | PageError::Unsupported => BookError::Damaged,
    }
}

impl Chapter {
    fn of_a_picture(file: &str) -> Self {
        Self {
            file: file.to_string(),
            blocks: vec![Block::picture(file.to_string(), String::new(), 0)],
            ..Self::default()
        }
    }
}

impl Block {
    /// What it counts for in the length of the book: as long as its words, and
    /// never nothing.
    fn weight(&self) -> u64 {
        match self.kind {
            Kind::Picture { .. } => PICTURE,
            _ => (self.text.chars().count() as u64).max(1),
        }
    }
}

impl Novel {
    fn new(
        archive: Archive,
        package: Package,
        chapters: Vec<Chapter>,
        lines: Vec<contents::Line>,
    ) -> Self {
        let mut starts = vec![0];
        let mut before = Vec::with_capacity(chapters.len());
        for chapter in &chapters {
            let mut weight = 0;
            let weights = chapter.blocks.iter().map(|block| {
                let start = weight;
                weight += block.weight();
                start
            });
            before.push(weights.collect());
            starts.push(starts[starts.len() - 1] + weight.max(1));
        }
        let mut novel = Self {
            is_partial: archive.is_partial()
                || chapters.iter().any(|chapter| chapter.problem.is_some()),
            archive,
            title: package.title,
            author: package.author,
            series: package.series,
            number: package.number,
            cover: None,
            direction: package.is_right_to_left.then_some(Direction::RightToLeft),
            chapters,
            contents: Vec::new(),
            starts,
            before,
        };
        novel.cover = novel.find_cover(package.cover);
        let entries = lines.into_iter().filter_map(|line| {
            let spot = novel.find(&line.file, &line.anchor)?;
            Some(Entry {
                spot,
                share: novel.share(spot),
                title: line.title,
                level: line.level,
            })
        });
        novel.contents = entries.collect();
        novel
    }

    /// The picture that the book names, or the first one: a novel often starts
    /// with its cover.
    fn find_cover(&self, named: Option<String>) -> Option<String> {
        let picture_of = |chapter: &Chapter| {
            chapter.blocks.iter().find_map(|block| match &block.kind {
                Kind::Picture { file, .. } if self.archive.has_file(file) => Some(file.clone()),
                _ => None,
            })
        };
        let named = named.filter(|file| self.archive.has_file(file));
        if let Some(file) = named {
            if is_page(&file) {
                return Some(file);
            }
            // An old book can name the document that shows it.
            let mut chapters = self.chapters.iter();
            let chapter = chapters.find(|chapter| chapter.file == file);
            if let Some(picture) = chapter.and_then(picture_of) {
                return Some(picture);
            }
        }
        self.chapters.iter().take(COVER_BEFORE).find_map(picture_of)
    }

    /// How many letters the book has.
    pub fn length(&self) -> u64 {
        let blocks = self.chapters.iter().flat_map(|chapter| &chapter.blocks);
        blocks.map(|block| block.text.chars().count() as u64).sum()
    }

    /// Where a link goes. `None` when the book has no such file. A name that is
    /// nowhere in the file is the start of it.
    pub fn find(&self, file: &str, anchor: &str) -> Option<Spot> {
        let mut files = self.chapters.iter();
        let chapter = files.position(|chapter| chapter.file == file).or_else(|| {
            let mut files = self.chapters.iter();
            files.position(|chapter| chapter.file.eq_ignore_ascii_case(file))
        })?;
        let anchor = self.chapters[chapter].anchors.get(anchor);
        Some(anchor.map_or(
            Spot {
                chapter,
                ..Spot::default()
            },
            |anchor| Spot {
                chapter,
                block: anchor.block,
                at: anchor.at,
            },
        ))
    }

    /// The share of the book before a place, from 0 to 1.
    pub fn share(&self, spot: Spot) -> f64 {
        let before = self.before[spot.chapter].get(spot.block).copied();
        let block = self.chapters[spot.chapter].blocks.get(spot.block);
        let inside = block.map_or(0, |block| {
            let start = block.text.floor_char_boundary(spot.at);
            block.text[..start].chars().count() as u64
        });
        let before = self.starts[spot.chapter] + before.unwrap_or(0) + inside;
        before as f64 / self.total() as f64
    }

    /// The share where a chapter starts, and where it ends.
    pub fn share_of_chapter(&self, chapter: usize) -> (f64, f64) {
        let share = |weight: u64| weight as f64 / self.total() as f64;
        (share(self.starts[chapter]), share(self.starts[chapter + 1]))
    }

    /// The place with this share of the book before it.
    pub fn at_share(&self, share: f64) -> Spot {
        let wanted = (share.clamp(0.0, 1.0) * self.total() as f64).round() as u64;
        let chapter = self.starts.partition_point(|start| *start <= wanted) - 1;
        let chapter = chapter.min(self.chapters.len() - 1);
        let left = wanted.saturating_sub(self.starts[chapter]);
        let before = &self.before[chapter];
        let block = before.partition_point(|start| *start <= left).max(1) - 1;
        let text = self.chapters[chapter]
            .blocks
            .get(block)
            .map(|block| &block.text);
        let letters = left - before.get(block).copied().unwrap_or(0).min(left);
        let at = text.and_then(|text| text.char_indices().nth(letters as usize));
        Spot {
            chapter,
            block,
            at: at.map_or(0, |(at, _)| at),
        }
    }

    /// The same place for the rest of the program: the chapter, and the share of
    /// it before the place, exact to the letter.
    pub fn position(&self, spot: Spot) -> Position {
        let (start, end) = self.share_of_chapter(spot.chapter);
        let share = (self.share(spot) - start) / (end - start);
        Position {
            page: spot.chapter,
            offset: share.clamp(0.0, 1.0),
        }
    }

    /// The place of a [`Novel::position`]. One that is after the end of the book
    /// is its end.
    pub fn spot_at(&self, position: Position) -> Spot {
        if position.page >= self.chapters.len() {
            return self.at_share(1.0);
        }
        let (start, end) = self.share_of_chapter(position.page);
        let spot = self.at_share(start + (end - start) * position.offset.clamp(0.0, 1.0));
        if spot.chapter == position.page {
            return spot;
        }
        // The end of a chapter is the start of the next one.
        let blocks = &self.chapters[position.page].blocks;
        Spot {
            chapter: position.page,
            block: blocks.len().max(1) - 1,
            at: blocks.last().map_or(0, |block| block.text.len()),
        }
    }

    fn total(&self) -> u64 {
        self.starts[self.starts.len() - 1]
    }

    /// The part of the book that a place is in: the last line of the contents
    /// before it.
    pub fn entry_at(&self, spot: Spot) -> Option<&Entry> {
        // The contents can name the places in another order than theirs.
        let before = self.contents.iter().filter(|entry| entry.spot <= spot);
        before.max_by_key(|entry| entry.spot)
    }

    /// The pictures in order, when there is nothing else to read: a comic in an
    /// EPUB has one on each page, and maybe its number.
    fn pages_of_a_comic(&self) -> Option<Vec<(usize, String)>> {
        let mut pages: Vec<(usize, String)> = Vec::new();
        let mut with_words = 0;
        for (index, chapter) in self.chapters.iter().enumerate() {
            let mut has_picture = false;
            for block in &chapter.blocks {
                if let Kind::Picture { file, .. } = &block.kind
                    && self.archive.has_file(file)
                {
                    has_picture = true;
                    if pages.last().is_none_or(|(_, last)| last != file) {
                        pages.push((index, file.clone()));
                    }
                }
            }
            let words: usize = chapter.blocks.iter().map(|block| block.text.len()).sum();
            with_words += usize::from(!has_picture && words > LONG_WORDS);
        }
        let is_comic = pages.len() >= FEWEST_PAGES
            && self.length() <= WORDS_OF_A_PAGE * pages.len() as u64
            && with_words * 5 <= self.chapters.len();
        is_comic.then_some(pages)
    }

    /// The same book as an archive of pages.
    fn into_comic(self, pages: Vec<(usize, String)>) -> Result<Archive, BookError> {
        let page_of = |chapter: usize| pages.iter().position(|(index, _)| *index >= chapter);
        let parts = self.contents.iter();
        let parts =
            parts.filter_map(|entry| Some((page_of(entry.spot.chapter)?, entry.title.clone())));
        let cover = self.cover.as_ref();
        let info = ComicInfo {
            parts: parts.collect(),
            cover: cover.and_then(|cover| pages.iter().position(|(_, file)| file == cover)),
            title: self.title,
            number: None,
            volume: self.number,
            direction: self.direction,
        };
        let pages: Vec<String> = pages.into_iter().map(|(_, file)| file).collect();
        self.archive.with_pages(&pages, info)
    }
}

#[cfg(test)]
pub mod tests;
