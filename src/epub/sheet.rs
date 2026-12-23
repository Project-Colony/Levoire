//! The little that Levoire takes from the style sheets of a book: what is bold,
//! in italics, centred, raised or hidden. The rest belongs to the reader.
//!
//! A crate reads the whole of CSS, but copies the rules of `a, b, c { }` for each
//! of its names: a small file can then fill the memory. Here a rule is five
//! answers, and there is a limit on the rules and on the time spent on them.

use std::collections::HashMap;
use std::sync::Arc;

/// More rules than the sheet of any book needs.
const MAX_RULES: usize = 5_000;
/// The longest path of names in a rule, and the most classes in one of them.
const MAX_PATH: usize = 32;
const MAX_CLASSES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// As the reader wants.
    Usual,
    Center,
    Right,
}

/// Whether letters stand above the line, as the number of a note, or under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Raise {
    No,
    Up,
    Down,
}

/// What a rule changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Change {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub align: Option<Align>,
    pub hidden: Option<bool>,
    pub raise: Option<Raise>,
}

impl Change {
    fn over(self, under: Self) -> Self {
        Self {
            bold: self.bold.or(under.bold),
            italic: self.italic.or(under.italic),
            align: self.align.or(under.align),
            hidden: self.hidden.or(under.hidden),
            raise: self.raise.or(under.raise),
        }
    }
}

/// An element with those it is in, the closest last.
#[derive(Debug, Clone, Default)]
pub struct Element {
    pub name: String,
    pub id: String,
    pub classes: Vec<String>,
}

/// `p.note#a`.
#[derive(Debug, Default)]
struct Simple {
    name: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    /// Right inside of the one before, and not anywhere in it.
    is_child: bool,
}

impl Simple {
    fn matches(&self, element: &Element) -> bool {
        self.name.as_ref().is_none_or(|name| *name == element.name)
            && self.id.as_ref().is_none_or(|id| *id == element.id)
            && self
                .classes
                .iter()
                .all(|class| element.classes.contains(class))
    }
}

#[derive(Debug)]
struct Rule {
    selector: Vec<Simple>,
    /// How precise it is: the identifiers, the classes, the names. The most
    /// precise one wins, then the last one.
    weight: (usize, usize, usize),
    change: Change,
}

/// The rules of a style sheet.
#[derive(Debug, Default)]
pub struct Rules {
    rules: Vec<Rule>,
    /// The rules by what they ask of the element itself.
    by_key: HashMap<String, Vec<usize>>,
}

/// All that has a say in a document: the files that it names, read once for all
/// the documents, then what it writes itself.
#[derive(Debug, Default)]
pub struct Sheet {
    shared: Vec<Arc<Rules>>,
    own: Rules,
}

impl Rules {
    pub fn of(text: &str) -> Self {
        let mut rules = Self::default();
        rules.read(text);
        rules
    }

    pub fn len(&self) -> usize {
        self.rules.len()
    }

    fn read(&mut self, text: &str) {
        let text = without_comments(text);
        let mut rest = text.as_str();
        while let Some((selectors, after)) = rest.split_once('{') {
            // `@import "x"; p` comes before the brace of `p`.
            let selectors = selectors
                .rsplit([';', '}'])
                .next()
                .unwrap_or_default()
                .trim();
            if selectors.starts_with('@') {
                rest = after_block(after);
                continue;
            }
            let (block, after) = after.split_once('}').unwrap_or((after, ""));
            rest = after;
            let change = change(block);
            if change == Change::default() {
                continue;
            }
            for selector in selectors.split(',') {
                if self.rules.len() == MAX_RULES {
                    return;
                }
                if let Some(selector) = parsed(selector) {
                    self.add(selector, change);
                }
            }
        }
    }

    fn add(&mut self, selector: Vec<Simple>, change: Change) {
        let Some(last) = selector.last() else {
            return;
        };
        let key = match (&last.id, last.classes.first(), &last.name) {
            (Some(id), ..) => format!("#{id}"),
            (None, Some(class), _) => format!(".{class}"),
            (None, None, Some(name)) => name.clone(),
            (None, None, None) => String::from("*"),
        };
        let count = |of: fn(&Simple) -> usize| selector.iter().map(of).sum();
        let weight = (
            count(|simple| usize::from(simple.id.is_some())),
            count(|simple| simple.classes.len()),
            count(|simple| usize::from(simple.name.is_some())),
        );
        self.by_key.entry(key).or_default().push(self.rules.len());
        self.rules.push(Rule {
            selector,
            weight,
            change,
        });
    }
}

impl Sheet {
    /// With the rules of these files, the last one over the others.
    pub fn new(shared: Vec<Arc<Rules>>) -> Self {
        Self {
            shared,
            own: Rules::default(),
        }
    }

    /// Adds rules that the document writes itself.
    pub fn read(&mut self, text: &str) {
        self.own.read(text);
    }

