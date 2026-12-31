//! The table of contents of a book, from either version of the format.

use super::markup::{Token, tokens};
use super::package::target;

/// How deep the parts of a book go before they are all shown alike.
const DEEPEST: u8 = 3;
/// More lines than any book has.
const MOST_LINES: usize = 20_000;

/// A line of the table of contents.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub title: String,
    /// 0 for a part of the book, 1 for what is in it, and so on.
    pub level: u8,
    pub file: String,
    pub anchor: String,
}

/// Reads the navigation document `name` of an EPUB 3. It can have other lists,
/// such as the pages of the printed book.
pub fn from_nav(name: &str, document: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    // In the list to read, how many others are open around the line.
    let mut depth: Option<u8> = None;
    let mut line: Option<Line> = None;
    for token in tokens(document) {
        if lines.len() == MOST_LINES {
            break;
        }
        match token {
            Token::Open(tag) if tag.name == "nav" => {
                let is_contents = tag.has_word("type", "toc") || tag.has_word("role", "doc-toc");
                if !is_contents && !lines.is_empty() {
                    break;
                }
                depth = is_contents.then_some(0);
            }
            Token::Close(tag) if tag == "nav" => depth = None,
            Token::Open(tag) => match (tag.name.as_str(), &mut depth) {
                ("ol" | "ul", Some(depth)) => *depth = depth.saturating_add(1),
                // The name of a part that has no page of its own.
                ("span", Some(depth)) if line.is_none() => {
                    line = Some(Line {
                        title: String::new(),
                        level: depth.saturating_sub(1).min(DEEPEST),
                        file: String::new(),
                        anchor: String::new(),
                    });
                }
                ("a", Some(depth)) => {
                    let link = tag.get("href").and_then(|link| target(name, &link));
                    line = link.map(|(file, anchor)| Line {
                        title: String::new(),
                        level: depth.saturating_sub(1).min(DEEPEST),
                        file,
                        anchor,
                    });
                }
                _ => {}
            },
            Token::Close(tag) => match (tag.as_str(), &mut depth) {
                ("ol" | "ul", Some(depth)) => *depth = depth.saturating_sub(1),
                ("span", _) if line.as_ref().is_some_and(|line| line.file.is_empty()) => {
                    lines.extend(line.take().and_then(finished));
                }
                ("a", _) => {
                    if let Some(line) = line.take().and_then(finished) {
                        // The parts that start with this one.
                        let before = lines.iter_mut().rev();
                        for part in before.take_while(|line| line.file.is_empty()) {
                            part.file.clone_from(&line.file);
                            part.anchor.clone_from(&line.anchor);
                        }
                        lines.push(line);
                    }
                }
                _ => {}
            },
            Token::Text(text) => {
                if let Some(line) = &mut line {
                    line.title.push_str(&text);
                }
            }
        }
    }
    lines.retain(|line| !line.file.is_empty());
    lines
}

/// Reads the `toc.ncx` of an EPUB 2.
pub fn from_ncx(name: &str, document: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    // The lines whose own part is open.
    let mut open: Vec<Line> = Vec::new();
    let mut is_label = false;
    let mut is_map = false;
    for token in tokens(document) {
        if lines.len() == MOST_LINES {
            break;
        }
        match token {
            Token::Open(tag) => match tag.name.as_str() {
                "navmap" => is_map = true,
                "navpoint" if is_map => open.push(Line {
                    title: String::new(),
                    level: u8::try_from(open.len()).map_or(DEEPEST, |level| level.min(DEEPEST)),
                    file: String::new(),
                    anchor: String::new(),
                }),
                "text" => is_label = true,
                "content" => {
                    let link = tag.get("src").and_then(|link| target(name, &link));
                    if let (Some(line), Some((file, anchor))) = (open.last_mut(), link) {
                        (line.file, line.anchor) = (file, anchor);
                        // Before the lines inside of it.
                        lines.extend(finished(line.clone()));
                    }
                }
                _ => {}
            },
            Token::Close(tag) => match tag.as_str() {
                "navmap" => break,
                "navpoint" => {
                    open.pop();
                }
                "text" => is_label = false,
                _ => {}
            },
            Token::Text(text) => {
                if let Some(line) = open.last_mut().filter(|_| is_label) {
                    line.title.push_str(&text);
                }
            }
        }
    }
    lines
}

fn finished(line: Line) -> Option<Line> {
    let title = line.title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then_some(Line { title, ..line })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(lines: &[Line]) -> Vec<(u8, &str, &str, &str)> {
        let lines = lines.iter();
        lines
            .map(|line| (line.level, &*line.title, &*line.file, &*line.anchor))
            .collect()
    }

    #[test]
    fn the_contents_of_epub_3_are_read_without_the_other_lists() {
        let lines = from_nav(
            "O/nav.xhtml",
            "<nav epub:type='landmarks'><ol><li><a href='x'>Début</a></li></ol></nav>
            <nav epub:type='toc'><h1>Table</h1><ol>
                <li><a href='a.xhtml'>Un <i>début</i></a><ol><li><a href='a.xhtml#s'>Suite</a></li></ol></li>
                <li><span>Partie</span><ol><li><a href='b.xhtml'>Deux</a></li></ol></li>
                <li><a href='https://example.org'>Site</a></li><li><a href='c'> </a></li><li><span>Rien</span></li>
            </ol></nav><nav epub:type='page-list'><ol><li><a href='a.xhtml#p1'>1</a></li></ol></nav>",
        );
        assert_eq!(
            told(&lines),
            [
                (0, "Un début", "O/a.xhtml", ""),
                (1, "Suite", "O/a.xhtml", "s"),
                (0, "Partie", "O/b.xhtml", ""),
                (1, "Deux", "O/b.xhtml", ""),
            ]
        );
    }

    #[test]
    fn the_contents_of_epub_2_too() {
        let lines = from_ncx(
            "toc.ncx",
            "<ncx><docTitle><text>Livre</text></docTitle><navMap>
            <navPoint><navLabel><text>Un</text></navLabel><content src='a.html'/>
                <navPoint><navLabel><text>Suite</text></navLabel><content src='a.html#s'/></navPoint>
            </navPoint>
            <navPoint><navLabel><text>Deux</text></navLabel><content src='b.html'/></navPoint>
            </navMap><pageList><pageTarget><navLabel><text>1</text></navLabel><content src='a.html'/>
            </pageTarget></pageList></ncx>",
        );
        assert_eq!(
            told(&lines),
            [
                (0, "Un", "a.html", ""),
                (1, "Suite", "a.html", "s"),
                (0, "Deux", "b.html", "")
            ]
        );
    }

    #[test]
    fn lists_in_lists_without_end_are_only_deep() {
        let nav = format!(
            "<nav epub:type='toc'>{}<a href='a'>x</a>",
            "<ol><li>".repeat(100_000)
        );
        assert_eq!(from_nav("n", &nav)[0].level, DEEPEST);
        let ncx = format!(
            "<navMap>{}<text>x</text><content src='a'/>",
            "<navPoint>".repeat(100_000)
        );
        assert_eq!(from_ncx("n", &ncx)[0].level, DEEPEST);

        let long = "<a href='a'>x</a>".repeat(MOST_LINES * 2);
        let nav = from_nav("n", &format!("<nav epub:type='toc'><ol>{long}"));
        assert_eq!(nav.len(), MOST_LINES);
        let long = "<navPoint><text>x</text><content src='a'/></navPoint>".repeat(MOST_LINES * 2);
        assert_eq!(from_ncx("n", &format!("<navMap>{long}")).len(), MOST_LINES);
    }
}
