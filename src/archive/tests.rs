use super::*;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Builds a CBZ, in the order the files are added.
pub struct Cbz(ZipWriter<Cursor<Vec<u8>>>);

impl Cbz {
    pub fn new() -> Self {
        Self(ZipWriter::new(Cursor::new(Vec::new())))
    }

    pub fn file(mut self, name: &str, bytes: impl AsRef<[u8]>) -> Self {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        self.0.start_file(name, options).unwrap();
        self.0.write_all(bytes.as_ref()).unwrap();
        self
    }

    pub fn bytes(self) -> Vec<u8> {
        self.0.finish().unwrap().into_inner()
    }

    pub fn save(self, path: &Path) -> PathBuf {
        save(path, &self.bytes())
    }
}

fn save(path: &Path, bytes: &[u8]) -> PathBuf {
    fs::write(path, bytes).unwrap();
    path.to_path_buf()
}

fn open_bytes(bytes: &[u8]) -> Result<Archive, BookError> {
    let folder = tempfile::tempdir().unwrap();
    Archive::open(&save(&folder.path().join("book.cbz"), bytes))
}

fn names(archive: &Archive) -> Vec<&str> {
    (0..archive.page_count())
        .map(|page| archive.page_name(page))
        .collect()
}

fn key(archive: &Archive) -> u64 {
    pages_key(&archive.page_keys())
}

/// Replaces a field of the only entry of an archive in its index.
fn patch_index(bytes: &mut [u8], offset: usize, value: &[u8]) {
    let index = bytes
        .windows(4)
        .rposition(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes[index + offset..][..value.len()].copy_from_slice(value);
}

#[test]
fn pages_come_in_natural_order_without_what_is_not_a_page() {
    let archive = open_bytes(
        &Cbz::new()
            .file("Ch 10/1.jpg", "g")
            .file("Ch 2/10.webp", "f")
            .file("Ch 2/9.PNG", "d")
            .file("Ch 2/9.5.jpeg", "e")
            .file("Thumbs.db", "x")
            .file("credits.txt", "x")
            .file("__MACOSX/Ch 2/._9.png", "x")
            .file("Ch 2/._10.webp", "x")
            .file(".hidden/3.png", "x")
            .file("Ch 10/2.avif", "h")
            .bytes(),
    )
    .unwrap();

    assert_eq!(
        names(&archive),
        [
            "Ch 2/9.PNG",
            "Ch 2/9.5.jpeg",
            "Ch 2/10.webp",
            "Ch 10/1.jpg",
            "Ch 10/2.avif"
        ]
    );
    assert_eq!(archive.page(1).unwrap(), b"e");
    assert_eq!(archive.page(3).unwrap(), b"g");
}

/// The names are only ever compared and shown, so these are pages like others
/// and nothing appears next to the archive.
#[test]
fn names_that_point_outside_the_archive_are_harmless() {
    let folder = tempfile::tempdir().unwrap();
    let inside = folder.path().join("library");
    fs::create_dir(&inside).unwrap();
    let path = Cbz::new()
        .file("../../escaped.png", "a")
        .file("/tmp/levoire-escaped.png", "b")
        .file("C:\\Windows\\evil.png", "c")
        .file("nul\0byte.png", "d")
        .file("", "e")
        .file("/", "f")
        .save(&inside.join("book.cbz"));

    let archive = Archive::open(&path).unwrap();
    assert_eq!(archive.page_count(), 4);
    let mut contents: Vec<_> = (0..4).map(|page| archive.page(page).unwrap()).collect();
    contents.sort();
    assert_eq!(contents, [b"a", b"b", b"c", b"d"]);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&inside).unwrap().count(), 1);
}

#[test]
fn a_page_that_swells_beyond_the_limit_is_refused() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("bomb.png", SimpleFileOptions::default())
        .unwrap();
    let zeros = vec![0; 1 << 20];
    for _ in 0..=(MAX_PAGE >> 20) {
        writer.write_all(&zeros).unwrap();
    }
    let mut bytes = writer.finish().unwrap().into_inner();
    assert!(bytes.len() < 1 << 20, "{} bytes", bytes.len());

    let archive = open_bytes(&bytes).unwrap();
    assert_eq!(archive.page(0), Err(PageError::TooLarge));
    assert_eq!(archive.page_head(0).unwrap().len() as u64, HEAD);

    // The same page that claims to be small.
    patch_index(&mut bytes, 24, &100_u32.to_le_bytes());
    let archive = open_bytes(&bytes).unwrap();
    assert!(archive.page(0).is_err());
}

#[test]
fn a_changed_byte_is_noticed_and_the_other_pages_stay() {
    let mut bytes = Cbz::new()
        .file("1.png", [7; 64])
        .file("2.png", "second")
        .bytes();
    patch_index(&mut bytes, 16, &0xdead_beef_u32.to_le_bytes());
    let archive = open_bytes(&bytes).unwrap();
    assert_eq!(archive.page(1), Err(PageError::Damaged));
    assert_eq!(archive.page(0).unwrap(), [7; 64]);
}

