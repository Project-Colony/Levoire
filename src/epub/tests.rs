//! Whole books, written by hand.

use super::*;
use crate::archive::tests::Cbz;
use crate::archive::{self};
use crate::picture::tests::page;
use image::ImageFormat;

const ROOT: &str =
    "<container><rootfiles><rootfile full-path='OEBPS/book.opf'/></rootfiles></container>";

/// An EPUB in the making.
pub struct Epub {
    title: String,
    author: String,
    metadata: String,
    items: String,
    spine: String,
    contents: String,
    direction: &'static str,
    files: Vec<(String, Vec<u8>)>,
}

impl Epub {
    pub fn new(title: &str) -> Self {
        Self {
            title: title.into(),
            author: "Ada".into(),
            metadata: String::new(),
            items: String::new(),
            spine: String::new(),
            contents: String::new(),
            direction: "ltr",
            files: Vec::new(),
        }
    }

    pub fn author(mut self, author: &str) -> Self {
        self.author = author.into();
        self
    }

    pub fn metadata(mut self, more: &str) -> Self {
        self.metadata.push_str(more);
        self
    }

    pub fn right_to_left(mut self) -> Self {
        self.direction = "rtl";
        self
    }

    /// Adds a document to the order of reading, with a line in the contents when
    /// it has a title.
    pub fn chapter(self, title: &str, body: &str) -> Self {
        let name = format!("c{}.xhtml", self.files.len());
        self.document(&name, title, body)
    }

    /// The same with the name of its file.
    pub fn document(mut self, name: &str, title: &str, body: &str) -> Self {
        self.items.push_str(&format!(
            "<item id='{name}' href='{name}' media-type='application/xhtml+xml'/>"
        ));
        self.spine.push_str(&format!("<itemref idref='{name}'/>"));
        if !title.is_empty() {
            self.contents
                .push_str(&format!("<li><a href='{name}'>{title}</a></li>"));
        }
        let document = format!("<html><head><title>x</title></head><body>{body}</body></html>");
        self.files.push((format!("OEBPS/{name}"), document.into()));
        self
    }

    pub fn file(mut self, name: &str, properties: &str, bytes: impl Into<Vec<u8>>) -> Self {
        self.items.push_str(&format!(
            "<item id='{name}' href='{name}' properties='{properties}' media-type='x/x'/>"
        ));
        self.files.push((format!("OEBPS/{name}"), bytes.into()));
        self
    }

    pub fn zip(self) -> Cbz {
        let nav = format!("<nav epub:type='toc'><ol>{}</ol></nav>", self.contents);
        let package = format!(
            "<package><metadata><dc:title>{}</dc:title><dc:creator>{}</dc:creator>{}</metadata><manifest>{}<item id='nav' href='nav.xhtml' \
             properties='nav' media-type='application/xhtml+xml'/></manifest>\
             <spine page-progression-direction='{}'>{}</spine></package>",
            self.title, self.author, self.metadata, self.items, self.direction, self.spine
        );
        let zip = Cbz::new()
            .file("mimetype", "application/epub+zip")
            .file(CONTAINER, ROOT)
            .file("OEBPS/book.opf", package)
            .file("OEBPS/nav.xhtml", nav);
        let files = self.files.into_iter();
        files.fold(zip, |zip, (name, bytes)| zip.file(&name, bytes))
    }
}

pub fn opened(zip: Cbz) -> Result<Opened, BookError> {
    let folder = tempfile::tempdir().unwrap();
    archive::open(&zip.save(&folder.path().join("a.epub")), None, &|| true)
}

fn text(book: Epub) -> Novel {
    match opened(book.zip()).unwrap() {
        Opened::Text(novel) => *novel,
        Opened::Pictures(_) => panic!("not a comic"),
    }
}

/// A novel with these bodies as chapters.
pub fn novel(chapters: &[&str]) -> Novel {
    let book = chapters.iter().enumerate();
    text(book.fold(Epub::new("Essai"), |book, (number, body)| {
        book.chapter(&format!("Chapitre {}", number + 1), body)
    }))
}

