//! Files written by hand, false processes, and the real one.

use super::*;
use crate::pdf::{Search, To, Words, line::Answer as Said, line::Reply};
use iced::futures::StreamExt;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};

/// A PDF made object by object.
pub struct Paper {
    objects: Vec<Vec<u8>>,
    pages: Vec<usize>,
    root: String,
}

impl Default for Paper {
    fn default() -> Self {
        // The catalog and the list of the pages come at the end.
        Self {
            objects: vec![Vec::new(), Vec::new()],
            pages: Vec::new(),
            root: String::new(),
        }
    }
}

impl Paper {
    /// Adds an object, and gives its number.
    pub fn object(&mut self, content: impl Into<Vec<u8>>) -> usize {
        self.objects.push(content.into());
        self.objects.len()
    }

    pub fn stream(&mut self, about: &str, bytes: &[u8]) -> usize {
        let mut content = format!("<< {about} /Length {} >>\nstream\n", bytes.len()).into_bytes();
        content.extend_from_slice(bytes);
        content.extend_from_slice(b"\nendstream");
        self.object(content)
    }

    /// Adds a page so wide and so high, with what it draws. `more` goes in its
    /// dictionary, and `resources` in its resources.
    pub fn page(
        mut self,
        (width, height): (u32, u32),
        drawing: &str,
        resources: &str,
        more: &str,
    ) -> Self {
        let drawing = self.stream("", drawing.as_bytes());
        let font = |name: &str, font: &str| {
            format!(
                "/{name} << /Type /Font /Subtype /Type1 /BaseFont /{font} /Encoding \
                 /WinAnsiEncoding >>"
            )
        };
        let fonts = [
            font("F", "Helvetica"),
            font("T", "Times-Roman"),
            font("B", "Times-Bold"),
        ];
        let page = self.object(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents {drawing} 0 R \
             /Resources << /Font << {} >> {resources} >> {more} >>",
            fonts.concat()
        ));
        self.pages.push(page);
        self
    }

    /// A page of A4 with these lines, each with its place in points from the
    /// bottom left.
    pub fn text(self, lines: &[(u32, u32, &str)], more: &str) -> Self {
        let drawing: String = lines
            .iter()
            .map(|(x, y, words)| format!("BT /F 12 Tf {x} {y} Td ({words}) Tj ET\n"))
            .collect();
        self.page((595, 842), &drawing, "", more)
    }

    /// Goes in the dictionary at the root.
    pub fn root(mut self, more: &str) -> Self {
        self.root.push_str(more);
        self
    }

    pub fn bytes(mut self) -> Vec<u8> {
        let kids: Vec<String> = self
            .pages
            .iter()
            .map(|page| format!("{page} 0 R"))
            .collect();
        self.objects[0] = format!("<< /Type /Catalog /Pages 2 0 R {} >>", self.root).into();
        self.objects[1] = format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            kids.len(),
            kids.join(" ")
        )
        .into();
        let mut file = b"%PDF-1.7\n".to_vec();
        let mut places = Vec::new();
        for (number, object) in self.objects.iter().enumerate() {
            places.push(file.len());
            file.extend_from_slice(format!("{} 0 obj\n", number + 1).as_bytes());
            file.extend_from_slice(object);
            file.extend_from_slice(b"\nendobj\n");
        }
        let start = file.len();
        let size = places.len() + 1;
        file.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
        for place in places {
            file.extend_from_slice(format!("{place:010} 00000 n \n").as_bytes());
        }
        let end = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n");
        file.extend_from_slice(end.as_bytes());
        file
    }
}

/// The tests run in the program of the tests, which has another `main`. This comes
/// before it, and makes it the process that reads a file, or a false one.
#[used]
#[unsafe(link_section = ".init_array")]
static AS_A_WORKER: extern "C" fn() = {
    extern "C" fn start() {
        if std::env::args().nth(1).as_deref() != Some(WORKER) {
            return;
        }
        match std::env::var(FALSE) {
            Ok(kind) => pretend(&kind),
            Err(_) => {
                let _ = crate::pdf::run_worker();
            }
        }
        std::process::exit(0);
    }
    start
};