/// A download that stopped has lost its index, which is at the end.
#[test]
fn the_pages_of_a_cut_archive_are_found_again() {
    let whole = Cbz::new()
        .file("ComicInfo.xml", "<ComicInfo><Title>T</Title></ComicInfo>")
        .file("2.png", vec![2; 5_000])
        .file("10.png", vec![10; 5_000])
        .file("9.png", (0..=255).cycle().take(5_000).collect::<Vec<u8>>())
        .bytes();
    let last = whole
        .windows(4)
        .rposition(|window| window == b"PK\x03\x04")
        .unwrap();

    let archive = open_bytes(&whole[..last + 60]).unwrap();
    assert_eq!(names(&archive), ["2.png", "9.png", "10.png"]);
    assert_eq!(archive.page(0).unwrap(), vec![2; 5_000]);
    assert_eq!(archive.page(1), Err(PageError::Damaged), "the cut one");
    assert_eq!(archive.page(2).unwrap(), vec![10; 5_000]);
    assert_eq!(archive.info().title.as_deref(), Some("T"));
    assert!(archive.is_partial());

    // Cut in its index, after the last page: nothing is missing.
    let index = whole.windows(4).position(|window| window == b"PK\x01\x02");
    let archive = open_bytes(&whole[..index.unwrap() + 10]).unwrap();
    assert_eq!((archive.page_count(), archive.is_partial()), (3, false));
    assert!(!open_bytes(&whole).unwrap().is_partial());
}

#[test]
fn a_broken_header_only_loses_its_page() {
    let mut bytes = Cbz::new()
        .file("1.png", "a")
        .file("2.png", "b")
        .file("3.png", "c")
        .bytes();
    let second = bytes[4..]
        .windows(4)
        .position(|window| window == b"PK\x03\x04")
        .unwrap();
    bytes[second + 4..second + 10].fill(0);
    let index = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes.truncate(index);

    let archive = open_bytes(&bytes).unwrap();
    assert_eq!(names(&archive), ["1.png", "3.png"]);
    assert_eq!(archive.page(1).unwrap(), b"c");
}

#[test]
fn thousands_of_pages_open_and_too_many_files_do_not() {
    let book = |count: usize| {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for number in 0..count {
            writer.start_file(format!("{number}.png"), options).unwrap();
        }
        writer.finish().unwrap().into_inner()
    };
    let archive = open_bytes(&book(MAX_ENTRIES)).unwrap();
    assert_eq!(archive.page_count(), MAX_ENTRIES);
    assert_eq!(archive.page_name(MAX_ENTRIES - 1), "19999.png");
    assert_eq!(
        open_bytes(&book(MAX_ENTRIES + 1)).unwrap_err(),
        BookError::TooLarge
    );
}

#[test]
fn what_is_not_a_book_says_why() {
    assert_eq!(open_bytes(b"").unwrap_err(), BookError::Damaged);
    assert_eq!(open_bytes(&[0x42; 70_000]).unwrap_err(), BookError::Damaged);
    assert_eq!(
        open_bytes(&Cbz::new().bytes()).unwrap_err(),
        BookError::NoPages
    );
    assert_eq!(
        open_bytes(&Cbz::new().file("a.txt", "x").bytes()).unwrap_err(),
        BookError::NoPages
    );

    let folder = tempfile::tempdir().unwrap();
    assert_eq!(
        Archive::open(&folder.path().join("none.cbz")).unwrap_err(),
        BookError::Missing
    );
    assert_eq!(
        Archive::open(folder.path()).unwrap_err(),
        BookError::NotSupported,
        "a folder without pictures"
    );
}

/// The file is only as long as it says, and takes no space.
#[test]
fn an_archive_above_the_size_limit_is_not_read() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("huge.cbz");
    let file = File::create(&path).unwrap();
    if file.set_len(MAX_FILE + 1).is_ok() {
        assert_eq!(Archive::open(&path).unwrap_err(), BookError::TooLarge);
    }
}

#[test]
fn a_page_behind_a_password_or_a_strange_compression_is_named_as_such() {
    let mut bytes = Cbz::new().file("1.png", "secret").bytes();
    // The flag that says "encrypted", in the index.
    patch_index(&mut bytes, 8, &1_u16.to_le_bytes());
    assert_eq!(open_bytes(&bytes).unwrap().page(0), Err(PageError::Locked));

    let mut bytes = Cbz::new().file("1.png", "squeezed").bytes();
    patch_index(&mut bytes, 10, &14_u16.to_le_bytes());
    assert_eq!(
        open_bytes(&bytes).unwrap().page(0),
        Err(PageError::Unsupported)
    );
}

#[test]
fn clones_read_the_same_file_from_several_threads() {
    let mut book = Cbz::new();
    for number in 0..8_u8 {
        book = book.file(&format!("{number}.png"), vec![number; 100_000]);
    }
    let archive = open_bytes(&book.bytes()).unwrap();
    std::thread::scope(|scope| {
        for page in 0..8 {
            let archive = archive.clone();
            scope.spawn(move || {
                for _ in 0..20 {
                    assert_eq!(archive.page(page).unwrap(), vec![page as u8; 100_000]);
                }
            });
        }
    });
}

