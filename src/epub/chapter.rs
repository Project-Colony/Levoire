//! A chapter as paragraphs, headings, pictures and what else a page of a novel
//! has. The document is read once, from its start to its end, without calling
//! itself: tags in tags without end cannot stop the program.

use super::budget::Budget;
use super::markup::{Tag, Token, tokens};
use super::package::target;
use super::sheet::{Align, Element, Raise, Sheet};
use crate::archive::BookError;
use crate::picture::PageError;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;

/// Elements further inside than this keep their words and nothing else.
const DEEPEST: usize = 64;
/// The longest paragraph, in bytes. A longer one is cut between two words: each
/// is laid out whole, and one of a million letters would stop the window.
const LONGEST: usize = 16_000;
/// How far to the right lists and quotes go.
const MOST_STEPS: u8 = 6;
/// The most paragraphs of a chapter. Each has a place in the window, even with one
/// letter in it.
const MOST_BLOCKS: usize = 200_000;
/// The style sheets that a document can name, and the classes of an element.
const MOST_SHEETS: usize = 64;
const MOST_CLASSES: usize = 32;
/// Between the cells of a table, whose rows are written as lines.
const BETWEEN_CELLS: &str = " · ";
/// A table with more paragraphs than this in a cell only gives its shape to a
/// page: its cells are read one after the other.
const MOST_IN_A_CELL: usize = 3;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    /// Its file in the archive.
    pub file: String,
    /// Why it cannot be read, when it cannot.
    pub problem: Option<PageError>,
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    /// The places that links go to.
    pub anchors: HashMap<String, Anchor>,
    /// The book keeps it out of the order of reading: only a link goes there.
    pub is_extra: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
    /// Every part of the text, one after the other.
    pub runs: Vec<Run>,
    pub align: Align,
    /// How many lists and quotes it is in.
    pub steps: u8,
    pub is_quoted: bool,
    /// The author left an empty line before it.
    pub has_gap: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    /// From 1, the largest, to 6.
    Heading(u8),
    /// The first paragraph of an item of a list, with its number or its dot.
    Item(String),
    Picture {
        file: String,
        /// What to say in its place.
        words: String,
    },
    /// Between two scenes: a sign such as `***`, or no text for a line.
    Break,
    /// Its spaces and its lines count.
    Code,
    /// A row of a table.
    Row,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub look: Look,
    /// Its rank in the links of the chapter.
    pub link: Option<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// Above the line in a printed book, or under it. The digits have signs of
    /// their own for that, and are not small.
    pub small: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub to: To,
    /// The book says that it goes to a note.
    pub is_note: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    Inside {
        file: String,
        anchor: String,
    },
    /// An address. Levoire never opens it.
    Outside(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    pub block: usize,
    /// The place in its text, in bytes.
    pub at: usize,
    /// The block after the last one of the element that has this name.
    pub end: usize,
}

impl Block {
    pub fn picture(file: String, words: String, steps: u8) -> Self {
        Self {
            kind: Kind::Picture { file, words },
            text: String::new(),
            runs: Vec::new(),
            align: Align::Center,
            steps,
            is_quoted: false,
            has_gap: false,
        }
    }
}

/// The files that a document asks for, before it can be read. Each comes once.
pub fn style_sheets(file: &str, document: &str) -> Vec<String> {
    let mut sheets: Vec<String> = Vec::new();
    for token in tokens(document) {
        if sheets.len() == MOST_SHEETS {
            break;
        }
        match token {
            Token::Open(tag) if tag.name == "link" && tag.has_word("rel", "stylesheet") => {
                let link = tag.get("href").and_then(|link| target(file, &link));
                let link = link.map(|(file, _)| file);
                sheets.extend(link.filter(|link| !sheets.contains(link)));
            }
            Token::Open(tag) if tag.name == "body" => break,
            Token::Close(name) if name == "head" => break,
            _ => {}
        }
    }
    sheets
}

/// Reads the document `file`, whose style sheets are in `sheet`. An error when it
/// takes more than what is left for the whole book.
pub fn read(
    file: &str,
    document: &str,
    sheet: Sheet,
    budget: &mut Budget<'_>,
) -> Result<Chapter, BookError> {
    let mut reader = Reader {
        file,
        sheet,
        budget,
        is_too_large: false,
        chapter: Chapter {
            file: file.to_string(),
            ..Chapter::default()
        },
        path: Vec::new(),
        open: Vec::new(),
        too_deep: 0,
        draft: Draft::default(),
        marker: None,
        has_gap: false,
        is_style: false,
        initial: None,
        row: None,
        note: None,
        names: Vec::new(),
        notes: Vec::new(),
        names_of_notes: Vec::new(),
    };
    for token in tokens(document) {
        reader.budget.go_on()?;
        if reader.is_too_large {
            return Err(BookError::TooLarge);
        }
        match token {
            Token::Open(tag) => reader.enter(&tag),
            Token::Close(name) => reader.leave(&name),
            Token::Text(text) => reader.text(&text),
        }
    }
    while !reader.open.is_empty() {
        reader.close_last();
    }
    reader.end_block();
    reader.add_notes();
    if reader.is_too_large {
        return Err(BookError::TooLarge);
    }
    Ok(reader.chapter)
}

/// The tags that start a new line.
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "center",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
    "caption",
];
/// The tags that have nothing inside, closed or not.
const EMPTY: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "image", "img", "input", "link", "meta", "param",
    "source", "track", "wbr",
];
/// What cannot be read on a page.
const UNSEEN: &[&str] = &[
    "audio", "button", "canvas", "head", "iframe", "noscript", "object", "rp", "script", "select",
    "style", "svg", "template", "textarea", "title", "video",
];