#[test]
fn a_novel_has_its_names_its_chapters_and_its_contents() {
    let cover = page(60, 90, ImageFormat::Png);
    let sheet = ".c { text-align: center }";
    let book = Epub::new("Le Retour")
        .file("cover.png", "cover-image", cover)
        .file("s.css", "", sheet)
        .chapter("", "<img src='cover.png'/>")
        .chapter("Un", "<h1 id='h'>Un</h1><p>Le vent.</p><p><a href='c4.xhtml#n'>1</a></p>")
        .chapter("Deux", "<p class='c'>Fin.</p><p id='n'>Note.</p>")
        .metadata("<meta name='calibre:series' content='La Tour'/><meta name='calibre:series_index' content='2.0'/>");
    let novel = text(book);

    assert_eq!(novel.title.as_deref(), Some("Le Retour"));
    assert_eq!(novel.author.as_deref(), Some("Ada"));
    assert_eq!(
        (novel.series.as_deref(), novel.number.as_deref()),
        (Some("La Tour"), Some("2"))
    );
    assert_eq!(novel.cover.as_deref(), Some("OEBPS/cover.png"));
    assert_eq!(novel.chapters.len(), 3);
    assert_eq!(novel.length(), 2 + 8 + 1 + 4 + 5);
    let titles: Vec<_> = novel
        .contents
        .iter()
        .map(|entry| entry.title.as_str())
        .collect();
    assert_eq!(titles, ["Un", "Deux"]);
    assert_eq!(
        novel.find("OEBPS/c4.xhtml", "n"),
        Some(Spot {
            chapter: 2,
            block: 1,
            at: 0
        })
    );
    assert_eq!(novel.find("OEBPS/none.xhtml", "n"), None);
    let last = Spot {
        chapter: 2,
        block: 1,
        at: 2,
    };
    assert_eq!(novel.entry_at(last).unwrap().title, "Deux");
    assert_eq!(novel.entry_at(Spot::default()), None, "the cover");
    assert!(!novel.is_partial);
}

#[test]
fn a_share_of_the_book_and_a_place_go_together() {
    let novel = novel(&[
        "<p>abcdé</p><img src='x.png'/>",
        "<p>fghij</p><p>klmnopqrst</p>",
        "",
    ]);
    let spots = [(0, 0, 0), (0, 0, 4), (0, 1, 0), (1, 0, 0), (1, 1, 9)];
    for (chapter, block, at) in spots {
        let spot = Spot { chapter, block, at };
        assert_eq!(novel.at_share(novel.share(spot)), spot);
        assert_eq!(novel.spot_at(novel.position(spot)), spot);
    }
    assert_eq!(novel.at_share(0.0), Spot::default());
    assert_eq!(novel.at_share(1.0).chapter, 2);
    assert_eq!(novel.share_of_chapter(2).1, 1.0);
}

/// The rules of the sheets come in their order, then those of the document.
#[test]
fn the_style_sheets_of_a_document_are_read() {
    let sheets = "<link rel='stylesheet' href='s.css'/><style>.b { font-weight: normal }</style>";
    let zip = Cbz::new()
        .file(CONTAINER, ROOT)
        .file(
            "OEBPS/s.css",
            ".c { text-align: center } .b { font-weight: bold }",
        )
        .file(
            "OEBPS/a.html",
            format!("<head>{sheets}</head><p class='c b'>Un</p>"),
        )
        .file(
            "OEBPS/book.opf",
            "<manifest><item id='a' href='a.html'/></manifest><spine><itemref idref='a'/></spine>",
        );
    let Ok(Opened::Text(novel)) = opened(zip) else {
        panic!("a novel");
    };
    let block = &novel.chapters[0].blocks[0];
    assert_eq!(
        (block.align, block.runs[0].look.bold),
        (Align::Center, false)
    );
}

#[test]
fn a_book_of_pictures_is_a_comic() {
    let mut book = Epub::new("Manga").right_to_left();
    for number in 0..5 {
        // Their names say another order than the one of the book.
        let name = format!("p{}.png", 9 - number);
        book = book
            .file(&name, "", page(40 + number, 60, ImageFormat::Png))
            .chapter(
                if number == 2 { "Suite" } else { "" },
                &format!("<p><img src='{name}'/></p><p>{number}</p>"),
            );
    }
    let zip = book.zip();
    let Ok(Opened::Pictures(archive)) = opened(zip) else {
        panic!("a comic");
    };
    let names: Vec<_> = (0..archive.page_count())
        .map(|page| archive.page_name(page))
        .collect();
    assert_eq!(
        names,
        [
            "OEBPS/p9.png",
            "OEBPS/p8.png",
            "OEBPS/p7.png",
            "OEBPS/p6.png",
            "OEBPS/p5.png"
        ]
    );
    let info = archive.info();
    assert_eq!(info.direction, Some(Direction::RightToLeft));
    assert_eq!(archive.parts(&info), [(2, "Suite".to_string())]);
    assert!(archive.page(3).is_ok());

    let illustrated = format!("<img src='a.png'/><p>{}</p>", "mot ".repeat(200));
    let book = Epub::new("Album").file("a.png", "", page(40, 60, ImageFormat::Png));
    let book = (0..6).fold(book, |book, _| book.chapter("", &illustrated));
    assert!(matches!(opened(book.zip()), Ok(Opened::Text(_))));
}