#[test]
fn only_the_formats_levoire_reads_are_books() {
    assert!(is_book(Path::new("a/b.cbz")));
    assert!(is_book(Path::new("B.CBZ")));
    assert!(is_book(Path::new("a.cbr")) && is_book(Path::new("a.Cb7")));
    assert_eq!(is_book(Path::new("a.pdf")), cfg!(target_os = "linux"));
    for other in ["a.mobi", "a.zip", "cbz", ".cbz"] {
        assert!(!is_book(Path::new(other)), "{other}");
    }
}

#[test]
fn a_page_is_found_again_in_another_version_of_the_file() {
    let before = open_bytes(&Cbz::new().file("1.png", "a").file("2.png", "b").bytes()).unwrap();
    let after = open_bytes(
        &Cbz::new()
            .file("0.png", "credits")
            .file("1.png", "a")
            .file("2.png", "b")
            .file("3.png", "credits")
            .bytes(),
    )
    .unwrap();
    let (checksum, size) = before.page_mark(1);
    assert_eq!(after.find_page(checksum.unwrap(), Some(size), 1), Some(2));
    assert_eq!(after.find_page(checksum.unwrap(), None, 1), Some(2));
    assert_eq!(after.find_page(checksum.unwrap(), Some(9), 1), None);
    let credits = after.page_mark(0).0.unwrap();
    assert_eq!(after.find_page(credits, None, 3), Some(3));
    assert_eq!(after.find_page(0, None, 0), None);
    assert_ne!(key(&before), key(&after));
}

#[test]
fn the_key_of_the_pages_ignores_what_a_tool_changes() {
    let page = vec![7; 10_000];
    let plain = open_bytes(&Cbz::new().file("1.png", &page).bytes()).unwrap();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    writer.start_file("folder/001.png", stored).unwrap();
    writer.write_all(&page).unwrap();
    writer.start_file("ComicInfo.xml", stored).unwrap();
    let tagged = open_bytes(&writer.finish().unwrap().into_inner()).unwrap();
    assert_eq!(key(&plain), key(&tagged));
}

#[test]
fn the_parts_of_a_volume_come_from_its_folders_or_its_description() {
    let book = |info: &str| {
        let archive = open_bytes(
            &Cbz::new()
                .file("cover.png", "x")
                .file("Ch 1/1.png", "a")
                .file("Ch 1/2.png", "b")
                .file("Ch 2/1.png", "c")
                .file("ComicInfo.xml", info)
                .bytes(),
        )
        .unwrap();
        archive.parts(&archive.info())
    };
    assert_eq!(book(""), [(0, "Ch 1".into()), (2, "Ch 2".into())]);
    let info = "<ComicInfo><Pages><Page Image=\"3\" Bookmark=\"Fin\"/>\
                <Page Image=\"99\" Bookmark=\"x\"/></Pages></ComicInfo>";
    assert_eq!(book(info), [(3, "Fin".into())]);

    let one = open_bytes(&Cbz::new().file("a/1.png", "a").file("a/2.png", "b").bytes()).unwrap();
    assert!(one.parts(&one.info()).is_empty());
}

/// Bytes changed at random, always the same way, in a real book. Whatever
/// comes out, it has to come out.
#[test]
fn a_garbled_book_never_brings_the_program_down() {
    use crate::picture::{self, tests::page};
    use image::ImageFormat;

    let book = Cbz::new()
        .file("ComicInfo.xml", "<ComicInfo><Title>T</Title></ComicInfo>")
        .file("1.jpg", page(60, 90, ImageFormat::Jpeg))
        .file("2.png", page(60, 90, ImageFormat::Png))
        .file("3.webp", page(60, 90, ImageFormat::WebP))
        .file("4.gif", page(60, 90, ImageFormat::Gif))
        .bytes();
    let mut seed = 1_u32;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below
    };
    let folder = tempfile::tempdir().unwrap();
    let mut shown = 0;
    for round in 0..400 {
        let mut garbled = book.clone();
        for _ in 0..=round % 8 {
            let place = random(garbled.len());
            garbled[place] = random(256) as u8;
        }
        if round % 5 == 0 {
            garbled.truncate(random(book.len()));
        }
        let Ok(archive) = Archive::open(&save(&folder.path().join("a.cbz"), &garbled)) else {
            continue;
        };
        archive.info();
        for number in 0..archive.page_count() {
            // Garbled pixels too, which the checksum would have refused.
            let mut bytes = archive.page_head(number).unwrap_or_default();
            if !bytes.is_empty() {
                let place = random(bytes.len());
                bytes[place] = random(256) as u8;
            }
            let _ = picture::decode(&bytes, 30);
            let page = archive.page(number);
            shown += usize::from(page.is_ok_and(|page| picture::decode(&page, 30).is_ok()));
        }
    }
    assert!(shown > 500, "the untouched pages still show: {shown}");
}

pub mod containers;
