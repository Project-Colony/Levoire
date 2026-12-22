//! English, the canonical strings. A new key starts here, then goes to fr.rs.

pub(super) const STRINGS: &[(&str, &str)] = &[
    // Command line
    (
        "usage",
        "Usage: {bin} [OPTION]\n\n\
         With no option, {name} opens its window.\n\n\
         Options:\n\
         \x20 -h, --help     Print this help and exit\n\
         \x20 -V, --version  Print the version and exit",
    ),
    ("unknown_argument", "Unknown argument: {arg}"),
    // Sidebar
    ("nav_sections", "Sections"),
    ("nav_home", "Home"),
    (
        "nav_hint",
        "Click {name} to open Preferences, Esc to close it",
    ),
    // Home
    ("home_empty", "Nothing here yet."),
    (
        "home_empty_desc",
        "This version of {name} is an empty base: only Preferences works.",
    ),
    // Books and pages that cannot be read
    (
        "book_missing",
        "This file is no longer there. It was moved or deleted, or its disk is not plugged in.",
    ),
    (
        "book_unreadable",
        "The system does not let Levoire read this file: {reason}",
    ),
    (
        "book_damaged",
        "This file is damaged, or is not really a CBZ. Try to copy or download it again.",
    ),
    (
        "book_too_large",
        "This file is above the limits: 8 GB, and 20,000 files inside.",
    ),
    (
        "book_no_pages",
        "There is no picture in this file, so there is nothing to read.",
    ),
    (
        "book_not_supported",
        "For now, Levoire only reads CBZ files.",
    ),
    (
        "book_disguised",
        "This file is a RAR or 7-Zip archive with the name of a CBZ. Levoire cannot read it: turn it into a real CBZ, which is a ZIP archive.",
    ),
    (
        "page_damaged",
        "This page is damaged. The others can still be read.",
    ),
    (
        "page_too_large",
        "This page is above the limits: 200 MB, and 100 million pixels.",
    ),
    (
        "page_unsupported",
        "Levoire cannot read the format of this page. It reads PNG, JPEG, WebP and GIF.",
    ),
    (
        "page_locked",
        "This page is protected by a password. Levoire cannot open it.",
    ),
    ("page_unreadable", "The disk could not be read: {reason}"),
    // The library file
    (
        "library_newer",
        "Your library was saved by a newer Levoire. Update this one to get it back. Until then, your place in the books and your bookmarks are not saved.",
    ),
    (
        "library_restored",
        "The library file was damaged. The copy of {day} took its place, so what you read since is not in it. The damaged file is kept as {path}.",
    ),
    (
        "library_set_aside",
        "The library file was damaged. It is kept as {path}, and a new one was started without your place in the books and your bookmarks.",
    ),
    (
        "library_unavailable",
        "The library file cannot be opened, so your place in the books and your bookmarks are not saved: {reason}",
    ),
    (
        "library_not_saved",
        "The last change was not saved. Check that your disk is not full: {reason}",
    ),
    // Preferences, beyond the shared Colony labels
    ("preferences_section_language", "Language"),
    (
        "preferences_language_desc",
        "The language of the interface. A change applies at once.",
    ),
    ("preferences_language", "Interface language"),
    (
        "preferences_language_auto_desc",
        "Automatic follows the language of your system.",
    ),
    ("preferences_language_auto", "Automatic"),
    ("preferences_language_en", "English"),
    ("preferences_language_fr", "Français"),
    (
        "preferences_about_desc",
        "An empty base so far: only Preferences works.",
    ),
    ("preferences_about_version", "Version {version}"),
    ("preferences_about_license", "License: GPL-3.0-or-later"),
    ("preferences_about_source", "Source code: {url}"),
    ("preferences_about_file", "Preferences file: {path}"),
    ("preferences_about_log", "Log file: {path}"),
    (
        "preferences_about_no_folder",
        "none, this system has no folder for it",
    ),
    (
        "preferences_save_failed",
        "Cannot save preferences: {error}",
    ),
    (
        "preferences_load_failed",
        "Cannot read the saved preferences, so the defaults are in use: {error}",
    ),
];