    /// What the sheets say of the last of these elements, and `inline`, its own
    /// `style`, over it. Each comparison costs one of the `tries` that are left.
    /// Without any, only `inline` counts.
    pub fn change(&self, elements: &[Element], inline: Option<&str>, tries: &mut u32) -> Change {
        let own = inline.map(change).unwrap_or_default();
        let Some(element) = elements.last() else {
            return own;
        };
        let classes = element.classes.iter().map(|class| format!(".{class}"));
        let keys = [format!("#{}", element.id), element.name.clone(), "*".into()];
        let keys: Vec<String> = keys.into_iter().chain(classes).collect();
        let shared = self.shared.iter().map(Arc::as_ref);
        let mut found = Vec::new();
        for (rank, rules) in shared.chain([&self.own]).enumerate() {
            if rules.rules.is_empty() {
                continue;
            }
            for key in &keys {
                *tries = tries.saturating_sub(1);
                for index in rules.by_key.get(key).into_iter().flatten() {
                    if *tries == 0 {
                        return own;
                    }
                    let rule = &rules.rules[*index];
                    if matches(&rule.selector, elements, tries) {
                        found.push((rule.weight, rank, *index, rule.change));
                    }
                }
            }
        }
        found.sort_by_key(|(weight, rank, index, _)| (*weight, *rank, *index));
        let found = found.into_iter().map(|(.., change)| change);
        own.over(found.fold(Change::default(), |under, over| over.over(under)))
    }
}

/// Whether a selector is about the last of these elements.
fn matches(selector: &[Simple], elements: &[Element], tries: &mut u32) -> bool {
    *tries = tries.saturating_sub(1);
    let (Some((last, before)), Some((element, around))) =
        (selector.split_last(), elements.split_last())
    else {
        return selector.is_empty();
    };
    if !last.matches(element) {
        return false;
    }
    if last.is_child {
        return matches(before, around, tries);
    }
    // The closest one that matches is enough, but for `a > b c`, where the next
    // one can be the right one. Books do not have it often: it is missed then.
    let Some(wanted) = before.last() else {
        return true;
    };
    let closest = around.iter().rposition(|element| wanted.matches(element));
    *tries = tries.saturating_sub(around.len() as u32);
    closest.is_some_and(|closest| matches(before, &around[..=closest], tries))
}

fn without_comments(text: &str) -> String {
    let mut parts = text.split("/*");
    let mut kept = parts.next().unwrap_or_default().to_string();
    for part in parts {
        kept.push(' ');
        kept.push_str(part.split_once("*/").map_or("", |(_, rest)| rest));
    }
    kept
}

/// After a block whose brace is open, with the blocks inside of it.
fn after_block(text: &str) -> &str {
    let mut depth = 1;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &text[at + 1..];
        }
    }
    ""
}

/// `None` for a selector with something else than names, classes and
/// identifiers, or with more of them than a book has.
fn parsed(selector: &str) -> Option<Vec<Simple>> {
    let mut parts = Vec::new();
    let mut is_child = false;
    for word in selector.replace('>', " > ").split_whitespace() {
        if word == ">" {
            is_child = true;
            continue;
        }
        if word.contains([':', '[', '+', '~', '\\', '(', '|']) {
            return None;
        }
        let mut simple = Simple {
            is_child: std::mem::take(&mut is_child),
            ..Simple::default()
        };
        let mut rest = word;
        while !rest.is_empty() {
            let mut starts = rest.match_indices(['.', '#']).map(|(at, _)| at);
            let end = starts.find(|at| *at > 0).unwrap_or(rest.len());
            let (part, after) = rest.split_at(end);
            rest = after;
            match (part.strip_prefix('.'), part.strip_prefix('#')) {
                (Some(_), _) if simple.classes.len() == MAX_CLASSES => return None,
                (Some(class), _) => simple.classes.push(class.to_string()),
                (_, Some(id)) => simple.id = Some(id.to_string()),
                _ if part == "*" => {}
                _ => simple.name = Some(part.to_ascii_lowercase()),
            }
        }
        if parts.len() == MAX_PATH {
            return None;
        }
        parts.push(simple);
    }
    (!parts.is_empty()).then_some(parts)
}