const FALSE: &str = "LEVOIRE_TEST_FALSE_WORKER";

/// A process that opens the file well, with two pages, and then does as it likes.
fn pretend(kind: &str) {
    let line = UnixStream::from(io::stdout().as_fd().try_clone_to_owned().unwrap());
    let mut orders = BufReader::new(line.try_clone().unwrap());
    let mut answers = line;
    let mut say = |answer: Said, more: &[u8]| {
        let memory = 0;
        let mut words = serde_json::to_vec(&Reply { answer, memory }).unwrap();
        words.push(b'\n');
        words.extend_from_slice(more);
        let _ = answers.write_all(&words);
    };
    let mut order = String::new();
    while orders.read_line(&mut order).unwrap() > 0 {
        let is_draw = order.contains("Draw");
        order.clear();
        if kind == "dies at once" {
            return;
        }
        if kind == "never opens" {
            thread::sleep(Duration::from_secs(60));
        }
        if !is_draw {
            let facts = Facts {
                sizes: vec![(10.0, 10.0); 2],
                marks: vec![(1, 1); 2],
                contents: Vec::new(),
            };
            say(Said::Opened(facts), &[]);
            continue;
        }
        match kind {
            "hangs" => thread::sleep(Duration::from_secs(60)),
            "dies" => return,
            "wrong length" => say(Said::Drawn(1 << 40), &[]),
            "too many pixels" => say(Said::Drawn(400), &[7; 500]),
            "too few pixels" => {
                say(Said::Drawn(400), &[7; 100]);
                return;
            }
            "nonsense" => say(Said::Links(Vec::new()), b"{}\n"),
            _ => unreachable!("{kind}"),
        }
    }
}

/// The false processes, as functions because they are what a [`Pdf`] keeps.
macro_rules! pretending {
    ($kind:literal) => {
        || {
            let mut command = itself();
            command.env(FALSE, $kind);
            command
        }
    };
}

const SOON: Duration = Duration::from_millis(400);

fn file(bytes: &[u8]) -> File {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    file
}

fn open(bytes: &[u8]) -> Pdf {
    Pdf::open(file(bytes), "").unwrap()
}

impl Pdf {
    fn worker(&self) -> MutexGuard<'_, Option<Worker>> {
        self.0.worker.lock().unwrap()
    }
}

#[test]
fn a_process_that_does_something_else_is_ended_and_the_page_left_alone() {
    type Program = fn() -> Command;
    let kinds: [(&str, Program); 6] = [
        ("hangs", pretending!("hangs")),
        ("dies", pretending!("dies")),
        ("wrong length", pretending!("wrong length")),
        ("too many pixels", pretending!("too many pixels")),
        ("too few pixels", pretending!("too few pixels")),
        ("nonsense", pretending!("nonsense")),
    ];
    for (kind, program) in kinds {
        let pdf = Pdf::open_with(file(b"any"), "", program, SOON).unwrap();
        assert_eq!(pdf.page_count(), 2);
        let start = Instant::now();
        let draw = |page| pdf.draw(page, (10, 10), 0..10);
        assert_eq!(draw(0), Err(PageError::Dangerous), "{kind}");
        assert!(start.elapsed() < Duration::from_secs(5), "{kind}");
        assert!(pdf.worker().is_none(), "{kind}: it is ended");

        // The page is not tried again. The other one is, by another process.
        assert_eq!(draw(0), Err(PageError::Dangerous), "{kind}");
        assert_eq!(pdf.0.record().deaths.len(), 1, "{kind}");
        assert_eq!(draw(1), Err(PageError::Dangerous), "{kind}");
        assert_eq!(pdf.0.record().deaths.len(), 2, "{kind}");

        // The reader asks again: this counts from the start.
        pdf.forgive();
        draw(0).unwrap_err();
        draw(1).unwrap_err();
        assert!(!pdf.0.record().is_refused);
    }
}

