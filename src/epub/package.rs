//! The description of a book: its title, its files and the order to read them.

use super::markup::{Tag, Token, tokens};
use std::collections::HashMap;

/// Where every EPUB says which file describes it.
pub const CONTAINER: &str = "META-INF/container.xml";
/// The files that are locked, when some are.
pub const ENCRYPTION: &str = "META-INF/encryption.xml";
/// How many files a book can have in its order of reading. Some web novels have
/// a chapter for each of theirs, and thousands of them.
const MAX_CHAPTERS: usize = 10_000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Package {
    pub title: Option<String>,
    pub author: Option<String>,
    /// The series it is in, and its number there.
    pub series: Option<String>,
    pub number: Option<String>,
    pub is_right_to_left: bool,
    /// The chapters in order, by the names of their files.
    pub spine: Vec<String>,
    pub cover: Option<String>,
    /// The table of contents: the one of EPUB 3, and the one of EPUB 2.
    pub nav: Option<String>,
    pub ncx: Option<String>,
}

/// A file that the package names.
struct Item {
    file: String,
    kind: String,
    properties: String,
}

/// The name of the file that describes the book.
pub fn root(container: &str) -> Option<String> {
    tokens(container).find_map(|token| match token {
        Token::Open(tag) if tag.name == "rootfile" => Some(resolved("", &tag.get("full-path")?).0),
        _ => None,
    })
}

/// What a file of the book points to: another one, and a place in it. `None` for
/// an address outside of the book.
pub fn target(from: &str, link: &str) -> Option<(String, String)> {
    let link = link.trim();
    let scheme = link.split(['/', '#', '?']).next().unwrap_or_default();
    if scheme.contains(':') || link.starts_with("//") {
        return None;
    }
    Some(resolved(from, link))
}

/// The same for a link that is known to stay inside. It never climbs out of the
/// archive, and is only compared with the names there.
fn resolved(from: &str, link: &str) -> (String, String) {
    let (path, anchor) = link.split_once('#').unwrap_or((link, ""));
    let path = path.split('?').next().unwrap_or_default();
    if path.is_empty() {
        return (from.to_string(), percent_decoded(anchor));
    }
    let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
    let start = if path.starts_with('/') { "" } else { folder };
    let path = percent_decoded(path).replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in start.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    (parts.join("/"), percent_decoded(anchor))
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let digit = |at: usize| (*bytes.get(at)? as char).to_digit(16);
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (digit(at + 1), digit(at + 2))
        {
            decoded.push((high * 16 + low) as u8);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| text.to_string())
}

/// Reads the package file `name`.
pub fn read(name: &str, document: &str) -> Package {
    let mut package = Package::default();
    let mut items: HashMap<String, Item> = HashMap::new();
    let mut spine: Vec<String> = Vec::new();
    // What EPUB 2 names by its identifier.
    let (mut ncx, mut cover) = (None, None);
    let mut fields = Fields::default();

    for token in tokens(document) {
        match token {
            Token::Open(tag) => {
                match tag.name.as_str() {
                    "item" => {
                        if let (Some(id), Some(link)) = (tag.get("id"), tag.get("href"))
                            && let Some((file, _)) = target(name, &link)
                        {
                            let word = |name| tag.get(name).unwrap_or_default();
                            let item = Item {
                                file,
                                kind: word("media-type"),
                                properties: word("properties"),
                            };
                            items.insert(id, item);
                        }
                    }
                    "spine" => {
                        ncx = tag.get("toc");
                        package.is_right_to_left =
                            tag.has_word("page-progression-direction", "rtl");
                    }
                    "itemref" if spine.len() < MAX_CHAPTERS => spine.extend(tag.get("idref")),
                    "reference" if tag.has_word("type", "cover") => {
                        let link = tag.get("href");
                        package.cover = link.and_then(|link| Some(target(name, &link)?.0));
                    }
                    "meta" if tag.get("name").as_deref() == Some("cover") => {
                        cover = tag.get("content");
                    }
                    _ => {}
                }
                fields.open(&tag);
            }
            Token::Text(text) => fields.text.push_str(&text),
            Token::Close(name) => fields.close(&name),
        }
    }

    let has = |item: &&Item, property: &str| {
        let mut properties = item.properties.split_whitespace();
        properties.any(|known| known == property)
    };
    let of_kind = |kind: &str| items.values().find(|item| item.kind.contains(kind));
    let named = |id: Option<String>| items.get(&id?).map(|item| item.file.clone());
    let marked = items.values().find(|item| has(item, "cover-image"));
    let marked = marked.map(|item| item.file.clone());
    package.cover = marked.or_else(|| named(cover)).or(package.cover);
    package.nav = items
        .values()
        .find(|item| has(item, "nav"))
        .map(|item| item.file.clone());
    package.ncx = named(ncx).or_else(|| of_kind("dtbncx").map(|item| item.file.clone()));
    package.spine = spine
        .iter()
        .filter_map(|id| Some(items.get(id)?.file.clone()))
        .collect();
    fields.give(&mut package);
    package
}

