//! bsdtar replaced by small programs that behave badly.

#![cfg(unix)]

use super::*;
use std::time::Instant;
use tempfile::TempDir;

struct Desk {
    folder: TempDir,
    tool: PathBuf,
}

impl Desk {
    /// A program made of these lines.
    fn new(script: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let tool = folder.path().join("bsdtar");
        let text = folder.path().join("script");
        fs::write(&text, format!("#!/bin/sh\n{script}\n")).unwrap();
        // Written by another program: a file still open for writing somewhere
        // in this one cannot be run.
        let mut install = Command::new("install");
        let done = install.args(["-m", "755"]).args([&text, &tool]).status();
        assert!(done.unwrap().success());
        fs::write(folder.path().join("packed"), "what is packed").unwrap();
        Self { folder, tool }
    }

    fn run(&self, limits: &Limits) -> Result<Unpacked, BookError> {
        let packed = File::open(self.folder.path().join("packed")).unwrap();
        let room = self.folder.path().join("room");
        unpack_with(&self.tool, &packed, &room, limits)
    }

    fn files_left(&self) -> usize {
        fs::read_dir(self.folder.path().join("room"))
            .unwrap()
            .count()
    }
}

const SMALL: Limits = Limits {
    most: 10 << 20,
    left: 0,
    patience: Duration::from_millis(300),
};

fn contents(unpacked: Unpacked) -> String {
    let mut file = unpacked.file;
    let mut contents = String::new();
    file.rewind().unwrap();
    file.read_to_string(&mut contents).unwrap();
    contents
}

#[test]
fn the_archive_comes_through_the_input_and_leaves_no_file() {
    let desk = Desk::new("echo \"$LC_ALL $@\"; cat");
    let unpacked = desk.run(&SMALL).unwrap();
    assert_eq!(unpacked.problem, None);
    assert_eq!(
        contents(unpacked),
        "C.UTF-8 --passphrase levoire -cf - @-\nwhat is packed"
    );
    assert_eq!(desk.files_left(), 0);
}

#[test]
fn an_endless_answer_is_stopped() {
    let desk = Desk::new("exec yes");
    let start = Instant::now();
    assert_eq!(desk.run(&SMALL).err(), Some(BookError::TooLarge));
    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!(desk.files_left(), 0);
}

#[test]
fn a_program_that_says_nothing_is_stopped() {
    let desk = Desk::new("exec sleep 60");
    let start = Instant::now();
    assert_eq!(desk.run(&SMALL).err(), Some(BookError::Damaged));
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn what_came_before_an_error_is_kept_with_its_reason() {
    let desk = Desk::new("echo before; echo 'Error: bad data' >&2; exit 1");
    let unpacked = desk.run(&SMALL).unwrap();
    assert_eq!(unpacked.problem, Some(BookError::Damaged));
    assert_eq!(contents(unpacked), "before\n");

    let desk = Desk::new("echo 'The archive header is Encrypted' >&2; exit 1");
    let unpacked = desk.run(&SMALL).unwrap();
    assert_eq!(unpacked.problem, Some(BookError::Locked));
}

/// What the version 3.8.9 of Windows says, before it reads anything.
#[test]
fn a_version_that_fails_on_the_password_option_is_run_without_it() {
    let desk = Desk::new(
        "[ \"$1\" = -cf ] && exec cat\n\
         echo \"PROGRAMMER ERROR: Function 'archive_read_add_passphrase' invoked\" >&2; exit 1",
    );
    let unpacked = desk.run(&SMALL).unwrap();
    assert_eq!(unpacked.problem, None);
    assert_eq!(contents(unpacked), "what is packed");
}

/// A program that waits for someone to read its complaints would never end.
#[test]
fn a_flood_of_complaints_blocks_nothing() {
    let desk = Desk::new("yes complaint | head -c 1000000 >&2; echo done");
    let unpacked = desk.run(&SMALL).unwrap();
    assert_eq!(contents(unpacked), "done\n");
}

#[test]
fn a_disk_without_room_is_left_alone() {
    let desk = Desk::new("echo started > \"$0.started\"; echo x");
    let full = Limits {
        left: u64::MAX,
        ..SMALL
    };
    assert_eq!(desk.run(&full).err(), Some(BookError::NoRoom));
    assert!(!desk.folder.path().join("bsdtar.started").exists());
}

#[test]
fn a_program_that_only_has_the_name_is_not_bsdtar() {
    assert!(is_bsdtar(
        &Desk::new("echo 'bsdtar 3.8.11 - libarchive'").tool
    ));
    assert!(!is_bsdtar(&Desk::new("echo 'tar (GNU tar) 1.35'").tool));
    assert!(!is_bsdtar(Path::new("/nowhere/bsdtar")));
}