/// The window asks this itself, and a page can take its 20 seconds.
#[test]
fn the_window_does_not_wait_for_a_page_that_hangs() {
    let limit = Duration::from_secs(3);
    let pdf = Pdf::open_with(file(b"any"), "", pretending!("hangs"), limit).unwrap();
    let other = pdf.clone();
    let drawing = thread::spawn(move || other.draw(0, (10, 10), 0..10));
    while pdf.0.worker.try_lock().is_ok() {
        thread::sleep(Duration::from_millis(1));
    }
    let start = Instant::now();
    assert!(!pdf.is_fragile());
    pdf.forgive();
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(drawing.join().unwrap(), Err(PageError::Dangerous));
}

#[test]
fn three_ends_in_a_minute_and_the_file_is_left_alone() {
    let pdf = Pdf::open_with(file(b"any"), "", pretending!("dies"), SOON).unwrap();
    pdf.0.record().deaths = vec![Instant::now(); 2];
    assert_eq!(pdf.draw(0, (10, 10), 0..10), Err(PageError::Refused));
    assert_eq!(pdf.draw(1, (10, 10), 0..10), Err(PageError::Refused));
    assert_eq!(pdf.links(1), Err(PageError::Refused));
    assert!(pdf.worker().is_none(), "nothing starts any more");

    // Those of long ago do not count.
    pdf.forgive();
    let long_ago = Instant::now() - DEATHS_WITHIN - Duration::from_secs(1);
    pdf.0.record().deaths = vec![long_ago; 5];
    assert_eq!(pdf.draw(0, (10, 10), 0..10), Err(PageError::Dangerous));

    let opened = |program| Pdf::open_with(file(b"any"), "", program, SOON).err();
    let dangerous = Some(BookError::Dangerous);
    assert_eq!(opened(pretending!("dies at once")), dangerous);
    assert_eq!(opened(pretending!("never opens")), dangerous);
}

#[test]
fn a_page_is_drawn_at_the_size_asked_and_by_rows() {
    let red = "1 0 0 rg 0 50 100 50 re f";
    let pdf = open(&Paper::default().page((100, 100), red, "", "").bytes());
    assert_eq!(pdf.size(0), (100.0, 100.0));
    let pixel = |pixels: &[u8], width: usize, x: usize, y: usize| {
        let start = (y * width + x) * 4;
        [0, 1, 2, 3].map(|channel| pixels[start + channel])
    };
    let whole = pdf.draw(0, (200, 200), 0..200).unwrap();
    assert_eq!(whole.len(), 200 * 200 * 4);
    assert_eq!(pixel(&whole, 200, 100, 50), [255, 0, 0, 255], "the top");
    assert_eq!(pixel(&whole, 200, 100, 150), [255; 4], "paper");
    // The same rows, to the byte, when only some are asked.
    let part = pdf.draw(0, (200, 200), 60..140).unwrap();
    assert_eq!(part, whole[60 * 800..140 * 800]);

    assert_eq!(pdf.draw(0, (70_000, 10), 0..10), Err(PageError::TooLarge));
    assert_eq!(
        pdf.draw(0, (60_000, 60_000), 0..60_000),
        Err(PageError::TooLarge)
    );
    assert_eq!(pdf.draw(0, (10, 10), 5..5), Err(PageError::TooLarge));
    assert_eq!(pdf.draw(7, (10, 10), 0..10), Err(PageError::Damaged));
    assert!(pdf.draw(0, (10, 10), 0..10).is_ok(), "it goes on");
}

