//! Cutting the documents of a book into tags and words.
//!
//! The same code reads its description, its contents and its chapters. It never
//! fails, because real books have tags left open, bare `&` and entities of old
//! HTML. It opens nothing: an entity that a document defines stays as it is
//! written, so none can grow or name a file.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, PartialEq)]
pub enum Token<'a> {
    Open(Tag<'a>),
    /// The name, in lowercase and without its prefix.
    Close(String),
    Text(Cow<'a, str>),
}

#[derive(Debug, PartialEq)]
pub struct Tag<'a> {
    /// In lowercase and without its prefix: "image" for `svg:image`.
    pub name: String,
    attributes: &'a str,
    /// Written `<br/>`.
    pub is_closed: bool,
}

impl Tag<'_> {
    /// The value of an attribute, whatever its prefix.
    pub fn get(&self, name: &str) -> Option<String> {
        self.attributes()
            .find(|(known, _)| local(known).eq_ignore_ascii_case(name))
            .map(|(_, value)| value.into_owned())
    }

    /// Whether one of the words of an attribute is this one.
    pub fn has_word(&self, name: &str, word: &str) -> bool {
        self.get(name)
            .is_some_and(|value| value.split_whitespace().any(|known| known == word))
    }

    fn attributes(&self) -> impl Iterator<Item = (&str, Cow<'_, str>)> {
        let mut rest = self.attributes;
        std::iter::from_fn(move || {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/' || c == '=');
            if rest.is_empty() {
                return None;
            }
            let end = rest.find(|c: char| c.is_whitespace() || c == '=');
            let (name, after) = rest.split_at(end.unwrap_or(rest.len()));
            let Some(value) = after.trim_start().strip_prefix('=') else {
                rest = after;
                return Some((name, Cow::Borrowed("")));
            };
            let value = value.trim_start();
            let (value, after) = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let inside = &value[1..];
                    inside.split_once(quote).unwrap_or((inside, ""))
                }
                _ => {
                    let end = value.find(char::is_whitespace).unwrap_or(value.len());
                    value.split_at(end)
                }
            };
            rest = after;
            Some((name, unescaped(value)))
        })
    }
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// How many tags can have a quote that never closes. Each makes the rest of the
/// document be read in vain: after these, a `>` ends a tag wherever it is.
const MOST_OPEN_QUOTES: u8 = 8;

pub struct Tokens<'a> {
    rest: &'a str,
    open_quotes: u8,
    /// Inside of `<script>` or `<style>`, where a `<` is only a `<`.
    raw: Option<String>,
}

pub fn tokens(document: &str) -> Tokens<'_> {
    Tokens {
        rest: document,
        open_quotes: 0,
        raw: None,
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        if let Some(name) = self.raw.take() {
            return Some(self.raw_text(&name));
        }
        loop {
            if self.rest.is_empty() {
                return None;
            }
            let Some(inside) = self.rest.strip_prefix('<') else {
                return Some(self.text());
            };
            match inside.as_bytes().first() {
                Some(b'!') => {
                    if let Some(data) = inside.strip_prefix("![CDATA[") {
                        let (text, rest) = data.split_once("]]>").unwrap_or((data, ""));
                        self.rest = rest;
                        return Some(Token::Text(text.into()));
                    }
                    self.rest = after_declaration(inside);
                }
                Some(b'?') => {
                    self.rest = inside.split_once('>').map_or("", |(_, rest)| rest);
                }
                Some(b'/') => {
                    let (name, rest) = inside[1..].split_once('>').unwrap_or((&inside[1..], ""));
                    self.rest = rest;
                    return Some(Token::Close(local(name.trim()).to_ascii_lowercase()));
                }
                Some(first) if first.is_ascii_alphabetic() || *first == b'_' => {
                    let tag = self.tag(inside);
                    if !tag.is_closed && matches!(tag.name.as_str(), "script" | "style") {
                        self.raw = Some(tag.name.clone());
                    }
                    return Some(Token::Open(tag));
                }
                // A sign in the text that nobody escaped.
                _ => return Some(self.text()),
            }
        }
    }
}