/// The names in the description, which EPUB 2 and 3 write in several ways.
#[derive(Default)]
struct Fields {
    /// The words since the last tag that has some.
    text: String,
    is_description: bool,
    title: Option<String>,
    authors: Vec<String>,
    /// The property of the `meta` that is open, and what it is about.
    property: Option<(String, String)>,
    id: String,
    collections: Vec<(String, String)>,
    /// The kind and the position of a collection, by its identifier.
    refined: Vec<(String, String, String)>,
    calibre: (Option<String>, Option<String>),
}

impl Fields {
    fn open(&mut self, tag: &Tag<'_>) {
        self.text.clear();
        match tag.name.as_str() {
            "metadata" => self.is_description = true,
            "meta" => {
                let word = |name| tag.get(name).unwrap_or_default();
                self.id = word("id");
                self.property = tag
                    .get("property")
                    .map(|property| (property, word("refines").replacen('#', "", 1)));
                match tag.get("name").as_deref() {
                    Some("calibre:series") => self.calibre.0 = tag.get("content"),
                    Some("calibre:series_index") => self.calibre.1 = tag.get("content"),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.text.clear();
        if name == "metadata" {
            self.is_description = false;
        }
        if !self.is_description || text.is_empty() {
            return;
        }
        match name {
            // The first one is the main one, whatever follows.
            "title" => {
                self.title.get_or_insert(text);
            }
            "creator" if !self.authors.contains(&text) => self.authors.push(text),
            "meta" => match self.property.take() {
                Some((property, _)) if property == "belongs-to-collection" => {
                    self.collections.push((std::mem::take(&mut self.id), text));
                }
                Some((property, about)) => self.refined.push((about, property, text)),
                None => {}
            },
            _ => {}
        }
    }

    fn give(self, package: &mut Package) {
        package.title = self.title;
        package.author = (!self.authors.is_empty()).then(|| self.authors.join(", "));
        let about = |id: &str, property: &str| {
            let mut refined = self.refined.iter();
            refined
                .find(|(about, known, _)| about == id && known == property)
                .map(|(.., value)| value.clone())
        };
        // A collection can also be the one of a publisher.
        let is_series = |(id, _): &&(String, String)| {
            about(id, "collection-type").is_none_or(|kind| kind == "series")
        };
        let series = self.collections.iter().find(is_series);
        (package.series, package.number) = match series {
            Some((id, name)) => (Some(name.clone()), about(id, "group-position")),
            None => self.calibre,
        };
        // Calibre writes "1.0".
        package.number = package.number.take().map(|number| {
            let number = number.trim();
            number.strip_suffix(".0").unwrap_or(number).to_string()
        });
    }
}

/// Whether files other than the fonts are locked. Fonts are often scrambled, and
/// Levoire does not use them.
pub fn is_locked(encryption: &str) -> bool {
    const FONTS: [&str; 5] = [".ttf", ".otf", ".woff", ".woff2", ".ttc"];
    let mut is_font_method = false;
    for token in tokens(encryption) {
        let Token::Open(tag) = token else {
            continue;
        };
        match tag.name.as_str() {
            "encryptionmethod" => {
                let method = tag.get("algorithm").unwrap_or_default();
                is_font_method = [
                    "http://www.idpf.org/2008/embedding",
                    "http://ns.adobe.com/pdf/enc#RC",
                ]
                .contains(&method.as_str());
            }
            "cipherreference" => {
                let file = tag.get("uri").unwrap_or_default().to_lowercase();
                if !is_font_method && !FONTS.iter().any(|font| file.ends_with(font)) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_of_epub_3_gives_its_names_and_its_order() {
        let package = read(
            "OEBPS/book.opf",
            r##"<package xmlns:dc="x"><metadata>
                <dc:title id="t">Le  Retour</dc:title><dc:title>Sous-titre</dc:title>
                <dc:creator>A. Uteur</dc:creator><dc:creator>B. Autre</dc:creator>
                <meta property="belongs-to-collection" id="p">Poche</meta>
                <meta refines="#p" property="collection-type">set</meta>
                <meta property="belongs-to-collection" id="c">La Tour</meta>
                <meta refines="#c" property="collection-type">series</meta>
                <meta refines="#c" property="group-position">2</meta></metadata>
            <manifest>
                <item id="a" href="text/un%20deux.xhtml" media-type="application/xhtml+xml"/>
                <item id="b" href="../b.xhtml#x" media-type="application/xhtml+xml"/>
                <item id="n" href="nav.xhtml" properties="scripted nav" media-type="application/xhtml+xml"/>
                <item id="i" href="cover.jpg" properties="cover-image" media-type="image/jpeg"/>
                <item id="w" href="https://example.org/x.xhtml" media-type="application/xhtml+xml"/>
            </manifest>
            <spine page-progression-direction="rtl"><itemref idref="b"/><itemref idref="w"/>
                <itemref idref="a"/><itemref idref="lost"/></spine></package>"##,
        );
        assert_eq!(package.title.as_deref(), Some("Le Retour"));
        assert_eq!(package.author.as_deref(), Some("A. Uteur, B. Autre"));
        assert_eq!(package.series.as_deref(), Some("La Tour"));
        assert_eq!(package.number.as_deref(), Some("2"));
        assert_eq!(package.spine, ["b.xhtml", "OEBPS/text/un deux.xhtml"]);
        assert_eq!(package.nav.as_deref(), Some("OEBPS/nav.xhtml"));
        assert_eq!(package.cover.as_deref(), Some("OEBPS/cover.jpg"));
        assert!(package.is_right_to_left);
    }

    #[test]
    fn a_package_of_epub_2_too() {
        let package = read(
            "content.opf",
            r#"<opf:package><opf:metadata><dc:title>Tome</dc:title>
                <opf:meta name="cover" content="img"/>
                <opf:meta name="calibre:series" content="La Tour"/>
                <opf:meta name="calibre:series_index" content="3.0"/></opf:metadata>
            <opf:manifest><opf:item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
                <opf:item id="img" href="c.jpg" media-type="image/jpeg"/>
                <opf:item id="a" href="a.html" media-type="text/html"/></opf:manifest>
            <opf:spine toc="ncx"><opf:itemref idref="a"/></opf:spine></opf:package>"#,
        );
        assert_eq!(
            (package.series.as_deref(), package.number.as_deref()),
            (Some("La Tour"), Some("3"))
        );
        assert_eq!(package.ncx.as_deref(), Some("toc.ncx"));
        assert_eq!(package.cover.as_deref(), Some("c.jpg"));
        assert_eq!(package.spine, ["a.html"]);
        assert!(package.nav.is_none() && !package.is_right_to_left);
    }

    #[test]
    fn a_link_stays_in_the_archive_or_is_not_followed() {
        let to = |link| target("OEBPS/text/a.xhtml", link);
        let inside = |file: &str, anchor: &str| Some((file.to_string(), anchor.to_string()));
        assert_eq!(to("#note"), inside("OEBPS/text/a.xhtml", "note"));
        assert_eq!(
            to("b.xhtml#caf%C3%A9"),
            inside("OEBPS/text/b.xhtml", "café")
        );
        assert_eq!(to("../img/x.jpg"), inside("OEBPS/img/x.jpg", ""));
        assert_eq!(to("../../../../etc/passwd"), inside("etc/passwd", ""));
        assert_eq!(to("/a.xhtml"), inside("a.xhtml", ""));
        for outside in [
            "https://example.org/",
            "mailto:a@example.org",
            "//example.org",
            "file:///etc/passwd",
        ] {
            assert_eq!(to(outside), None, "{outside}");
        }
        assert_eq!(percent_decoded("100%"), "100%");
    }

    #[test]
    fn scrambled_fonts_are_not_a_lock() {
        let encrypted = |method: &str, file: &str| {
            is_locked(&format!(
                "<encryption><enc:EncryptedData><enc:EncryptionMethod Algorithm='{method}'/>\
                 <enc:CipherData><enc:CipherReference URI='{file}'/></enc:CipherData>\
                 </enc:EncryptedData></encryption>"
            ))
        };
        assert!(!encrypted("http://www.idpf.org/2008/embedding", "f/a.dat"));
        assert!(!encrypted(
            "http://www.w3.org/2001/04/xmlenc#aes256-cbc",
            "f/A.OTF"
        ));
        assert!(encrypted(
            "http://www.w3.org/2001/04/xmlenc#aes256-cbc",
            "text/a.xhtml"
        ));
        assert!(!is_locked("<encryption/>"));
    }
}