#[test]
fn a_turned_page_is_shown_and_read_the_right_way() {
    let words = "BT /F 12 Tf 0 1 -1 0 60 20 Tm (On its side) Tj ET";
    let paper = Paper::default().page((100, 200), words, "", "/Rotate 90");
    let pdf = open(&paper.bytes());
    assert_eq!(pdf.size(0), (200.0, 100.0));
    let text = pdf.words(0).unwrap();
    assert_eq!(text.text, "On its side");
    let [left, top, right, bottom] = text.places[0];
    assert!(left < right && top < bottom);
    // From the left, in the lower half of the page.
    assert!(left < 10_000 && top > 32_000, "{:?}", text.places[0]);
}

#[test]
fn words_come_line_by_line_and_column_by_column() {
    let pdf = open(
        &Paper::default()
            .text(
                &[
                    (50, 700, "The first col-"),
                    (50, 686, "umn ends here."),
                    (320, 700, "The second one"),
                    (320, 686, "is on the right."),
                ],
                "",
            )
            .page((100, 100), "0 0 50 50 re f", "", "")
            .bytes(),
    );
    let text = pdf.words(0).unwrap();
    assert_eq!(
        text.text,
        "The first col-\numn ends here.\nThe second one\nis on the right."
    );
    assert_eq!(pdf.words(1).unwrap().text, "");

    let words = Arc::new(Words::new(pdf));
    let find = |query: &str, first| -> Search {
        let parts = words.clone().search(query, first);
        let parts: Vec<Search> = iced::futures::executor::block_on(parts.collect());
        assert!(parts.last().unwrap().is_over);
        Search {
            found: parts.iter().flat_map(|part| part.found.clone()).collect(),
            without_words: parts.iter().map(|part| part.without_words).sum(),
            is_over: true,
        }
    };
    let found = find("COLUMN", 1);
    assert_eq!((found.found.len(), found.without_words), (1, 1));
    let areas = &found.found[0].areas;
    assert_eq!(areas.len(), 2, "over two lines");
    assert!(areas[0][2] < 0.5 && areas[1][1] > areas[0][1]);
    assert!(
        find("here. is", 0).found.is_empty(),
        "the columns stay apart"
    );
}

#[test]
fn the_contents_and_the_links_lead_to_their_places() {
    let mut paper = Paper::default();
    // The numbers of the pages, which come after the six objects that follow.
    let (first, second) = (10, 12);
    let one = paper.object(format!(
        "<< /Title (One) /Parent 9 0 R /Dest [{first} 0 R /XYZ 0 842 0] /Next 5 0 R /First 4 0 R >>"
    ));
    let inside = paper.object(format!(
        "<< /Title <FEFF00C9007400E9> /Dest [{first} 0 R /FitH 421] >>"
    ));
    let two = paper.object("<< /Title (Two) /A << /S /GoTo /D (named) >> /Next 3 0 R >>");
    assert_eq!((one, inside, two), (3, 4, 5));
    let link =
        |area: &str, goal: &str| format!("<< /Type /Annot /Subtype /Link /Rect [{area}] {goal} >>");
    let notes = [
        link("0 742 100 842", "/Dest (named)"),
        link("0 0 50 50", "/A << /S /URI /URI (https://example.org/a) >>"),
        link("0 0 50 50", "/A << /S /URI /URI (file:///etc/passwd) >>"),
        link("0 0 50 50", "/A << /S /Launch /F (sh) >>"),
        link("0 0 0 0", "/Dest (named)"),
    ];
    let names = paper.object(format!(
        "<< /Names [(named) << /D [{second} 0 R /XYZ null 421 null] >>] >>"
    ));
    let tree = paper.object(format!("<< /Dests << /Kids [{names} 0 R 7 0 R] >> >>"));
    paper.object("null");
    let notes = format!("/Annots [{}]", notes.join(" "));
    let pdf = open(
        &paper
            .page((595, 842), "", "", &notes)
            .page((595, 842), "", "", "")
            .root(&format!("/Outlines << /First 3 0 R >> /Names {tree} 0 R"))
            .bytes(),
    );
    let contents: Vec<_> = pdf
        .contents()
        .iter()
        .map(|entry| (entry.level, entry.name.as_str(), entry.page, entry.offset))
        .collect();
    // The third one leads back to the first: it is not followed.
    let expected = [(0, "One", 0, 0.0), (1, "Été", 0, 0.5), (0, "Two", 1, 0.5)];
    assert_eq!(contents, expected);

    let links = pdf.links(0).unwrap();
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(links[0].to, To::Page(1, 500));
    let [left, top, right, bottom] = links[0].area;
    assert!(left == 0.0 && top == 0.0 && (right - 0.168).abs() < 0.001);
    assert!((bottom - 0.1188).abs() < 0.001);
    assert_eq!(links[1].to, To::Address("https://example.org/a".into()));
}