impl<'a> Tokens<'a> {
    /// Up to the next tag. The first character is always taken.
    fn text(&mut self) -> Token<'a> {
        let first = self.rest.chars().next().map_or(0, char::len_utf8);
        let end = self.rest[first..]
            .find('<')
            .map_or(self.rest.len(), |end| first + end);
        let (text, rest) = self.rest.split_at(end);
        self.rest = rest;
        Token::Text(unescaped(text))
    }

    fn tag(&mut self, inside: &'a str) -> Tag<'a> {
        let end = self.end_of_tag(inside);
        self.rest = inside.get(end + 1..).unwrap_or_default();
        let inside = &inside[..end];
        let is_closed = inside.ends_with('/');
        let inside = inside.trim_end_matches('/');
        let name = inside
            .find(|c: char| c.is_whitespace() || c == '/')
            .unwrap_or(inside.len());
        Tag {
            name: local(&inside[..name]).to_ascii_lowercase(),
            attributes: &inside[name..],
            is_closed,
        }
    }

    /// Where the `>` of a tag is: not one inside of quotes, unless they never end.
    fn end_of_tag(&mut self, inside: &str) -> usize {
        if self.open_quotes < MOST_OPEN_QUOTES {
            let mut quote = None;
            for (at, byte) in inside.bytes().enumerate() {
                match (quote, byte) {
                    (None, b'>') => return at,
                    (None, b'"' | b'\'') => quote = Some(byte),
                    (Some(open), _) if open == byte => quote = None,
                    _ => {}
                }
            }
            self.open_quotes += 1;
        }
        inside.find('>').unwrap_or(inside.len())
    }

    fn raw_text(&mut self, name: &str) -> Token<'a> {
        let is_end = |at: &usize| {
            let after = &self.rest.as_bytes()[at + 2..];
            after.len() >= name.len() && after[..name.len()].eq_ignore_ascii_case(name.as_bytes())
        };
        let mut ends = self.rest.match_indices("</").map(|(at, _)| at);
        let end = ends.find(is_end).unwrap_or(self.rest.len());
        let (text, rest) = self.rest.split_at(end);
        self.rest = rest;
        Token::Text(text.into())
    }
}

/// What follows a comment or a `<!DOCTYPE>`, with all that it declares.
fn after_declaration(inside: &str) -> &str {
    if let Some(comment) = inside.strip_prefix("!--") {
        return comment.split_once("-->").map_or("", |(_, rest)| rest);
    }
    let end = inside.find('>').unwrap_or(inside.len());
    if inside[..end].contains('[') {
        return inside.split_once("]>").map_or("", |(_, rest)| rest);
    }
    inside.get(end + 1..).unwrap_or_default()
}

/// The longest name of an entity, with room to spare.
const LONGEST_ENTITY: usize = 12;

/// The text with its entities replaced. One that is not known stays.
fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut result = String::with_capacity(text.len());
    let mut parts = text.split('&');
    result.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let end = part.bytes().take(LONGEST_ENTITY).position(|b| b == b';');
        let known = end.and_then(|end| Some((entity(&part[..end])?, &part[end + 1..])));
        match known {
            Some((character, rest)) => {
                result.push(character);
                result.push_str(rest);
            }
            None => {
                result.push('&');
                result.push_str(part);
            }
        }
    }
    Cow::Owned(result)
}

/// From 160 to 255, in this order.
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg \
    macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 \
    iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave \
    Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc \
    Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc \
    euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave \
    uacute ucirc uuml yacute thorn yuml";
/// From 913 on, and the small ones 32 further. There is no letter at 930.
const GREEK: &str = "Alpha Beta Gamma Delta Epsilon Zeta Eta Theta Iota Kappa Lambda Mu Nu Xi \
    Omicron Pi Rho - Sigma Tau Upsilon Phi Chi Psi Omega";
