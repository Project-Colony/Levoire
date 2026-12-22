#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the window does not open books yet")
)]
mod archive;
mod i18n;
#[expect(dead_code, unused_imports, reason = "the window has no shelves yet")]
mod library;
mod logging;
#[expect(dead_code, reason = "the window does not open books yet")]
mod picture;
mod preferences;
#[expect(
    dead_code,
    unused_imports,
    reason = "the window does not open books yet"
)]
mod reader;

use i18n::t_with;
use std::ffi::OsString;
use std::process::ExitCode;

/// The program's name: a proper noun, the same in every language, and the
/// folder its files live in.
pub const NAME: &str = "Levoire";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Cli {
    Window,
    Version,
    Help,
    Unknown(String),
}

/// Reads the first argument after the program name; there is nothing to
/// combine it with.
fn parse_args(mut args: impl Iterator<Item = OsString>) -> Cli {
    let Some(arg) = args.next() else {
        return Cli::Window;
    };
    match arg.to_str() {
        Some("-V" | "--version") => Cli::Version,
        Some("-h" | "--help") => Cli::Help,
        _ => Cli::Unknown(arg.to_string_lossy().into_owned()),
    }
}

/// Exactly `<binary> X.Y.Z`: the release workflow smoke-tests it.
const VERSION_LINE: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"));

fn usage() -> String {
    t_with("usage", &[("bin", env!("CARGO_PKG_NAME")), ("name", NAME)])
}

fn main() -> ExitCode {
    // The system's language until the preferences are read: --help uses it.
    i18n::set_locale(i18n::system_locale());

    // Before the log, the preferences and the window, so these work without a
    // display and leave nothing on the disk.
    let cli = parse_args(std::env::args_os().skip(1));
    #[cfg(windows)]
    if cli != Cli::Window {
        attach_parent_console();
    }
    match cli {
        Cli::Window => {}
        Cli::Version => {
            println!("{VERSION_LINE}");
            return ExitCode::SUCCESS;
        }
        Cli::Help => {
            println!("{VERSION_LINE}\n\n{}", usage());
            return ExitCode::SUCCESS;
        }
        Cli::Unknown(arg) => {
            eprintln!(
                "{}\n\n{}",
                t_with("unknown_argument", &[("arg", &arg)]),
                usage()
            );
            return ExitCode::from(2);
        }
    }

    logging::init();
    tracing::info!("{VERSION_LINE}");

    // The Colony fonts: JetBrainsMono Nerd Font for the interface and its
    // glyphs, OpenDyslexic for the accessibility swap, Font Awesome.
    let result = colony_ui::fonts::BYTES
        .into_iter()
        .fold(
            iced::application(app::App::boot, app::App::update, app::App::view),
            |application, font| application.font(font),
        )
        .title(NAME)
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .default_font(colony_ui::ui_font())
        .run();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("cannot open the window: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A windowed build starts with no console, so the text of `--version`,
/// `--help` or an error would show nowhere even when a terminal started it.
/// This borrows that terminal's console. Output redirected to a file or a pipe
/// still goes there. Not for a normal launch: a process attached to a console
/// ends with it.
#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;

    // SAFETY: AttachConsole takes a process ID and touches nothing in this
    // process's memory. Its only failure, no console to attach to, is ignored
    // on purpose.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        parse_args(args.iter().map(OsString::from))
    }

    #[test]
    fn only_the_known_flags_are_accepted() {
        assert_eq!(parse(&[]), Cli::Window);
        assert_eq!(parse(&["--version"]), Cli::Version);
        assert_eq!(parse(&["-V"]), Cli::Version);
        assert_eq!(parse(&["--help"]), Cli::Help);
        assert_eq!(parse(&["-h"]), Cli::Help);
        assert_eq!(parse(&["--nope"]), Cli::Unknown("--nope".into()));
        assert_eq!(
            parse(&["file.txt", "--version"]),
            Cli::Unknown("file.txt".into())
        );
        assert_eq!(parse(&[""]), Cli::Unknown(String::new()));
    }
}