#[test]
fn a_mark_tells_a_page_from_the_others_in_any_version() {
    let version = |pages: &[&str]| {
        let paper = pages.iter().fold(Paper::default(), |paper, words| {
            paper.text(&[(50, 700, words)], "")
        });
        let pdf = open(&paper.bytes());
        (0..pages.len())
            .map(|page| pdf.mark(page))
            .collect::<Vec<_>>()
    };
    let before = version(&["one", "two"]);
    let after = version(&["new", "one", "two and more"]);
    assert_eq!(before[0], after[1]);
    assert!(before[0] != before[1] && !after.contains(&before[1]));
}

#[test]
fn what_is_not_a_document_is_said_so() {
    let opened = |bytes: &[u8]| Pdf::open(file(bytes), "").err();
    assert_eq!(opened(b"%PDF-1.7 and nothing"), Some(BookError::Damaged));
    assert_eq!(opened(b""), Some(BookError::Damaged));
    assert_eq!(opened(&Paper::default().bytes()), Some(BookError::Damaged));
    let mut cut = Paper::default().text(&[(9, 9, "words")], "").bytes();
    cut.truncate(cut.len() - 60);
    assert_eq!(opened(&cut), None, "its index is made again");
}

/// Encrypted with "secret", made by Ghostscript from a page with one line.
pub const LOCKED: &[u8] = include_bytes!("tests/locked.pdf");

#[test]
fn a_password_opens_a_locked_file() {
    let opened = |password| Pdf::open(file(LOCKED), password);
    assert_eq!(opened("").err(), Some(BookError::Locked));
    assert_eq!(opened("wrong").err(), Some(BookError::WrongPassword));
    let pdf = opened("secret").unwrap();
    assert!(pdf.is_locked());
    assert_eq!(pdf.words(0).unwrap().text, "Behind the password");
    // Another process needs it again.
    *pdf.worker() = None;
    assert!(pdf.draw(0, (100, 141), 0..141).is_ok());

    let free = Paper::default().text(&[(9, 9, "words")], "").bytes();
    let free = Pdf::open(file(&free), "secret").unwrap();
    assert!(!free.is_locked(), "nobody asked for it");
}