/// An element that is open.
struct Open {
    look: Look,
    link: Option<usize>,
    kind: Kind,
    align: Align,
    steps: u8,
    is_quoted: bool,
    is_hidden: bool,
    id: Option<String>,
    /// The number of the next item, in a list that has numbers.
    next: Option<u32>,
    raise: Raise,
}

/// The drawing of a letter, until what follows says whether it starts a word.
struct Initial {
    /// The letter.
    words: String,
    file: String,
}

/// A row of a table.
struct Row {
    /// Its first block, and the first one of each cell.
    start: usize,
    cells: Vec<usize>,
    /// Its first name in [`Reader::names`].
    names: usize,
}

/// A note that is written in the middle of the text.
struct Note {
    start: usize,
    names: usize,
    /// How many elements are open around it.
    depth: usize,
}

#[derive(Default)]
struct Draft {
    text: String,
    runs: Vec<Run>,
    kind: Option<Kind>,
    align: Option<Align>,
    steps: u8,
    is_quoted: bool,
}

struct Reader<'a, 'b> {
    file: &'a str,
    sheet: Sheet,
    budget: &'a mut Budget<'b>,
    is_too_large: bool,
    chapter: Chapter,
    /// The elements that are open, for the style sheet.
    path: Vec<Element>,
    open: Vec<Open>,
    too_deep: usize,
    draft: Draft,
    /// The dot or the number that the next paragraph starts with.
    marker: Option<String>,
    has_gap: bool,
    is_style: bool,
    initial: Option<Initial>,
    row: Option<Row>,
    note: Option<Note>,
    /// The names of places given since the row or the note started: they move with
    /// it.
    names: Vec<String>,
    /// The notes that were in the middle of the text. They go to the end of the
    /// chapter. Their names have the place of their note among `notes`, and the one
    /// where it started in the chapter.
    notes: Vec<Block>,
    names_of_notes: Vec<(String, usize, usize)>,
}

impl Reader<'_, '_> {
    /// Takes memory from what is left for the book.
    fn spend(&mut self, bytes: usize) {
        self.is_too_large |= !self.budget.take(bytes);
    }

    fn add_block(&mut self, block: Block) {
        let words = match &block.kind {
            Kind::Picture { file, words } => file.len() + words.len(),
            _ => 0,
        };
        // With its place in the book and in the window.
        self.spend(size_of::<Block>() + 64 + words);
        self.is_too_large |= self.chapter.blocks.len() + self.notes.len() >= MOST_BLOCKS;
        if !self.is_too_large {
            self.chapter.blocks.push(block);
        }
    }

    fn enter(&mut self, tag: &Tag<'_>) {
        let name = tag.name.as_str();
        self.is_style = name == "style" && !tag.is_closed;
        self.close_before(name);
        let is_hidden = self.open.last().is_some_and(|open| open.is_hidden);
        // The picture of a cover is often the only thing in a drawing.
        let is_drawing = name == "image" || name == "svg";
        if is_hidden && !is_drawing {
            self.push(tag);
            return;
        }
        if BLOCKS.contains(&name) {
            self.end_block();
        }
        match name {
            "br" => self.line_break(),
            "hr" => {
                self.end_block();
                self.add_break(String::new());
            }
            "img" | "image" => self.picture(tag),
            "tr" => {
                self.row = Some(Row {
                    start: self.chapter.blocks.len(),
                    cells: Vec::new(),
                    names: self.names.len(),
                });
            }
            "td" | "th" => {
                let start = self.chapter.blocks.len();
                if let Some(row) = &mut self.row {
                    row.cells.push(start);
                }
            }
            "aside" if self.can_put_aside(tag) => {
                self.note = Some(Note {
                    start: self.chapter.blocks.len(),
                    names: self.names.len(),
                    depth: self.open.len(),
                });
            }
            _ => {}
        }
        self.push(tag);
        match name {
            "li" => {
                let list = self.open.iter_mut().rev().nth(1);
                let number = list.and_then(|list| list.next.as_mut());
                self.marker = Some(match number {
                    Some(next) => {
                        let number = *next;
                        *next = next.saturating_add(1);
                        format!("{number}.")
                    }
                    None => "•".into(),
                });
            }
            // Beside the word it helps to read.
            "rt" => self.write("("),
            "q" => self.write("“"),
            _ => {}
        }
    }

