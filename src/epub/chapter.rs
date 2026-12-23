//! A chapter as paragraphs, headings, pictures and what else a page of a novel
//! has. The document is read once, from its start to its end, without calling
//! itself: tags in tags without end cannot stop the program.

use super::markup::{Tag, Token, tokens};
use super::package::target;
use super::sheet::{Align, Element, Sheet};
use crate::picture::PageError;
use std::collections::HashMap;
use std::ops::Range;

/// Elements further inside than this keep their words and nothing else.
const DEEPEST: usize = 64;
/// The longest paragraph, in bytes. A longer one is cut between two words: each
/// is laid out whole, and one of a million letters would stop the window.
const LONGEST: usize = 16_000;
/// How far to the right lists and quotes go.
const MOST_STEPS: u8 = 6;
/// Between the cells of a table, whose rows are written as lines.
const BETWEEN_CELLS: &str = " · ";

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
    /// The number of a note, above the line in a printed book.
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

/// The files that a document asks for, before it can be read.
pub fn style_sheets(file: &str, document: &str) -> Vec<String> {
    let mut sheets = Vec::new();
    for token in tokens(document) {
        match token {
            Token::Open(tag) if tag.name == "link" && tag.has_word("rel", "stylesheet") => {
                let link = tag.get("href").and_then(|link| target(file, &link));
                sheets.extend(link.map(|(file, _)| file));
            }
            Token::Open(tag) if tag.name == "body" => break,
            Token::Close(name) if name == "head" => break,
            _ => {}
        }
    }
    sheets
}

/// Reads the document `file`, whose style sheets are in `sheet`.
pub fn read(file: &str, document: &str, sheet: Sheet) -> Chapter {
    let mut reader = Reader {
        file,
        sheet,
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
    };
    for token in tokens(document) {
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
    reader.chapter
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
    "tfoot",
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

struct Reader<'a> {
    file: &'a str,
    sheet: Sheet,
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
}

impl Reader<'_> {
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
            "td" | "th" if !self.draft.text.is_empty() => self.write(BETWEEN_CELLS),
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
            self.chapter.anchors.entry(id.clone()).or_insert(anchor);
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
            classes: classes.split_whitespace().map(String::from).collect(),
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
            },
        };
        let look = &mut open.look;
        match tag.name.as_str() {
            "b" | "strong" => look.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => look.italic = true,
            "code" | "tt" | "kbd" | "samp" => look.code = true,
            "sup" | "sub" => look.small = true,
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
            "a" => open.link = self.link(tag).or(open.link),
            _ => {}
        }
        match tag.get("align").as_deref() {
            Some("center") => open.align = Align::Center,
            Some("right") => open.align = Align::Right,
            _ => {}
        }
        let change = self.sheet.change(&self.path, tag.get("style").as_deref());
        open.look.bold = change.bold.unwrap_or(open.look.bold);
        open.look.italic = change.italic.unwrap_or(open.look.italic);
        open.align = change.align.unwrap_or(open.align);
        open.is_hidden |= change.hidden == Some(true)
            || UNSEEN.contains(&tag.name.as_str())
            || tag.get("hidden").is_some();
        open
    }

    fn link(&mut self, tag: &Tag<'_>) -> Option<usize> {
        let link = tag.get("href")?;
        let to = match target(self.file, &link) {
            Some((file, anchor)) => To::Inside { file, anchor },
            None => To::Outside(link.trim().to_string()),
        };
        let is_note = tag.has_word("type", "noteref") || tag.has_word("role", "doc-noteref");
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
        }
        if let Some(anchor) = open.id.and_then(|id| self.chapter.anchors.get_mut(&id)) {
            let end = self.chapter.blocks.len() + usize::from(!self.draft.text.is_empty());
            anchor.end = end.max(anchor.block + 1);
        }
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
        let (look, link) = match self.open.last() {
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
        let start = self.draft.text.len();
        self.draft.text.push_str(words);
        let range = start..self.draft.text.len();
        match self.draft.runs.last_mut() {
            Some(run) if run.look == look && run.link == link => run.range.end = range.end,
            _ => self.draft.runs.push(Run { range, look, link }),
        }
    }

    fn line_break(&mut self) {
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
        let link = tag.get("src").or_else(|| tag.get("href"));
        let words = tag.get("alt").unwrap_or_default().trim().to_string();
        // The first letter of a chapter is sometimes a drawing.
        let is_letter =
            words.chars().count() <= 2 && words.chars().next().is_some_and(char::is_alphanumeric);
        if is_letter {
            self.write(&words);
            return;
        }
        let Some((file, _)) = link.and_then(|link| target(self.file, &link)) else {
            return;
        };
        self.end_block();
        let steps = self.open.last().map_or(0, |open| open.steps);
        self.chapter.blocks.push(Block::picture(file, words, steps));
        self.has_gap = false;
    }

    // The paragraphs.

    fn add_break(&mut self, text: String) {
        let runs = Vec::from_iter((!text.is_empty()).then(|| Run {
            range: 0..text.len(),
            look: Look::default(),
            link: None,
        }));
        self.chapter.blocks.push(Block {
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
        self.chapter.blocks.extend(pieces(Block {
            kind,
            text: draft.text,
            runs: draft.runs,
            align: draft.align.unwrap_or(Align::Usual),
            steps: draft.steps,
            is_quoted: draft.is_quoted,
            has_gap: std::mem::take(&mut self.has_gap),
        }));
    }
}

impl Draft {
    /// Keeps this many bytes.
    fn cut(&mut self, length: usize) {
        self.text.truncate(length);
        self.runs.retain_mut(|run| {
            run.range.end = run.range.end.min(length);
            !run.range.is_empty()
        });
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
        read("OEBPS/a.xhtml", document, Sheet::default())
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
            looks("<p>a <b>b</b> <i>c </i><sup>1</sup></p>"),
            [
                ("b".into(), bold),
                ("c ".into(), italic),
                ("1".into(), small)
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
}