/// A document whose first pages, so many, end the process that draws them. The last
/// one can be read. It is issue 1549 of hayro: a JPEG 2000 of 97 bytes that says it
/// has 100,000 x 100,000 pixels.
pub fn deadly(pages: usize) -> Vec<u8> {
    const JPEG_2000: [u8; 97] = {
        let mut bytes = [0; 97];
        let start = b"\xff\x4f\xff\x51\x00\x29\x00\x00\x00\x01\x86\xa0\x00\x01\x86\xa0\x00\x00\x00\x00\
            \x00\x00\x00\x00\x00\x01\x86\xa0\x00\x01\x86\xa0\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x07\x01\
            \x01\xff\x52\x00\x0c\x00\x00\x00\x01\x00\x00\x04\x04\x00\x01\xff\x5c\x00\x04\x40\x40\xff\x90\x00\
            \x0a\x00\x00\x00\x00\x00\x00\x00\x01\xff\x93";
        let mut place = 0;
        while place < start.len() {
            bytes[place] = start[place];
            place += 1;
        }
        bytes[95] = 0xff;
        bytes[96] = 0xd9;
        bytes
    };
    let mut paper = Paper::default();
    let picture = paper.stream(
        "/Type /XObject /Subtype /Image /Width 100000 /Height 100000 /Filter /JPXDecode \
         /ColorSpace /DeviceGray /BitsPerComponent 8",
        &JPEG_2000,
    );
    let resources = format!("/XObject << /P {picture} 0 R >>");
    for _ in 0..pages {
        paper = paper.page((200, 200), "q 200 0 0 200 0 0 cm /P Do Q", &resources, "");
    }
    paper.text(&[(50, 700, "still here")], "").bytes()
}

/// The files of the open issues of hayro 0.10, written from what they say.
#[test]
fn the_files_known_to_be_hostile_only_lose_their_page() {
    let after = |paper: Paper| paper.text(&[(50, 700, "still here")], "").bytes();
    let shown = |picture| format!("/XObject << /P {picture} 0 R >>");
    let draws = "q 200 0 0 200 0 0 cm /P Do Q";

    let huge = deadly(1);

    // 1588: a picture of one byte that says it has 40,000 x 40,000 pixels.
    let mut packed = Paper::default();
    let picture = packed.stream(
        "/Type /XObject /Subtype /Image /Width 40000 /Height 40000 /ColorSpace /DeviceGray \
         /BitsPerComponent 1",
        b"U",
    );
    let packed = after(packed.page((200, 200), draws, &shown(picture), ""));

    // 1865: patterns drawn with patterns, 14 times.
    let mut nested = Paper::default();
    let tile = "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 900 900] \
        /XStep 900 /YStep 900";
    let mut last = nested.stream(
        &format!("{tile} /Resources << >>"),
        b"1 0 0 rg 0 0 450 450 re f",
    );
    for _ in 0..14 {
        last = nested.stream(
            &format!("{tile} /Resources << /Pattern << /T {last} 0 R >> >>"),
            b"/Pattern cs /T scn 0 0 900 900 re f",
        );
    }
    let resources = format!("/Pattern << /T {last} 0 R >>");
    let nested = after(nested.page(
        (200, 200),
        "/Pattern cs /T scn 0 0 200 200 re f",
        &resources,
        "",
    ));

    // 1947: a picture of 200 million pixels by one.
    let mut wide = Paper::default();
    let picture = wide.stream(
        "/Type /XObject /Subtype /Image /Width 200000000 /Height 1 /ColorSpace /DeviceGray \
         /BitsPerComponent 8",
        b"abc",
    );
    let wide = after(wide.page((200, 200), draws, &shown(picture), ""));

    let limit = Duration::from_secs(4);
    for (name, bytes) in [
        ("1549", huge),
        ("1588", packed),
        ("1865", nested),
        ("1947", wide),
    ] {
        let pdf = Pdf::open_with(file(&bytes), "", itself, limit).unwrap();
        let start = Instant::now();
        let drawn = pdf.draw(0, (600, 600), 0..600);
        eprintln!(
            "{name}: {:?} in {:?}",
            drawn.as_ref().map(Vec::len),
            start.elapsed()
        );
        assert!(start.elapsed() < limit + Duration::from_secs(3), "{name}");
        // The next page is there whatever happened to the first.
        assert_eq!(pdf.words(1).unwrap().text, "still here", "{name}");
        assert!(pdf.draw(1, (600, 849), 0..849).is_ok(), "{name}");
    }
}

