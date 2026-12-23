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
    archive::open(&zip.save(&folder.path().join("a.epub")), &|| true)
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