/// The names of the pages are often their numbers, and nothing else.
#[test]
fn a_comic_whose_pages_are_named_by_their_number_is_a_comic() {
    for name in [
        |n: usize| n.to_string(),
        |_| String::from("P"),
        |n| format!("Page {n}"),
    ] {
        let book = (1..=20).fold(Epub::new("Manga"), |book, number| {
            let file = format!("p{number}.png");
            let body = format!("<div><img src='{file}' alt='{}'/></div>", name(number));
            book.file(&file, "", page(40, 60, ImageFormat::Png))
                .chapter("", &body)
        });
        let Ok(Opened::Pictures(archive)) = opened(book.zip()) else {
            panic!("a comic: {}", name(1));
        };
        assert_eq!(archive.page_count(), 20);
    }
}

/// A book can have a file without anything in it, and documents that only a link
/// goes to.
#[test]
fn the_order_of_reading_has_what_there_is_to_read() {
    let mut book = Epub::new("Essai")
        .chapter("", "")
        .chapter("Un", "<p>Un.</p>")
        .chapter("", "<p>Une carte.</p>")
        .chapter("Vide", " ")
        .chapter("Deux", "<p>Deux.</p>")
        .chapter("Fin", "");
    book.spine = book
        .spine
        .replace("idref='c2.xhtml'", "idref='c2.xhtml' linear='no'");
    let novel = text(book);
    assert_eq!(novel.start().chapter, 1);
    assert_eq!(
        (novel.next_to(1, true), novel.next_to(4, true)),
        (Some(4), None)
    );
    assert_eq!(
        (novel.next_to(4, false), novel.next_to(1, false)),
        (Some(1), None)
    );
    assert_eq!(
        novel.next_to(2, true),
        Some(4),
        "from there, the book goes on"
    );
    assert_eq!(novel.last_chapter(), 4);
    let entries: Vec<_> = novel.contents.iter().map(|entry| entry.spot).collect();
    let at = |chapter, at| Spot {
        chapter,
        block: 0,
        at,
    };
    assert_eq!(entries, [at(1, 0), at(4, 0), at(4, 0), at(4, 5)]);
}

/// The same sheet for 3,000 documents, and one that is named again and again.
#[test]
fn a_style_sheet_is_read_once() {
    let sheet = "a{}".repeat(300_000) + ".c { font-weight: bold }";
    let links = "<link rel='stylesheet' href='s.css'/>".repeat(2_000);
    let document = format!("<html><head>{links}</head><p class='c'>Un</p></html>");
    let names: Vec<String> = (0..3_000).map(|number| format!("{number}.html")).collect();
    let items = |write: fn(&String) -> String| names.iter().map(write).collect::<String>();
    let package = format!(
        "<manifest>{}</manifest><spine>{}</spine>",
        items(|name| format!("<item id='{name}' href='{name}'/>")),
        items(|name| format!("<itemref idref='{name}'/>"))
    );
    let zip = Cbz::new()
        .file(CONTAINER, ROOT)
        .file("OEBPS/s.css", sheet)
        .file("OEBPS/book.opf", package);
    // The first ones have all these links.
    let zip = names.iter().enumerate().fold(zip, |zip, (rank, name)| {
        let short = "<link rel='stylesheet' href='s.css'/><p class='c'>Un</p>";
        let body = if rank < 100 { &document } else { short };
        zip.file(&format!("OEBPS/{name}"), body)
    });
    let Ok(Opened::Text(novel)) = opened(zip) else {
        panic!("a novel");
    };
    for chapter in [0, 2_999] {
        assert!(novel.chapters[chapter].blocks[0].runs[0].look.bold);
    }
}