#[test]
fn five_hundred_pages_stay_within_the_limits() {
    let mut paper = Paper::default();
    for number in 0..500 {
        let lines: Vec<String> = (0..50)
            .map(|line| format!("Page {number}, line {line}"))
            .collect();
        let lines: Vec<(u32, u32, &str)> = (0..)
            .zip(&lines)
            .map(|(rank, words)| (50, 780 - rank * 14, words.as_str()))
            .collect();
        paper = paper.text(&lines, "");
    }
    let pdf = open(&paper.bytes());
    let process = pdf.worker().as_ref().unwrap().child.id();
    for page in 0..500 {
        let pixels = pdf.draw(page, (300, 424), 0..424).unwrap();
        assert!(pixels.iter().any(|channel| *channel < 200), "page {page}");
        assert!(pdf.words(page).unwrap().text.ends_with("line 49"));
    }
    let same = pdf.worker().as_ref().unwrap().child.id();
    assert_eq!(process, same, "one process does it all");
    assert!(!pdf.is_fragile());
}

/// The limits are set by the process itself: it says them.
#[test]
fn the_process_has_limits_and_ends_with_its_owner() {
    let bytes = Paper::default().text(&[(9, 9, "words")], "").bytes();
    let pdf = open(&bytes);
    let process = pdf.worker().as_ref().unwrap().child.id();
    let limits = std::fs::read_to_string(format!("/proc/{process}/limits")).unwrap();
    let limit = |name: &str| {
        let line = limits.lines().find(|line| line.starts_with(name)).unwrap();
        line[name.len()..]
            .split_whitespace()
            .next()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        limit("Max address space"),
        ((2 << 30) + bytes.len()).to_string()
    );
    assert_eq!(limit("Max core file size"), "0");
    let clone = pdf.clone();
    drop(pdf);
    assert!(clone.draw(0, (10, 14), 0..14).is_ok());
    drop(clone);
    assert!(!Path::new(&format!("/proc/{process}")).exists());
}

/// Draws the pages of the files of a folder, to know whether PDF can be read here:
/// `LEVOIRE_TRIAL=/some/folder cargo test --release -- --ignored --nocapture trial`
#[test]
#[ignore = "needs a folder of PDF files"]
fn trial() {
    let folder = std::env::var_os("LEVOIRE_TRIAL").expect("LEVOIRE_TRIAL is a folder");
    let mut left = vec![PathBuf::from(folder)];
    let (mut files, mut unreadable, mut locked, mut times) = (0, 0, 0, Vec::new());
    while let Some(path) = left.pop() {
        if path.is_dir() && !path.is_symlink() {
            let inside = std::fs::read_dir(&path).into_iter().flatten().flatten();
            left.extend(inside.map(|entry| entry.path()));
        }
        if !path.is_file() || !crate::archive::is_document(&path) {
            continue;
        }
        files += 1;
        let pdf = match Pdf::open(File::open(&path).unwrap(), "") {
            Ok(pdf) => pdf,
            Err(BookError::Locked) => {
                locked += 1;
                continue;
            }
            Err(error) => {
                unreadable += 1;
                println!("{error:?}: {}", path.display());
                continue;
            }
        };
        for page in 0..pdf.page_count() {
            let (width, height) = pdf.size(page);
            let height = (1920.0 * height / width).round() as u32;
            let start = Instant::now();
            // What a window shows of a page as wide as the screen, and around it.
            let drawn = pdf.draw(page, (1920, height), 0..height.min(4_000));
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            if let Err(error) = drawn {
                println!("{error:?}: page {} of {}", page + 1, path.display());
            }
        }
    }
    times.sort_by(f64::total_cmp);
    let at = |share: f64| {
        times
            .get((times.len() as f64 * share) as usize)
            .unwrap_or(&0.0)
    };
    println!(
        "{files} files, {unreadable} cannot be read, {locked} with a password, {} pages\n\
         a page takes {:.1} ms (median), {:.1} ms (9 in 10), {:.1} ms (99 in 100)",
        times.len(),
        at(0.5),
        at(0.9),
        at(0.99),
    );
}