/// Reads what is between the braces of a rule, or in a `style`.
fn change(block: &str) -> Change {
    let mut change = Change::default();
    for line in block.split(';') {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.replace("!important", "").trim().to_ascii_lowercase();
        let value = value.as_str();
        match name.trim().to_ascii_lowercase().as_str() {
            "font-weight" => {
                change.bold = match value {
                    "bold" | "bolder" => Some(true),
                    "normal" | "lighter" => Some(false),
                    value => value.parse::<u32>().ok().map(|weight| weight >= 600),
                };
            }
            "font-style" => {
                change.italic = match value {
                    "italic" | "oblique" => Some(true),
                    "normal" => Some(false),
                    _ => None,
                };
            }
            "text-align" => {
                change.align = match value {
                    "center" => Some(Align::Center),
                    "right" | "end" => Some(Align::Right),
                    "left" | "start" | "justify" => Some(Align::Usual),
                    _ => None,
                };
            }
            "display" => change.hidden = Some(value == "none"),
            "vertical-align" => {
                change.raise = match value {
                    "super" => Some(Raise::Up),
                    "sub" => Some(Raise::Down),
                    "baseline" => Some(Raise::No),
                    _ => None,
                };
            }
            "visibility" if value == "hidden" => change.hidden = Some(true),
            _ => {}
        }
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Elements written as `div.a p#b`.
    fn elements(path: &str) -> Vec<Element> {
        let part = |simple: Simple| Element {
            name: simple.name.unwrap_or_default(),
            id: simple.id.unwrap_or_default(),
            classes: simple.classes,
        };
        parsed(path).unwrap().into_iter().map(part).collect()
    }

    fn found(sheet: &str, path: &str) -> Change {
        said(sheet, path, None)
    }

    fn said(sheet: &str, path: &str, inline: Option<&str>) -> Change {
        let sheet = Sheet::new(vec![Arc::new(Rules::of(sheet))]);
        sheet.change(&elements(path), inline, &mut 1_000)
    }

    #[test]
    fn a_rule_is_for_the_elements_it_names() {
        let sheet = "@import url(x); .c { text-align: center } /* p { font-weight: bold } */
            div.note > p , h1 em { font-style: italic; color: red }
            #x { font-weight: 700 !important }";
        assert_eq!(found(sheet, "p.b.c").align, Some(Align::Center));
        assert_eq!(found(sheet, "p"), Change::default());
        assert_eq!(found(sheet, "div.note p").italic, Some(true));
        assert_eq!(
            found(sheet, "div.note div p").italic,
            None,
            "not right inside"
        );
        assert_eq!(found(sheet, "h1 span em").italic, Some(true));
        assert_eq!(found(sheet, "p#x").bold, Some(true));
    }

    #[test]
    fn the_most_precise_rule_wins_then_the_last_one() {
        let sheet = ".a { font-weight: bold } p { font-weight: normal } .b { font-weight: 400 }";
        assert_eq!(found(sheet, "p.a").bold, Some(true));
        assert_eq!(found(sheet, "p.a.b").bold, Some(false));
        let own = said(sheet, "p.a", Some("font-weight:normal;display:none"));
        assert_eq!((own.bold, own.hidden), (Some(false), Some(true)));

        // The last file wins over the others, and the document over the files.
        let file = |text| Arc::new(Rules::of(text));
        let files = vec![
            file("p { font-weight: bold; font-style: italic }"),
            file("p { font-weight: normal; vertical-align: super }"),
        ];
        let mut read = Sheet::new(files);
        read.read("p { font-style: normal }");
        let p = read.change(&elements("p"), None, &mut 1_000);
        assert_eq!((p.bold, p.italic), (Some(false), Some(false)));
        assert_eq!(p.raise, Some(Raise::Up));
    }

    #[test]
    fn what_a_sheet_has_besides_is_passed_over() {
        let sheet = "@media print { p { display: none } } @font-face { font-family: x }
            p:hover, a[href] { font-weight: bold } p { text-align: justify } }} em{font-style:normal";
        assert_eq!(found(sheet, "p").hidden, None);
        assert_eq!(found(sheet, "p").align, Some(Align::Usual));
        assert_eq!(found(sheet, "a").bold, None);
        assert_eq!(found(sheet, "em").italic, Some(false));
        for odd in [
            "{",
            "}",
            "a{",
            "é{font-weight:bold}",
            ".{font-weight:bold}",
            "/*",
            "@x",
        ] {
            let _ = found(odd, "p");
        }
    }

    #[test]
    fn a_sheet_made_to_be_slow_is_given_up() {
        let names = "*,".repeat(100_000);
        let mut sheet = Sheet::default();
        sheet.read(&format!("{names} p {{ font-weight: bold }}"));
        assert_eq!(sheet.own.rules.len(), MAX_RULES);
        let path = elements("p");
        let mut tries = 1_000_000;
        while tries > MAX_RULES as u32 * 2 {
            assert_eq!(sheet.change(&path, None, &mut tries).bold, Some(true));
        }
        let own = Some("font-style: italic");
        let last = [0, 1].map(|_| sheet.change(&path, own, &mut tries));
        assert_eq!((last[1].bold, last[1].italic), (None, Some(true)));

        // One rule with more names than a page has elements.
        assert!(parsed(&"a ".repeat(100_000)).is_none());
        assert!(parsed(&".a".repeat(100_000)).is_none());
        // Each name is looked for among all the elements around.
        let mut sheet = Sheet::default();
        sheet.read(&format!(
            "{} {{ font-weight: bold }}",
            "div ".repeat(MAX_PATH)
        ));
        let mut tries = 1_000_000;
        sheet.change(&elements(&"div ".repeat(MAX_PATH)), None, &mut tries);
        assert!(1_000_000 - tries > 200, "{tries}");
    }
}