#[test]
fn a_book_that_nobody_waits_for_is_left() {
    let folder = tempfile::tempdir().unwrap();
    let book = Epub::new("x").chapter("", "<p>x</p>").zip();
    let path = book.save(&folder.path().join("a.epub"));
    assert!(archive::open(&path, None, &|| false).is_err());
}

#[test]
fn a_lost_chapter_leaves_the_others() {
    let mut book = Epub::new("Essai").chapter("Un", "<p>Un</p>");
    book.items.push_str("<item id='x' href='lost.xhtml'/>");
    book.spine.push_str("<itemref idref='x'/>");
    let novel = text(book.chapter("Deux", "<p>Deux</p>"));
    assert!(novel.is_partial);
    assert_eq!(novel.chapters.len(), 3);
    assert_eq!(novel.chapters[1].problem, Some(PageError::Damaged));
}

#[test]
fn a_locked_book_says_so() {
    let locked = |file: &str| {
        let list = format!("<CipherReference URI='{file}'/>");
        opened(
            Epub::new("x")
                .chapter("", "<p>x</p>")
                .zip()
                .file(package::ENCRYPTION, list),
        )
    };
    assert_eq!(locked("OEBPS/c0.xhtml").unwrap_err(), BookError::Protected);
    assert!(locked("OEBPS/f.ttf").is_ok());
}

#[test]
fn a_book_that_is_no_book_is_refused() {
    assert_eq!(
        opened(Epub::new("x").zip()).unwrap_err(),
        BookError::Damaged
    );
    assert_eq!(
        opened(Epub::new("x").chapter("", " ").zip()).unwrap_err(),
        BookError::NoText
    );
    let empty = Cbz::new().file(CONTAINER, "nothing");
    assert_eq!(opened(empty).unwrap_err(), BookError::Damaged);
    let lost = Cbz::new().file(CONTAINER, ROOT);
    assert_eq!(opened(lost).unwrap_err(), BookError::Damaged);
}

/// 1 GB of spaces in a file of 1 MB.
#[test]
fn a_file_that_grows_out_of_the_archive_is_stopped() {
    let spaces = vec![b' '; 40 << 20];
    let package = Cbz::new()
        .file(CONTAINER, ROOT)
        .file("OEBPS/book.opf", &spaces);
    assert_eq!(opened(package).unwrap_err(), BookError::TooLarge);
    let chapter = String::from_utf8(spaces).unwrap();
    let book = Epub::new("x").chapter("", "<p>x</p>").chapter("", &chapter);
    let novel = text(book);
    assert_eq!(novel.chapters[1].problem, Some(PageError::TooLarge));
    let half = &chapter[..18 << 20];
    let book = (0..4).fold(Epub::new("x"), |book, _| book.chapter("", half));
    assert_eq!(opened(book.zip()).unwrap_err(), BookError::TooLarge);
}

#[test]
fn a_change_of_description_does_not_make_another_book() {
    let key = |book: Epub| {
        let folder = tempfile::tempdir().unwrap();
        let path = book.zip().save(&folder.path().join("a.epub"));
        archive::glance(&path).unwrap()
    };
    let book = |title| Epub::new(title).chapter("Un", "<p>Un</p>");
    assert_eq!(key(book("a")), key(book("b")));
    assert_ne!(
        key(book("a")),
        key(book("a").chapter("Deux", "<p>Deux</p>"))
    );
}

