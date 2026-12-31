#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod archive;
mod awake;
mod buttons;
mod epub;
mod hear;
mod i18n;
mod library;
mod logging;
mod motion;
mod open_with;
mod pdf;
mod picture;
mod platform;
mod preferences;
mod reader;
mod reading;
mod shelves;
mod single_instance;
mod tab_order;
mod wording;

use i18n::t_with;
use iced::Size;
use single_instance::{Claim, Request};
use std::cell::Cell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

/// The program's name: a proper noun, the same in every language, and the
/// folder its files live in.
pub const NAME: &str = "Levoire";

/// The icon of the program, for its window and for the list of the file manager.
pub const ICON: &[u8] = include_bytes!("../assets/icons/icon.png");

/// The name of the entry that Colony writes in the menu of the desktop. On Wayland a
/// window brings no icon: the desktop takes the one of the entry of this name.
#[cfg(target_os = "linux")]
const DESKTOP_ENTRY: &str = "colony-levoire";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Cli {
    Window,
    /// The window, with this book open.
    Open(PathBuf),
    /// The window, with the last book open at its place.
    Resume,
    /// Reads one PDF, for the window that started it.
    #[cfg(target_os = "linux")]
    PdfWorker,
    Version,
    Help,
    Unknown(String),
}

/// Reads the first argument after the program name; there is nothing to
/// combine it with. A file manager can give several files: the first one is
/// opened.
fn parse_args(mut args: impl Iterator<Item = OsString>) -> Cli {
    let Some(arg) = args.next() else {
        return Cli::Window;
    };
    match arg.to_str() {
        Some("-V" | "--version") => Cli::Version,
        Some("-h" | "--help") => Cli::Help,
        Some("resume") => Cli::Resume,
        #[cfg(target_os = "linux")]
        Some(pdf::WORKER) => Cli::PdfWorker,
        // A name that is not text cannot be an option.
        Some(option) if option.is_empty() || option.starts_with('-') => {
            Cli::Unknown(option.to_string())
        }
        _ => Cli::Open(arg.into()),
    }
}

/// Exactly `<binary> X.Y.Z`: the release workflow smoke-tests it.
const VERSION_LINE: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"));

fn usage() -> String {
    t_with("usage", &[("bin", env!("CARGO_PKG_NAME")), ("name", NAME)])
}

fn main() -> ExitCode {
    without_opengl();
    // The system's language until the preferences are read: --help uses it.
    i18n::set_locale(i18n::system_locale());

    // Before the log, the preferences and the window, so these work without a
    // display and leave nothing on the disk.
    let cli = parse_args(std::env::args_os().skip(1));
    #[cfg(windows)]
    if !matches!(cli, Cli::Window | Cli::Open(_) | Cli::Resume) {
        attach_parent_console();
    }
    let request = match cli {
        Cli::Window => Request::Show,
        Cli::Open(path) => Request::Open(path),
        Cli::Resume => Request::Resume,
        #[cfg(target_os = "linux")]
        Cli::PdfWorker => return pdf::run_worker(),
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
    };

    if !has_display() {
        eprintln!("{}", t_with("no_display", &[("name", NAME)]));
        return ExitCode::FAILURE;
    }

    // Before the log, which belongs to the one that is already open.
    let requests = match single_instance::claim(&request) {
        Claim::First(requests) => Cell::new(requests),
        Claim::Sent => return ExitCode::SUCCESS,
    };
    logging::init();
    tracing::info!("{VERSION_LINE}");

    // The Colony fonts: JetBrainsMono Nerd Font for the interface and its
    // glyphs, OpenDyslexic for the accessibility swap, Font Awesome.
    let result = colony_ui::fonts::BYTES
        .into_iter()
        .fold(
            iced::application(
                move || app::App::boot(&request, requests.take()),
                app::App::update,
                app::App::view,
            ),
            |application, font| application.font(font),
        )
        .title(app::App::title)
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .default_font(colony_ui::ui_font())
        .window(iced::window::Settings {
            size: Size::new(1160.0, 760.0),
            min_size: Some(Size::new(320.0, 280.0)),
            icon: window_icon(),
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: DESKTOP_ENTRY.to_string(),
                ..Default::default()
            },
            ..Default::default()
        })
        // The place in the book is saved first.
        .exit_on_close_request(false)
        .run();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("cannot open the window: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What Windows and X11 show for the window. It opens without one all the same.
fn window_icon() -> Option<iced::window::Icon> {
    let icon = image::load_from_memory(ICON).ok()?.into_rgba8();
    let (width, height) = icon.dimensions();
    iced::window::icon::from_rgba(icon.into_raw(), width, height).ok()
}

/// iced leaves out the shapes of a canvas on OpenGL, and the words on the spines
/// are such shapes. Without Vulkan, Metal or DirectX 12, it draws everything
/// with the processor instead. The variable still lets the user choose.
fn without_opengl() {
    const CHOICE: &str = "WGPU_BACKEND";
    if std::env::var_os(CHOICE).is_none() {
        // SAFETY: called at the start of main, before any other thread.
        unsafe { std::env::set_var(CHOICE, "vulkan,metal,dx12") };
    }
}

/// Without a desktop, iced ends with a panic instead of an error.
fn has_display() -> bool {
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    !cfg!(target_os = "linux")
        || ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
            .into_iter()
            .any(is_set)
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
        assert_eq!(parse(&["resume"]), Cli::Resume);
        assert_eq!(parse(&["./resume"]), Cli::Open("./resume".into()));
        assert_eq!(parse(&["--nope"]), Cli::Unknown("--nope".into()));
        assert_eq!(
            parse(&["a/b.cbz", "--version"]),
            Cli::Open("a/b.cbz".into())
        );
        assert_eq!(parse(&[""]), Cli::Unknown(String::new()));
    }

    #[test]
    fn the_window_has_the_icon_of_the_program() {
        let (pixels, size) = window_icon().unwrap().into_raw();
        assert_eq!((size.width, size.height), (512, 512));
        assert!(pixels.chunks(4).any(|pixel| pixel[3] == 255));
        assert_eq!(pixels[3], 0, "nothing in the corner");
    }
}
