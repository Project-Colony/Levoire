//! The books that are not a CBZ: a folder of pictures, and the archives that
//! have to be read or unpacked in another way.

use super::*;

/// Builds a CBT, in the order the files are added.
pub struct Cbt(tar::Builder<Vec<u8>>);

impl Cbt {
    pub fn new() -> Self {
        Self(tar::Builder::new(Vec::new()))
    }

    pub fn file(mut self, name: &str, bytes: impl AsRef<[u8]>) -> Self {
        let bytes = bytes.as_ref();
        let mut header = Self::header(bytes.len() as u64);
        self.0.append_data(&mut header, name, bytes).unwrap();
        self
    }

    fn header(size: u64) -> tar::Header {
        let mut header = tar::Header::new_gnu();
        header.set_size(size);
        header.set_mode(0o644);
        header
    }

    pub fn bytes(self) -> Vec<u8> {
        self.0.into_inner().unwrap()
    }
}

/// A number as RAR 5 writes it: seven bits in each byte.
fn number(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value >= 0x80 {
        bytes.push(value as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
    bytes
}

/// A RAR 5 archive whose files are not compressed. No free program makes one.
pub fn rar(files: &[(&str, &[u8])]) -> Vec<u8> {
    fn block(archive: &mut Vec<u8>, fields: &[u8]) {
        let mut block = number(fields.len() as u64);
        block.extend(fields);
        archive.extend(crc32fast::hash(&block).to_le_bytes());
        archive.extend(block);
    }
    let mut archive = b"Rar!\x1a\x07\x01\x00".to_vec();
    // The start of the archive: its type, then two empty sets of flags.
    block(&mut archive, &[1, 0, 0]);
    for (name, bytes) in files {
        const HAS_DATA: u8 = 2;
        const HAS_CHECKSUM: u8 = 4;
        let size = number(bytes.len() as u64);
        let mut fields = vec![2, HAS_DATA];
        fields.extend(&size);
        fields.push(HAS_CHECKSUM);
        fields.extend(&size);
        // The attributes of the file, its checksum, no compression, Unix.
        fields.extend(number(0o100_644));
        fields.extend(crc32fast::hash(bytes).to_le_bytes());
        fields.extend([0, 1]);
        fields.extend(number(name.len() as u64));
        fields.extend(name.as_bytes());
        block(&mut archive, &fields);
        archive.extend(*bytes);
    }
    block(&mut archive, &[5, 0, 0]);
    archive
}

fn write_all(folder: &Path, names: &[&str]) {
    fs::create_dir_all(folder).unwrap();
    for name in names {
        fs::write(folder.join(name), name).unwrap();
    }
}

#[test]
fn a_folder_of_pictures_is_a_book() {
    let folder = tempfile::tempdir().unwrap();
    let book = folder.path().join("Ch 9.5");
    write_all(&book, &["10.jpg", "9.png", "11.webp", "notes.txt"]);
    fs::write(
        book.join("ComicInfo.xml"),
        "<ComicInfo><Title>Neuf</Title></ComicInfo>",
    )
    .unwrap();

    let archive = Archive::open(&book).unwrap();
    assert_eq!(names(&archive), ["9.png", "10.jpg", "11.webp"]);
    assert_eq!(archive.page(1).unwrap(), b"10.jpg");
    assert_eq!(archive.page_head(2).unwrap(), b"11.webp");
    assert_eq!(archive.info().title.as_deref(), Some("Neuf"));
    assert_eq!(archive.page_mark(0), (None, 5));

    fs::remove_file(book.join("10.jpg")).unwrap();
    assert!(archive.page(1).is_err(), "gone, and the others stay");
    assert!(archive.page(2).is_ok());
}

#[test]
fn a_folder_with_a_book_or_too_few_pages_is_not_one() {
    let folder = tempfile::tempdir().unwrap();
    let is_book = |name: &str, files: &[&str]| {
        let folder = folder.path().join(name);
        write_all(&folder, files);
        folder::parts(&folder).unwrap().is_some()
    };
    assert!(is_book("three", &["1.jpg", "2.jpg", "3.jpg"]));
    assert!(!is_book("two", &["1.jpg", "2.jpg"]));
    assert!(!is_book("cover", &["1.jpg", "2.jpg", "cover.jpg"]));
    assert!(!is_book("series", &["1.jpg", "2.jpg", "3.jpg", "Ch 1.cbr"]));
}

#[test]
fn a_tar_archive_is_read_in_place_whatever_its_name() {
    let bytes = Cbt::new()
        .file("b/10.png", "ten")
        .file("b/9.png", "nine")
        .file("ComicInfo.xml", "<ComicInfo><Number>4</Number></ComicInfo>")
        .bytes();
    let archive = open_bytes(&bytes).unwrap();
    assert_eq!(names(&archive), ["b/9.png", "b/10.png"]);
    assert_eq!(archive.page_head(1).unwrap(), b"ten");
    assert_eq!(archive.page_mark(1), (None, 3), "not read yet");
    assert_eq!(archive.page(1).unwrap(), b"ten");
    assert_eq!(archive.page_mark(1), (Some(crc32fast::hash(b"ten")), 3));
    assert_eq!(archive.info().number.as_deref(), Some("4"));

    let zip = Cbz::new().file("9.png", "nine").file("10.png", "ten");
    let zip = open_bytes(&zip.bytes()).unwrap();
    assert_eq!(key(&zip), key(&archive), "the same pages, packed otherwise");
}

/// A name is only shown and a link leads nowhere, or a book could show the
/// other pictures of the disk.
#[test]
fn a_tar_archive_does_not_lead_out_of_itself() {
    let folder = tempfile::tempdir().unwrap();
    let secret = folder.path().join("secret.png");
    fs::write(&secret, "secret").unwrap();

    let mut book = Cbt::new().file("1.png", "one");
    for kind in [tar::EntryType::Symlink, tar::EntryType::Link] {
        let mut header = Cbt::header(0);
        header.set_entry_type(kind);
        book.0.append_link(&mut header, "2.png", &secret).unwrap();
    }
    let mut header = Cbt::header(4);
    header.as_old_mut().name[..14].copy_from_slice(b"../escaped.png");
    header.set_cksum();
    book.0.append(&header, &b"four"[..]).unwrap();

    let path = save(&folder.path().join("a.cbt"), &book.bytes());
    let archive = Archive::open(&path).unwrap();
    assert_eq!(names(&archive), ["1.png", "../escaped.png"]);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
}

#[test]
fn a_cut_tar_archive_keeps_what_comes_before_the_cut() {
    let bytes = Cbt::new()
        .file("1.png", vec![1; 5_000])
        .file("2.png", vec![2; 5_000])
        .file("3.png", vec![3; 5_000])
        .bytes();
    let archive = open_bytes(&bytes[..bytes.len() / 2]).unwrap();
    assert_eq!(names(&archive), ["1.png", "2.png"]);
    assert_eq!(archive.page(0).unwrap(), [1; 5_000]);
    assert_eq!(archive.page(1), Err(PageError::Damaged));
    assert!(archive.is_partial() && !open_bytes(&bytes).unwrap().is_partial());
}

#[test]
fn a_tar_archive_with_too_many_files_is_refused() {
    let mut book = Cbt::new();
    for number in 0..=MAX_ENTRIES {
        book = book.file(&format!("{number}.png"), "");
    }
    assert_eq!(open_bytes(&book.bytes()).unwrap_err(), BookError::TooLarge);
}

/// The real program. Nothing is tested where it is not installed.
#[test]
fn a_rar_archive_is_unpacked_whatever_its_name() {
    let bytes = rar(&[
        ("Ch 1/10.png", &[7; 200_000]),
        ("Ch 1/9.png", b"nine"),
        ("ComicInfo.xml", b"<ComicInfo><Title>T</Title></ComicInfo>"),
    ]);
    if !unpack::is_possible() {
        assert_eq!(open_bytes(&bytes).unwrap_err(), BookError::NoTool);
        return;
    }
    let archive = open_bytes(&bytes).unwrap();
    assert_eq!(names(&archive), ["Ch 1/9.png", "Ch 1/10.png"]);
    assert_eq!(archive.page(1).unwrap(), vec![7; 200_000]);
    assert_eq!(archive.info().title.as_deref(), Some("T"));

    assert!(!archive.is_partial());

    let half = open_bytes(&bytes[..100_000]).unwrap();
    assert_eq!(names(&half), ["Ch 1/10.png"], "cut in its first page");
    assert!(half.is_partial());
    let end = open_bytes(&bytes[..bytes.len() - 60]).unwrap();
    assert_eq!(end.page(1).unwrap(), vec![7; 200_000]);
}

/// One byte is enough to lose all the pages that follow.
#[test]
fn a_rar_archive_with_a_broken_header_says_that_pages_are_missing() {
    if !unpack::is_possible() {
        return;
    }
    let names: Vec<String> = (1..=8).map(|number| format!("{number:03}.png")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), name.as_bytes()))
        .collect();
    let mut bytes = rar(&files);
    let third = bytes.windows(7).position(|name| name == b"003.png");
    bytes[third.unwrap()] ^= 0xff;
    let archive = open_bytes(&bytes).unwrap();
    assert!(archive.page_count() < 8);
    assert!(archive.is_partial());
}

/// In a text of the format mtree, bsdtar would find the names of other files
/// of the disk, and put them in the book.
#[test]
fn a_text_that_names_other_files_never_reaches_bsdtar() {
    let folder = tempfile::tempdir().unwrap();
    let secret = folder.path().join("secret.png");
    fs::write(&secret, "secret").unwrap();
    let text = format!("#mtree\n./1.png type=file contents={}\n", secret.display());
    for name in ["evil.cbr", "evil.cb7", "evil.cbt", "evil.cbz"] {
        let path = save(&folder.path().join(name), text.as_bytes());
        assert!(!is_packed(&path));
        assert_eq!(Archive::open(&path).unwrap_err(), BookError::Damaged);
    }
}

#[test]
fn only_the_beginning_of_a_file_says_what_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let packed = |bytes: &[u8]| is_packed(&save(&folder.path().join("a.cbz"), bytes));
    assert!(packed(b"Rar!\x1a\x07\x00 and more"));
    assert!(packed(b"7z\xbc\xaf\x27\x1c and more"));
    assert!(!packed(b"Rar! is a program"));
    assert!(!packed(b" 7z\xbc\xaf\x27\x1c"));
    assert!(!packed(b""));
    assert!(!is_packed(folder.path()));
}