    /// HTML lets these elements end where the next one starts.
    fn close_before(&mut self, name: &str) {
        let (ended, inside): (&[&str], &[&str]) = match name {
            "li" => (&["li"], &["ul", "ol"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            "tr" => (&["tr"], &["table"]),
            "td" | "th" => (&["td", "th"], &["tr", "table"]),
            _ if BLOCKS.contains(&name) => (&["p"], &["table", "li", "blockquote", "div"]),
            _ => return,
        };
        let names = self.path.iter().rev().map(|element| element.name.as_str());
        let mut names = names.take_while(|name| !inside.contains(name));
        if let Some(name) = names.find(|name| ended.contains(name)) {
            let name = name.to_string();
            self.leave(&name);
        }
    }

    fn push(&mut self, tag: &Tag<'_>) {
        let id = tag.get("id").or_else(|| {
            let is_anchor = tag.name == "a";
            is_anchor.then(|| tag.get("name")).flatten()
        });
        if let Some(id) = &id {
            let block = self.chapter.blocks.len();
            let anchor = Anchor {
                block,
                at: self.draft.text.len(),
                end: block + 1,
            };
            self.spend(2 * size_of::<(String, Anchor)>() + id.len());
            if let Entry::Vacant(place) = self.chapter.anchors.entry(id.clone()) {
                place.insert(anchor);
                if self.row.is_some() || self.note.is_some() {
                    self.names.push(id.clone());
                }
            }
        }
        if tag.is_closed || EMPTY.contains(&tag.name.as_str()) {
            return;
        }
        if self.open.len() >= DEEPEST {
            self.too_deep += 1;
            return;
        }
        let classes = tag.get("class").unwrap_or_default();
        self.path.push(Element {
            name: tag.name.clone(),
            id: id.clone().unwrap_or_default(),
            classes: {
                let classes = classes.split_whitespace().take(MOST_CLASSES);
                classes.map(String::from).collect()
            },
        });
        let open = self.opened(tag, id);
        self.open.push(open);
    }

    /// What an element is, in the one it is in.
    fn opened(&mut self, tag: &Tag<'_>, id: Option<String>) -> Open {
        let mut open = match self.open.last() {
            Some(around) => Open {
                kind: around.kind.clone(),
                id,
                next: None,
                ..*around
            },
            None => Open {
                look: Look::default(),
                link: None,
                kind: Kind::Paragraph,
                align: Align::Usual,
                steps: 0,
                is_quoted: false,
                is_hidden: false,
                id,
                next: None,
                raise: Raise::No,
            },
        };
        let is_seen = !open.is_hidden;
        let look = &mut open.look;
        match tag.name.as_str() {
            "b" | "strong" => look.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => look.italic = true,
            "code" | "tt" | "kbd" | "samp" => look.code = true,
            "sup" => open.raise = Raise::Up,
            "sub" => open.raise = Raise::Down,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                open.kind = Kind::Heading(tag.name.as_bytes()[1] - b'0');
            }
            "p" | "div" if matches!(open.kind, Kind::Row) => open.kind = Kind::Paragraph,
            "pre" => {
                open.kind = Kind::Code;
                look.code = true;
            }
            "tr" => open.kind = Kind::Row,
            "th" | "dt" => look.bold = true,
            "center" => open.align = Align::Center,
            "ul" | "ol" | "dd" => {
                open.steps = (open.steps + 1).min(MOST_STEPS);
                let first = tag.get("start").and_then(|start| start.parse().ok());
                open.next = (tag.name == "ol").then_some(first.unwrap_or(1));
            }
            "blockquote" => {
                open.steps = (open.steps + 1).min(MOST_STEPS);
                open.is_quoted = true;
            }
            "a" => {
                open.link = self.link(tag).or(open.link);
                if has_role(tag, &["noteref"]) {
                    open.raise = Raise::Up;
                }
            }
            _ => {}
        }
        match tag.get("align").as_deref() {
            Some("center") => open.align = Align::Center,
            Some("right") => open.align = Align::Right,
            _ => {}
        }
        let inline = tag.get("style");
        let tries = &mut self.budget.tries;
        let change = self.sheet.change(&self.path, inline.as_deref(), tries);
        open.look.bold = change.bold.unwrap_or(open.look.bold);
        open.look.italic = change.italic.unwrap_or(open.look.italic);
        open.align = change.align.unwrap_or(open.align);
        open.raise = change.raise.unwrap_or(open.raise);
        open.look.small = open.raise != Raise::No;
        open.is_hidden |= change.hidden == Some(true)
            || UNSEEN.contains(&tag.name.as_str())
            || tag.get("hidden").is_some();
        // Books hide the notes that a reader has to show.
        if tag.name == "aside" && is_note(tag) {
            open.is_hidden = !is_seen;
        }
        open
    }

    fn link(&mut self, tag: &Tag<'_>) -> Option<usize> {
        let link = tag.get("href")?;
        let to = match target(self.file, &link) {
            Some((file, anchor)) => To::Inside { file, anchor },
            None => To::Outside(link.trim().to_string()),
        };
        let length = match &to {
            To::Inside { file, anchor } => file.len() + anchor.len(),
            To::Outside(address) => address.len(),
        };
        self.spend(size_of::<Link>() + length);
        let is_note = has_role(tag, &["noteref"]);
        self.chapter.links.push(Link { to, is_note });
        Some(self.chapter.links.len() - 1)
    }

    fn leave(&mut self, name: &str) {
        self.is_style = false;
        if name == "br" {
            self.line_break();
        }
        if self.too_deep > 0 {
            self.too_deep -= 1;
            if BLOCKS.contains(&name) {
                self.end_block();
            }
            return;
        }
        let Some(at) = self.path.iter().rposition(|element| element.name == name) else {
            return;
        };
        while self.open.len() > at {
            self.close_last();
        }
    }

    fn close_last(&mut self) {
        let is_hidden = self.open.last().is_some_and(|open| open.is_hidden);
        let name = self.path.last().map(|element| element.name.clone());
        let name = name.unwrap_or_default();
        if !is_hidden {
            match name.as_str() {
                "rt" => self.write(")"),
                "q" => self.write("”"),
                _ => {}
            }
        }
        self.path.pop();
        let Some(open) = self.open.pop() else {
            return;
        };
        if BLOCKS.contains(&name.as_str()) {
            self.end_block();
            // An empty item has nothing to put it in front of.
            if name == "li" {
                self.marker = None;
            }
            if name == "tr" {
                self.join_row();
            }
        }
        if let Some(anchor) = open.id.and_then(|id| self.chapter.anchors.get_mut(&id)) {
            let end = self.chapter.blocks.len() + usize::from(!self.draft.text.is_empty());
            anchor.end = end.max(anchor.block + 1);
        }
        if self
            .note
            .as_ref()
            .is_some_and(|note| note.depth == self.open.len())
        {
            self.put_note_aside();
        }
        if self.row.is_none() && self.note.is_none() {
            self.names.clear();
        }
    }

    /// A row is one line, whatever its cells are made of: many programs put a
    /// paragraph in each.
    fn join_row(&mut self) {
        let Some(row) = self.row.take() else {
            return;
        };
        let blocks = &self.chapter.blocks[row.start..];
        let ends = row.cells.iter().skip(1).copied();
        let ends = ends.chain([self.chapter.blocks.len()]);
        let cells = row.cells.iter().zip(ends).map(|(start, end)| end - start);
        let cells: Vec<usize> = cells.filter(|length| *length > 0).collect();
        let is_line = |block: &Block| matches!(block.kind, Kind::Paragraph | Kind::Row);
        let length: usize = blocks.iter().map(|block| block.text.len()).sum();
        let is_row = cells.len() > 1
            && cells.iter().all(|length| *length <= MOST_IN_A_CELL)
            && cells.iter().sum::<usize>() == blocks.len()
            && blocks.iter().all(is_line)
            && length <= LONGEST;
        if !is_row {
            return;
        }
        let mut blocks = self.chapter.blocks.split_off(row.start).into_iter();
        let mut starts = Vec::new();
        let mut line = Draft::default();
        let (mut steps, mut is_quoted, mut has_gap) = (0, false, false);
        for length in cells {
            let mut between = BETWEEN_CELLS;
            for block in blocks.by_ref().take(length) {
                if starts.is_empty() {
                    (steps, is_quoted, has_gap) = (block.steps, block.is_quoted, block.has_gap);
                } else {
                    line.add(between, Look::default(), None);
                }
                between = " ";
                starts.push(line.text.len());
                for run in block.runs {
                    line.add(&block.text[run.range], run.look, run.link);
                }
            }
        }
        for name in &self.names[row.names..] {
            if let Some(anchor) = self.chapter.anchors.get_mut(name)
                && let Some(index) = anchor.block.checked_sub(row.start)
            {
                let start = starts.get(index).map(|start| start + anchor.at);
                anchor.at = start.unwrap_or(line.text.len());
                anchor.block = row.start;
                anchor.end = row.start + 1;
            }
        }
        self.chapter.blocks.push(Block {
            kind: Kind::Row,
            text: line.text,
            runs: line.runs,
            align: Align::Usual,
            steps,
            is_quoted,
            has_gap,
        });
    }

    fn can_put_aside(&self, tag: &Tag<'_>) -> bool {
        let is_open = !tag.is_closed && self.open.len() < DEEPEST;
        is_open && self.note.is_none() && is_note(tag)
    }

    /// The note that ends goes out of the text around it, which goes on.
    fn put_note_aside(&mut self) {
        let Some(note) = self.note.take() else {
            return;
        };
        let place = self.notes.len();
        let blocks = &mut self.chapter.blocks;
        self.notes
            .extend(blocks.drain(note.start.min(blocks.len())..));
        let names = self.names.drain(note.names..);
        self.names_of_notes
            .extend(names.map(|name| (name, place, note.start)));
        self.has_gap = false;
        // One that never ended in the note is not in the text any more.
        self.row = None;
    }

    /// The notes that were in the middle of the text, at the end of the chapter as
    /// in a printed book. A search finds them there, and none is lost.
    fn add_notes(&mut self) {
        if self.notes.is_empty() {
            return;
        }
        if !self.chapter.blocks.is_empty() {
            self.add_break(String::new());
        }
        let first = self.chapter.blocks.len();
        for (name, place, start) in std::mem::take(&mut self.names_of_notes) {
            if let Some(anchor) = self.chapter.anchors.get_mut(&name) {
                anchor.block = first + place + anchor.block.saturating_sub(start);
                anchor.end = first + place + anchor.end.saturating_sub(start);
            }
        }
        self.chapter.blocks.append(&mut self.notes);
    }

    // The words.

    fn text(&mut self, text: &str) {
        if self.is_style {
            self.sheet.read(text);
            return;
        }
        if self.open.last().is_some_and(|open| open.is_hidden) {
            return;
        }
        if let Some(first) = text.chars().next() {
            self.settle_initial(first.is_alphabetic() || matches!(first, '\'' | '’'));
        }
        if matches!(self.open.last(), Some(open) if open.kind == Kind::Code) {
            let lines = text.replace('\t', "    ");
            let is_kept = |c: &char| *c == '\n' || !c.is_control();
            self.write(&lines.chars().filter(is_kept).collect::<String>());
            return;
        }
        // Spaces and lines of the file are one space.
        let mut words = String::with_capacity(text.len());
        for character in text.chars() {
            match character {
                ' ' | '\t' | '\n' | '\r' | '\u{c}' => {
                    let last = words
                        .chars()
                        .next_back()
                        .or(self.draft.text.chars().next_back());
                    if last.is_some_and(|last| last != ' ' && last != '\n') {
                        words.push(' ');
                    }
                }
                // A word can be cut there, but iced would not write the hyphen.
                '\u{ad}' => {}
                // They would start a line, and the places in the text would shift.
                '\u{2028}' | '\u{2029}' | '\u{85}' => words.push(' '),
                character if character.is_control() => {}
                character => words.push(character),
            }
        }
        self.write(&words);
    }

    fn write(&mut self, words: &str) {
        if words.is_empty() {
            return;
        }
        self.settle_initial(false);
        let raise = self.open.last().map_or(Raise::No, |open| open.raise);
        let raised = raised(words, raise);
        let (mut look, link) = match self.open.last() {
            Some(open) => {
                if self.draft.text.is_empty() {
                    self.draft.kind = Some(open.kind.clone());
                    self.draft.align = Some(open.align);
                    self.draft.steps = open.steps;
                    self.draft.is_quoted = open.is_quoted;
                }
                (open.look, open.link)
            }
            None => Default::default(),
        };
        look.small &= raised.is_none();
        let words = raised.as_deref().unwrap_or(words);
        let is_new = self.draft.add(words, look, link);
        self.spend(words.len() + if is_new { size_of::<Run>() } else { 0 });
    }

    fn line_break(&mut self) {
        self.settle_initial(false);
        let length = self.draft.text.trim_end_matches(' ').len();
        if length == 0 {
            // An empty line that the author put there.
            self.has_gap |= !self.chapter.blocks.is_empty();
            return;
        }
        self.draft.cut(length);
        self.write("\n");
    }

    fn picture(&mut self, tag: &Tag<'_>) {
        self.settle_initial(false);
        let link = tag.get("src").or_else(|| tag.get("href"));
        let words = tag.get("alt").unwrap_or_default().trim().to_string();
        let Some((file, _)) = link.and_then(|link| target(self.file, &link)) else {
            return;
        };
        let is_first = !self.draft.text.contains(char::is_alphanumeric);
        let mut letters = words.chars();
        let is_letter = letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none();
        if is_first && is_letter {
            self.initial = Some(Initial { words, file });
            return;
        }
        self.add_picture(file, words);
    }

    /// The first letter of a chapter is sometimes a drawing. It is one when a word
    /// goes on right after it. Otherwise, it is a picture with a short name.
    fn settle_initial(&mut self, is_in_a_word: bool) {
        let Some(initial) = self.initial.take() else {
            return;
        };
        if is_in_a_word {
            self.write(&initial.words);
        } else {
            self.add_picture(initial.file, initial.words);
        }
    }

    fn add_picture(&mut self, file: String, words: String) {
        self.end_block();
        let steps = self.open.last().map_or(0, |open| open.steps);
        self.add_block(Block::picture(file, words, steps));
        self.has_gap = false;
    }

    // The paragraphs.

    fn add_break(&mut self, text: String) {
        let runs = Vec::from_iter((!text.is_empty()).then(|| Run {
            range: 0..text.len(),
            look: Look::default(),
            link: None,
        }));
        self.add_block(Block {
            kind: Kind::Break,
            text,
            runs,
            align: Align::Center,
            steps: 0,
            is_quoted: false,
            has_gap: false,
        });
        self.has_gap = false;
    }

    fn end_block(&mut self) {
        self.settle_initial(false);
        let mut draft = std::mem::take(&mut self.draft);
        let is_code = draft.kind == Some(Kind::Code);
        if is_code {
            // The line that follows the tag does not count.
            draft.cut_start(draft.text.len() - draft.text.trim_start_matches('\n').len());
        }
        draft.cut(draft.text.trim_end_matches([' ', '\n']).len());
        let is_blank = |c: char| c.is_whitespace();
        if draft.text.trim_matches(is_blank).is_empty() {
            self.has_gap |= !draft.text.is_empty() && !self.chapter.blocks.is_empty();
            return;
        }
        if is_scene_break(&draft.text) {
            let sign = draft.text.trim_matches(is_blank).to_string();
            self.add_break(sign);
            return;
        }
        let kind = match (draft.kind.unwrap_or(Kind::Paragraph), self.marker.take()) {
            (Kind::Paragraph, Some(marker)) => Kind::Item(marker),
            (kind, _) => kind,
        };
        draft.text.shrink_to_fit();
        draft.runs.shrink_to_fit();
        let blocks = pieces(Block {
            kind,
            text: draft.text,
            runs: draft.runs,
            align: draft.align.unwrap_or(Align::Usual),
            steps: draft.steps,
            is_quoted: draft.is_quoted,
            has_gap: std::mem::take(&mut self.has_gap),
        });
        for block in blocks {
            self.add_block(block);
        }
    }
}

/// Whether an element has one of these parts in the book, in either of the ways to
/// say it.
fn has_role(tag: &Tag<'_>, roles: &[&str]) -> bool {
    let mut roles = roles.iter();
    roles.any(|role| tag.has_word("type", role) || tag.has_word("role", &format!("doc-{role}")))
}

fn is_note(tag: &Tag<'_>) -> bool {
    has_role(tag, &["footnote", "endnote", "rearnote"])
}

/// Digits have signs of their own above the line and under it.
fn raised(words: &str, raise: Raise) -> Option<String> {
    let signs: [char; 10] = match raise {
        Raise::No => return None,
        Raise::Up => ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'],
        Raise::Down => ['₀', '₁', '₂', '₃', '₄', '₅', '₆', '₇', '₈', '₉'],
    };
    let digits = words.chars().map(|letter| letter.to_digit(10));
    digits
        .map(|digit| Some(signs[digit? as usize]))
        .collect::<Option<String>>()
}

impl Draft {
    /// Adds words at the end. True when they are not like the ones before.
    fn add(&mut self, words: &str, look: Look, link: Option<usize>) -> bool {
        let start = self.text.len();
        self.text.push_str(words);
        let range = start..self.text.len();
        match self.runs.last_mut() {
            Some(run) if run.look == look && run.link == link => {
                run.range.end = range.end;
                false
            }
            _ => {
                self.runs.push(Run { range, look, link });
                true
            }
        }
    }