const OTHERS: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("OElig", 'Œ'),
    ("oelig", 'œ'),
    ("Scaron", 'Š'),
    ("scaron", 'š'),
    ("Yuml", 'Ÿ'),
    ("fnof", 'ƒ'),
    ("circ", 'ˆ'),
    ("tilde", '˜'),
    ("ensp", '\u{2002}'),
    ("emsp", '\u{2003}'),
    ("thinsp", '\u{2009}'),
    ("zwnj", '\u{200c}'),
    ("zwj", '\u{200d}'),
    ("lrm", '\u{200e}'),
    ("rlm", '\u{200f}'),
    ("ndash", '\u{2013}'),
    ("mdash", '\u{2014}'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bdquo", '„'),
    ("dagger", '†'),
    ("Dagger", '‡'),
    ("bull", '•'),
    ("hellip", '…'),
    ("permil", '‰'),
    ("prime", '′'),
    ("Prime", '″'),
    ("lsaquo", '‹'),
    ("rsaquo", '›'),
    ("euro", '€'),
    ("trade", '™'),
    ("larr", '←'),
    ("uarr", '↑'),
    ("rarr", '→'),
    ("darr", '↓'),
    ("harr", '↔'),
    ("minus", '−'),
    ("infin", '∞'),
    ("asymp", '≈'),
    ("ne", '≠'),
    ("le", '≤'),
    ("ge", '≥'),
    ("loz", '◊'),
    ("spades", '♠'),
    ("clubs", '♣'),
    ("hearts", '♥'),
    ("diams", '♦'),
];

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let hexadecimal = number.strip_prefix(['x', 'X']);
        let code = match hexadecimal {
            Some(digits) => u32::from_str_radix(digits, 16),
            None => number.parse(),
        };
        return code.ok().and_then(from_code);
    }
    static KNOWN: LazyLock<HashMap<String, char>> = LazyLock::new(|| {
        let from = |first: u32, list: &'static str| {
            let names = (first..).zip(list.split_whitespace());
            names.filter_map(|(code, name)| Some((name, char::from_u32(code)?)))
        };
        let latin = from(160, LATIN).map(|(name, letter)| (name.to_string(), letter));
        let greek = from(913, GREEK).map(|(name, letter)| (name.to_string(), letter));
        let small = from(945, GREEK).map(|(name, letter)| (name.to_ascii_lowercase(), letter));
        let others = OTHERS
            .iter()
            .map(|(name, letter)| ((*name).to_string(), *letter));
        // The names of Latin and Greek letters never meet: "Eta" and "eth".
        latin.chain(greek).chain(small).chain(others).collect()
    });
    KNOWN.get(name).copied()
}

/// Old programs wrote the numbers of Windows for quotes and dashes.
fn from_code(code: u32) -> Option<char> {
    match code {
        0x80..=0x9f => Some(windows(code as u8)),
        0 => None,
        code => char::from_u32(code),
    }
}

/// The characters of Windows-1252 from 0x80 to 0x9F, where Latin-1 has none.
fn windows(byte: u8) -> char {
    const SPECIAL: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '\u{2013}', '\u{2014}', '˜', '™', 'š', '›',
        'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => SPECIAL[usize::from(byte - 0x80)],
        byte => char::from(byte),
    }
}