/// What Avalon, the writing program of the same family, writes.
#[test]
fn a_book_written_by_avalon_is_read() {
    let root = ROOT.replace("book.opf", "content.opf");
    let page = |body: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
             <html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head>\n<title>Le Pont</title>\n\
             <style type=\"text/css\">\n p {{ text-indent: 1.5em; margin: 0.3em 0; }}\n</style>\n\
             </head>\n<body>\n{body}\n</body>\n</html>"
        )
    };
    let title = "<h1 style=\"text-align:center; margin-top:40%\">Le Pont</h1>\n\
                 <p style=\"text-align:center; font-style:italic\">Ada</p>";
    let chapter = "<h1>Un &amp; deux</h1>\n<p>Il <em>pleuvait</em>.\nEncore.</p>\n<hr />\n\
                   <blockquote>\n<p>Mot</p>\n</blockquote>\n";
    let zip = Cbz::new()
        .file("mimetype", "application/epub+zip")
        .file(CONTAINER, root)
        .file("OEBPS/chapter0.xhtml", page(chapter))
        .file("OEBPS/titlepage.xhtml", page(title))
        .file(
            "OEBPS/content.opf",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package version=\"3.0\">\n<metadata>\n\
             <dc:identifier id=\"bookid\">urn:uuid:1</dc:identifier>\n<dc:title>Le Pont</dc:title>\n\
             <dc:creator>Ada</dc:creator>\n<dc:language>en</dc:language>\n</metadata>\n<manifest>\n\
             <item id=\"titlepage\" href=\"titlepage.xhtml\" media-type=\"application/xhtml+xml\"/>\n\
             <item id=\"ch0\" href=\"chapter0.xhtml\" media-type=\"application/xhtml+xml\"/>\n\
             <item id=\"toc\" href=\"toc.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
             </manifest>\n<spine>\n<itemref idref=\"titlepage\"/>\n<itemref idref=\"ch0\"/>\n</spine></package>",
        )
        .file(
            "OEBPS/toc.xhtml",
            "<body>\n<nav epub:type=\"toc\">\n<h1>Table of Contents</h1>\n<ol>\n\
             <li><a href=\"chapter0.xhtml\">Un &amp; deux</a></li>\n</ol>\n</nav>\n</body>",
        );
    let Ok(Opened::Text(novel)) = opened(zip) else {
        panic!("a novel");
    };
    let title = &novel.chapters[0].blocks;
    assert_eq!(
        (title[0].align, title[1].align),
        (Align::Center, Align::Center)
    );
    assert!(title[1].runs[0].look.italic);
    let blocks = &novel.chapters[1].blocks;
    let texts: Vec<&str> = blocks.iter().map(|block| block.text.as_str()).collect();
    assert_eq!(texts, ["Un & deux", "Il pleuvait. Encore.", "", "Mot"]);
    assert_eq!(blocks[2].kind, Kind::Break);
    assert_eq!(novel.contents[0].title, "Un & deux");
}

/// The way Standard Ebooks makes its books: many roles, notes at the end of the
/// book, and a title in two parts.
#[test]
fn a_book_made_like_those_of_standard_ebooks_is_read() {
    let chapter = "<section data-parent=\"part-1\" id=\"chapter-1\" role=\"doc-chapter\" epub:type=\"chapter\">\n\
        <hgroup>\n<h3><span epub:type=\"label\">Chapter</span> <span epub:type=\"ordinal z3998:roman\">I</span></h3>\n\
        <p epub:type=\"title\">The Letter</p>\n</hgroup>\n\
        <p><abbr epub:type=\"z3998:name-title\">Mr.</abbr>\u{a0}Durand read it twice.\
        <a href=\"endnotes.xhtml#note-1\" id=\"noteref-1\" epub:type=\"noteref\">1</a></p>\n\
        <hr/>\n<p>\u{201c}<em>Nonsense</em>,\u{201d} he said.</p>\n</section>";
    let notes = "<section id=\"endnotes\" role=\"doc-endnotes\" epub:type=\"endnotes\">\n\
        <h2 epub:type=\"title\">Endnotes</h2>\n<ol>\n<li id=\"note-1\" epub:type=\"endnote\">\n\
        <p>Not that letter. <a href=\"chapter-1.xhtml#noteref-1\" role=\"doc-backlink\" \
        epub:type=\"backlink\">\u{21a9}\u{fe0e}</a></p>\n</li>\n</ol>\n</section>";
    let book = Epub::new("The Letters")
        .metadata("<meta property='se:length.words' refines='#x'>90000</meta>")
        .file(
            "core.css",
            "",
            "abbr { white-space: nowrap; } h3 { font-variant: small-caps; }",
        )
        .document("chapter-1.xhtml", "I: The Letter", chapter)
        .document("endnotes.xhtml", "Endnotes", notes);
    let novel = text(book);
    let blocks = &novel.chapters[0].blocks;
    assert_eq!(blocks[0].text, "Chapter I");
    assert_eq!(blocks[1].text, "The Letter");
    assert_eq!(blocks[2].text, "Mr.\u{a0}Durand read it twice.¹");
    let links = &novel.chapters[0].links;
    assert!(links[0].is_note);
    let To::Inside { file, anchor } = &links[0].to else {
        panic!("in the book");
    };
    let note = novel.find(file, anchor).unwrap();
    let note = &novel.chapters[note.chapter].blocks[note.block];
    assert_eq!(note.kind, Kind::Item("1.".into()));
    assert!(note.text.starts_with("Not that letter."));
}