    /// Keeps this many bytes.
    fn cut(&mut self, length: usize) {
        self.text.truncate(length);
        while self.runs.pop_if(|run| run.range.start >= length).is_some() {}
        if let Some(run) = self.runs.last_mut() {
            run.range.end = run.range.end.min(length);
        }
    }

    fn cut_start(&mut self, length: usize) {
        self.text.drain(..length);
        self.runs.retain_mut(|run| {
            run.range.start = run.range.start.saturating_sub(length);
            run.range.end = run.range.end.saturating_sub(length);
            !run.range.is_empty()
        });
    }
}

/// A paragraph that is too long, in several.
fn pieces(block: Block) -> Vec<Block> {
    if block.text.len() <= LONGEST {
        return vec![block];
    }
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut runs = block.runs.iter().peekable();
    while start < block.text.len() {
        let most = block.text.floor_char_boundary(start + LONGEST);
        let end = if most == block.text.len() {
            most
        } else {
            let space = block.text[start..most].rfind(' ');
            space.map_or(most, |space| start + space + 1)
        };
        let mut own = Vec::new();
        while let Some(run) = runs.peek().filter(|run| run.range.start < end) {
            let range = run.range.start.max(start) - start..run.range.end.min(end) - start;
            let goes_on = run.range.end > end;
            own.push(Run {
                range,
                ..(*run).clone()
            });
            if goes_on {
                break;
            }
            runs.next();
        }
        pieces.push(Block {
            kind: match &block.kind {
                Kind::Item(_) if start > 0 => Kind::Paragraph,
                kind => kind.clone(),
            },
            text: block.text[start..end].to_string(),
            runs: own,
            has_gap: block.has_gap && start == 0,
            ..block
        });
        start = end;
    }
    pieces
}

/// A line of signs between two scenes: "***", "* * *", "- - -".
fn is_scene_break(text: &str) -> bool {
    const SIGNS: &str = "*⁂◆◇★☆❖✦✻❦#~•■□●○";
    const DASHES: &str = "-_\u{2013}\u{2014}=";
    let mut count = (0, 0);
    for character in text.chars().filter(|character| !character.is_whitespace()) {
        if SIGNS.contains(character) {
            count.0 += 1;
        } else if DASHES.contains(character) {
            count.1 += 1;
        } else {
            return false;
        }
    }
    count.0 > 0 || count.1 > 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(document: &str) -> Chapter {
        tried(document).unwrap()
    }

    fn tried(document: &str) -> Result<Chapter, BookError> {
        let is_wanted = || true;
        let budget = &mut Budget::new(&is_wanted);
        read("OEBPS/a.xhtml", document, Sheet::default(), budget)
    }

    /// Each block with a letter for its kind.
    fn told(document: &str) -> Vec<String> {
        let blocks = chapter(document).blocks.into_iter();
        blocks
            .map(|block| match &block.kind {
                Kind::Paragraph => format!("p {}", block.text),
                Kind::Heading(level) => format!("h{level} {}", block.text),
                Kind::Item(marker) => format!("{} {marker} {}", block.steps, block.text),
                Kind::Picture { file, words } => format!("[{file}|{words}]"),
                Kind::Break => format!("--{}", block.text),
                Kind::Code => format!("code {}", block.text),
                Kind::Row => format!("row {}", block.text),
            })
            .collect()
    }

    /// The parts of the first block that have a look.
    fn looks(document: &str) -> Vec<(String, Look)> {
        let chapter = chapter(document);
        let block = &chapter.blocks[0];
        let runs = block.runs.iter().filter(|run| run.look != Look::default());
        runs.map(|run| (block.text[run.range.clone()].to_string(), run.look))
            .collect()
    }

    #[test]
    fn a_chapter_becomes_headings_and_paragraphs() {
        assert_eq!(
            told(
                "<html><head><title>No</title></head><body><h1>Un\n  titre</h1>
                <div>Avant <p>Le  <b>vent</b>\n souffle.</p> après</div><p> </p><p>Fin<br/>là</p>
                <script>if (a < b) { x() }</script></body></html>"
            ),
            [
                "h1 Un titre",
                "p Avant",
                "p Le vent souffle.",
                "p après",
                "p Fin\nlà"
            ]
        );
    }

    #[test]
    fn lists_quotes_and_tables_are_lines() {
        assert_eq!(
            told(
                "<ol start='3'><li>Trois<ul><li>dedans<li>encore</ul><li><p>Quatre</p><p>suite</p></ol>
                <table><tr><th>A</th><td>1</td></tr><tr><td><p>x</p></td></tr></table>
                <pre>\nun\n  deux\n</pre><p>漢<ruby>字<rp>(</rp><rt>じ</rt><rp>)</rp></ruby></p>"
            ),
            [
                "1 3. Trois", "2 • dedans", "2 • encore", "1 4. Quatre", "p suite", "row A · 1",
                "p x", "code un\n  deux", "p 漢字(じ)"
            ]
        );
        let quoted = chapter("<blockquote><p>Mot</p></blockquote><p>Hors</p>");
        assert!(quoted.blocks[0].is_quoted && quoted.blocks[0].steps == 1);
        assert!(!quoted.blocks[1].is_quoted && quoted.blocks[1].steps == 0);
    }

    /// Calibre and Word write a paragraph in each cell.
    #[test]
    fn a_row_is_a_line_whatever_its_cells_hold() {
        let table = "<p>Avant</p><table><tr><td><p>Nom</p></td><td><div><b>Âge</b></div></td></tr>
            <tr id='r'><td><p id='a'>Ada</p><p>Lovelace</p></td><td></td>
            <td><p id='n'>36<a href='#x'>*</a></p></td></tr></table><p id='z'>Après</p>";
        assert_eq!(
            told(table),
            [
                "p Avant",
                "row Nom · Âge",
                "row Ada Lovelace · 36*",
                "p Après"
            ]
        );
        let chapter = chapter(table);
        let place = |name: &str| {
            let anchor = chapter.anchors[name];
            let text = &chapter.blocks[anchor.block].text;
            (anchor.block, &text[anchor.at..], anchor.end)
        };
        assert_eq!(place("r"), (2, "Ada Lovelace · 36*", 3));
        assert_eq!(place("a"), (2, "Ada Lovelace · 36*", 3));
        assert_eq!(place("n"), (2, "36*", 3));
        assert_eq!(place("z"), (3, "Après", 4));
        let bold = chapter.blocks[1].runs.iter().find(|run| run.look.bold);
        let bold = bold.unwrap().range.clone();
        assert_eq!(&chapter.blocks[1].text[bold], "Âge");

        // A table that only gives its shape to the page keeps its paragraphs.
        assert_eq!(
            told("<table><tr><td>1</td><td><h2>Un</h2><p>Texte.</p></td></tr></table>"),
            ["row 1", "h2 Un", "p Texte."]
        );
        let page = "<p>Un</p>".repeat(5);
        let page = format!("<table><tr><td>1</td><td>{page}</td></tr></table>");
        assert_eq!(told(&page).len(), 6);
        assert_eq!(
            told("<table><tr><td><p>Seul</p></td></tr></table>"),
            ["p Seul"]
        );
        // Badly closed, and one in another.
        assert_eq!(
            told("<table><tr><td>a<td>b<tr><td>c<table><tr><td>d<td>e</table><td>f</table>"),
            ["row a · b", "row c", "row d · e", "row f"]
        );
    }

    /// The reader shows a note over the page, so it does not cut the text.
    #[test]
    fn a_note_in_the_middle_of_the_text_goes_to_its_end() {
        let body = "<p>Un<a epub:type='noteref' href='#n'>1</a>.</p>
            <aside epub:type='footnote' id='n' hidden=''><p id='in'>La note.</p><p>Suite.</p></aside>
            <p id='s'>Deux.</p><aside role='doc-footnote' id='m'>Autre.</aside><aside>Encart.</aside>";
        assert_eq!(
            told(body),
            [
                "p Un¹.",
                "p Deux.",
                "p Encart.",
                "--",
                "p La note.",
                "p Suite.",
                "p Autre."
            ]
        );
        let anchors = chapter(body).anchors;
        let place = |name: &str| (anchors[name].block, anchors[name].end);
        assert_eq!((place("n"), place("in")), ((4, 6), (4, 5)));
        assert_eq!((place("m"), place("s")), ((6, 7), (1, 2)));
        // A file of notes is what it was.
        let notes =
            "<aside id='a' epub:type='footnote'>A</aside><aside epub:type='footnote'>B</aside>";
        assert_eq!(told(notes), ["p A", "p B"]);
        // Tags that do not close, or that close something else.
        for odd in [
            "<aside epub:type='footnote'/><p>x</p>",
            "<table><tr><td><aside epub:type='footnote'><table><tr/><tr><td>x</aside></td></tr></table>",
            "<aside epub:type='footnote'><aside epub:type='footnote'>x</aside>",
        ] {
            let words: String = chapter(odd).blocks.iter().map(|b| b.text.clone()).collect();
            assert_eq!(words, "x", "{odd}");
        }
    }

    #[test]
    fn the_number_of_a_note_is_above_the_line() {
        let sheet = "<style>.r { vertical-align: super; font-size: .7em }</style>";
        let texts = |body: &str| told(&format!("{sheet}<p>{body}</p>"));
        assert_eq!(
            texts(
                "Mot<sup>12</sup>, mot<a epub:type='noteref' href='#n'><span>3</span></a>, H<sub>2</sub>O"
            ),
            ["p Mot¹², mot³, H₂O"]
        );
        assert_eq!(texts("Mot<span class='r'>4</span>."), ["p Mot⁴."]);
        // Other signs are only small.
        assert_eq!(texts("Le 1<sup>er</sup><sup>[1]</sup>"), ["p Le 1er[1]"]);
        let small = looks(&format!("{sheet}<p>Le 1<sup>er</sup> mot<sup>1</sup></p>"));
        assert_eq!(small.len(), 1, "{small:?}");
    }

    #[test]
    fn a_change_of_scene_is_seen_whatever_marks_it() {
        assert_eq!(
            told(
                "<p>a</p><hr/><p>* * *</p><p>-\u{2013}-</p><p>...</p><p>-</p><p>&nbsp;</p><p>b</p>"
            ),
            [
                "p a",
                "--",
                "--* * *",
                "---\u{2013}-",
                "p ...",
                "p -",
                "p b"
            ]
        );
        let blocks = chapter("<p>a</p><p>&nbsp;</p><p>b</p><p>c</p><br/><p>d</p>").blocks;
        let gaps: Vec<_> = blocks.iter().map(|block| block.has_gap).collect();
        assert_eq!(gaps, [false, true, false, true]);
    }

    #[test]
    fn pictures_stand_between_the_words() {
        assert_eq!(
            told(
                "<p>Avant <img src='../i/a.jpg' alt='Une carte'/> après</p><img src='http://x/y.png'/>
                <svg><title>non</title><image xlink:href='c.png'/></svg><p><img src='l.png' alt='L'/>es</p>"
            ),
            ["p Avant", "[i/a.jpg|Une carte]", "p après", "[OEBPS/c.png|]", "p Les"]
        );
    }

    /// Only a letter that a word goes on after is written in place of its drawing:
    /// a page, a map or a plate can have a name as short.
    #[test]
    fn a_picture_with_a_short_name_is_not_lost() {
        let picture = |alt: &str| format!("<img src='x.png' alt='{alt}'/>");
        for alt in ["1", "20", "IV", "L"] {
            assert_eq!(
                told(&format!("<div>{}</div><p>Texte</p>", picture(alt))),
                [format!("[OEBPS/x.png|{alt}]"), "p Texte".into()]
            );
        }
        let kept = |body: &str| told(&format!("<p>{body}</p>"));
        assert_eq!(
            kept(&format!("{}<span>’air</span>", picture("L"))),
            ["p L’air"]
        );
        assert_eq!(kept(&format!("« {}es »", picture("L"))), ["p « Les »"]);
        assert_eq!(
            kept(&format!("{} es", picture("L"))),
            ["[OEBPS/x.png|L]", "p es"]
        );
        assert_eq!(
            kept(&format!("Un {}u", picture("L"))),
            ["p Un", "[OEBPS/x.png|L]", "p u"]
        );
        assert_eq!(
            kept(&format!("{}<br/>x", picture("L")))[0],
            "[OEBPS/x.png|L]"
        );
    }

    #[test]
    fn words_keep_their_look() {
        let bold = Look {
            bold: true,
            ..Look::default()
        };
        let italic = Look {
            italic: true,
            ..Look::default()
        };
        let small = Look {
            small: true,
            ..Look::default()
        };
        assert_eq!(
            looks("<p>a <b>b</b> <i>c </i><sup>er</sup></p>"),
            [
                ("b".into(), bold),
                ("c ".into(), italic),
                ("er".into(), small)
            ]
        );
        let sheet = "<style>.i { font-style: italic } b { font-weight: normal } .x { display: none }</style>";
        assert_eq!(
            looks(&format!(
                "{sheet}<p>a <span class='i'>b</span><b>c</b><u class=x>d</u></p>"
            )),
            [("b".into(), italic)]
        );
        assert_eq!(
            told(&format!("{sheet}<p>a<u class=x>d<b>e</b></u>f</p>")),
            ["p af"]
        );
        // Tags closed in another order.
        assert_eq!(
            looks("<p><b>a <i>b</b> c</i> d</p>"),
            [
                ("a ".into(), bold),
                (
                    "b".into(),
                    Look {
                        italic: true,
                        ..bold
                    }
                )
            ]
        );
    }

    #[test]
    fn links_and_the_places_they_go_to_are_kept() {
        let chapter = chapter(
            "<p id='p'>Mot<a epub:type='noteref' href='#n'>1</a> et <a href='https://x.org/'>là</a>
            <a href='b.xhtml#z'>b</a></p><p>x<span id='s'>y</span></p>
            <aside id='n'><p>Une</p><p>note</p></aside><a name='old'/><p>Fin</p>",
        );
        assert_eq!(
            chapter.links,
            [
                Link {
                    to: To::Inside {
                        file: "OEBPS/a.xhtml".into(),
                        anchor: "n".into()
                    },
                    is_note: true
                },
                Link {
                    to: To::Outside("https://x.org/".into()),
                    is_note: false
                },
                Link {
                    to: To::Inside {
                        file: "OEBPS/b.xhtml".into(),
                        anchor: "z".into()
                    },
                    is_note: false
                },
            ]
        );
        let anchor = |name: &str| {
            let anchor = chapter.anchors[name];
            (anchor.block, anchor.at, anchor.end)
        };
        assert_eq!(anchor("p"), (0, 0, 1));
        assert_eq!(anchor("s"), (1, 1, 2));
        assert_eq!(anchor("n"), (2, 0, 4));
        assert_eq!(anchor("old"), (4, 0, 5));
        assert_eq!(chapter.blocks[0].runs[1].link, Some(0));
    }

    #[test]
    fn a_document_made_to_break_the_reader_is_only_long() {
        let deep = format!(
            "{}mot{}",
            "<div><b>".repeat(200_000),
            "</b></div>".repeat(200_000)
        );
        assert_eq!(told(&deep), ["p mot"]);
        assert_eq!(told(&"</p></div>".repeat(100_000)), [""; 0]);

        // A line cut again and again, after many looks.
        let cuts = format!(
            "<p>{}{}",
            "<i>a</i>b".repeat(200_000),
            "c<br/>".repeat(200_000)
        );
        assert!(told(&cuts).len() > 10);

        let long = chapter(&format!("<p>{}<b>fin</b></p>", "été ".repeat(20_000)));
        assert!(long.blocks.iter().all(|block| block.text.len() <= LONGEST));
        let words: String = long
            .blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect();
        assert_eq!(words, format!("{}fin", "été ".repeat(20_000)));
        let runs = &long.blocks.last().unwrap().runs;
        assert!(runs.last().unwrap().look.bold);
        let solid = chapter(&format!("<p>{}</p>", "é".repeat(30_000)));
        assert_eq!(solid.blocks.len(), 4);
    }

    /// The limit on the size of a document says nothing of what is made from it.
    #[test]
    fn what_is_made_from_a_document_has_a_limit() {
        let made = |tag: &str, times: usize| tried(&tag.repeat(times)).map(|it| it.blocks.len());
        assert_eq!(made("<p>a", MOST_BLOCKS), Ok(MOST_BLOCKS));
        assert_eq!(made("<p>a", MOST_BLOCKS + 1), Err(BookError::TooLarge));
        assert_eq!(made("<hr/>", MOST_BLOCKS * 2), Err(BookError::TooLarge));
        assert_eq!(
            made("<aside epub:type='footnote'>a</aside>", 250_000),
            Err(BookError::TooLarge)
        );

        // Each link has the name of the file again.
        let file = format!("{}.xhtml", "x".repeat(1_000));
        let is_wanted = || true;
        let budget = &mut Budget::new(&is_wanted);
        let links = "<a href='#'>a</a>".repeat(300_000);
        let read = read(&file, &links, Sheet::default(), budget);
        assert_eq!(read, Err(BookError::TooLarge));

        let budget = &mut Budget::new(&|| false);
        assert!(super::read("a", "<p>a", Sheet::default(), budget).is_err());
    }
}