/// The text of a document: UTF-8, UTF-16 with its mark, or else what it says it
/// is. A few old books are in the encoding of Windows.
pub fn decoded(bytes: Vec<u8>) -> String {
    let utf_16 = |read: fn([u8; 2]) -> u16| {
        let units = bytes[2..].as_chunks::<2>().0.iter().copied().map(read);
        let units: Vec<u16> = units.collect();
        String::from_utf16_lossy(&units)
    };
    if bytes.starts_with(&[0xff, 0xfe]) {
        return utf_16(u16::from_le_bytes);
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return utf_16(u16::from_be_bytes);
    }
    match String::from_utf8(bytes) {
        Ok(text) => match text.strip_prefix('\u{feff}') {
            Some(text) => text.to_string(),
            None => text,
        },
        Err(error) => {
            let bytes = error.into_bytes();
            let start = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_lowercase();
            if ["8859-1", "1252", "latin"]
                .iter()
                .any(|name| start.contains(name))
            {
                bytes.into_iter().map(windows).collect()
            } else {
                String::from_utf8_lossy(&bytes).into_owned()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document as "<p>", "</p>" and its words.
    fn cut(document: &str) -> Vec<String> {
        tokens(document)
            .map(|token| match token {
                Token::Open(tag) if tag.is_closed => format!("<{}/>", tag.name),
                Token::Open(tag) => format!("<{}>", tag.name),
                Token::Close(name) => format!("</{name}>"),
                Token::Text(text) => text.into_owned(),
            })
            .collect()
    }

    #[test]
    fn a_document_is_cut_into_tags_and_words() {
        assert_eq!(
            cut(
                "<?xml version='1.0'?><!DOCTYPE html><P class='a'>Un <b>mot</b><br/><svg:image/></P>"
            ),
            [
                "<p>", "Un ", "<b>", "mot", "</b>", "<br/>", "<image/>", "</p>"
            ]
        );
        assert_eq!(
            cut("a<!-- <p> -- > -->b<![CDATA[<i>&amp;]]>"),
            ["a", "b", "<i>&amp;"]
        );
        assert_eq!(
            cut("<style>a > b { } </i></STYLE><p>x"),
            ["<style>", "a > b { } </i>", "</style>", "<p>", "x"]
        );
    }

    #[test]
    fn what_is_badly_written_is_read_all_the_same() {
        assert_eq!(cut("1 < 2 & 3 <> 4"), ["1 ", "< 2 & 3 ", "<> 4"]);
        assert_eq!(cut("<p"), ["<p>"]);
        assert_eq!(cut("</"), ["</>"]);
        assert_eq!(cut("<p title=\"a > b\">x"), ["<p>", "x"]);
        assert_eq!(cut("<p title=\"never closed>x</p>"), ["<p>", "x", "</p>"]);
        assert_eq!(cut("<!-- never closed"), [""; 0]);
        assert_eq!(cut("<é>"), ["<é>"]);
    }

    /// Each of these tags reads to the end of the document in search of its last
    /// quote. With the square of their number, this would take hours.
    #[test]
    fn quotes_that_never_close_do_not_take_for_ever() {
        let trap = "<a \">\"".repeat(500_000) + "<a \"";
        assert_eq!(tokens(&trap).count(), 1_000_001);
        let words = "&x;".repeat(2_000_000);
        assert_eq!(unescaped(&words), words);
    }

    #[test]
    fn attributes_are_found_whatever_their_quotes() {
        let document =
            "<a href='x&amp;y' ID=b xlink:href=\"c\" hidden epub:type = \"noteref  x\" class=\"\">";
        let Some(Token::Open(tag)) = tokens(document).next() else {
            panic!("a tag");
        };
        assert_eq!(tag.get("href").as_deref(), Some("x&y"));
        assert_eq!(tag.get("id").as_deref(), Some("b"));
        assert_eq!(tag.get("hidden").as_deref(), Some(""));
        assert_eq!(tag.get("class").as_deref(), Some(""));
        assert!(tag.has_word("type", "noteref") && !tag.has_word("type", "note"));
        assert_eq!(tag.get("title"), None);
    }

    #[test]
    fn entities_of_old_books_are_known() {
        assert_eq!(
            unescaped("&eacute;&nbsp;&OElig;&#233;&#xE9;&hellip;&#146;&yuml;&Omega;&omega;"),
            "é\u{a0}Œéé…’ÿΩω"
        );
        assert_eq!(
            unescaped("A&T &nothing; &; &#xFFFFFFFF; &"),
            "A&T &nothing; &; &#xFFFFFFFF; &"
        );
        assert_eq!(unescaped("&éééééé;"), "&éééééé;", "cut between two letters");
    }

    /// Ten entities, each ten times the one before: they are not even read.
    #[test]
    fn an_entity_that_the_document_defines_is_left_as_it_is() {
        let bomb = "<!DOCTYPE x [<!ENTITY a \"ha\"><!ENTITY b \"&a;&a;\">\
            <!ENTITY c SYSTEM \"file:///etc/passwd\">]><p>&b;&c;</p>";
        assert_eq!(cut(bomb), ["<p>", "&b;&c;", "</p>"]);
    }

    #[test]
    fn a_document_can_have_an_old_encoding() {
        assert_eq!(decoded("\u{feff}été".into()), "été");
        let utf_16: Vec<u8> = "\u{feff}été"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decoded(utf_16), "été");
        let mut old = b"<?xml encoding='windows-1252'?>".to_vec();
        old.extend([0x92, 0xe9, 0x9c]);
        assert_eq!(decoded(old), "<?xml encoding='windows-1252'?>’éœ");
        assert_eq!(decoded(vec![b'a', 0xe9]), "a\u{fffd}");
    }
}
