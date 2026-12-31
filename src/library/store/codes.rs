//! How things are written in the database. The words stay the same for ever,
//! whatever the types are called.

use crate::archive::BookError;
use crate::reader::{Direction, Fit, Mode};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub fn mode_code(mode: Mode) -> &'static str {
    match mode {
        Mode::Page => "page",
        Mode::Strip => "strip",
    }
}

pub fn mode_from(code: String) -> Option<Mode> {
    match code.as_str() {
        "page" => Some(Mode::Page),
        "strip" => Some(Mode::Strip),
        _ => None,
    }
}

pub fn direction_code(direction: Direction) -> &'static str {
    match direction {
        Direction::LeftToRight => "ltr",
        Direction::RightToLeft => "rtl",
    }
}

pub fn direction_from(code: String) -> Option<Direction> {
    match code.as_str() {
        "ltr" => Some(Direction::LeftToRight),
        "rtl" => Some(Direction::RightToLeft),
        _ => None,
    }
}

pub fn fit_code(fit: Fit) -> &'static str {
    match fit {
        Fit::Page => "page",
        Fit::Width => "width",
    }
}

pub fn fit_from(code: String) -> Option<Fit> {
    match code.as_str() {
        "page" => Some(Fit::Page),
        "width" => Some(Fit::Width),
        _ => None,
    }
}

/// A colour is a number like 0x3e90c9.
pub fn colour_code([red, green, blue]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, red, green, blue])
}

pub fn colour_from(code: u32) -> [u8; 3] {
    let [_, red, green, blue] = code.to_be_bytes();
    [red, green, blue]
}

/// Only for the errors that stay as long as the file does not change. The
/// others are never saved.
pub fn problem_code(error: &BookError) -> &'static str {
    match error {
        BookError::TooLarge => "too large",
        BookError::NoPages => "no pages",
        BookError::Locked => "locked",
        BookError::NoTool => "no tool",
        BookError::Protected => "protected",
        BookError::NoText => "no text",
        BookError::Dangerous => "dangerous",
        BookError::Damaged
        | BookError::Missing
        | BookError::Unreadable(_)
        | BookError::NoRoom
        | BookError::WrongPassword
        | BookError::LinuxOnly
        | BookError::NotSupported => "damaged",
    }
}

pub fn problem_from(code: &str) -> BookError {
    match code {
        "too large" => BookError::TooLarge,
        "no pages" => BookError::NoPages,
        "locked" => BookError::Locked,
        "no tool" => BookError::NoTool,
        "protected" => BookError::Protected,
        "no text" => BookError::NoText,
        "dangerous" => BookError::Dangerous,
        _ => BookError::Damaged,
    }
}

/// A file name on Linux is any bytes, and archives made elsewhere do hold
/// names in old encodings. They are kept as they are.
#[cfg(unix)]
pub fn path_bytes(path: &Path) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec()
}

#[cfg(unix)]
pub fn path_from(bytes: Vec<u8>) -> PathBuf {
    <OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes).into()
}

/// Windows names are UTF-16. The very rare one that is not valid text is not
/// found again under the name written here, so its place in the book is not
/// kept.
#[cfg(not(unix))]
pub fn path_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(not(unix))]
pub fn path_from(bytes: Vec<u8>) -> PathBuf {
    OsString::from(String::from_utf8_lossy(&bytes).into_owned()).into()
}
