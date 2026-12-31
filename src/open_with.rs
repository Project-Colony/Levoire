//! Opening Levoire from elsewhere on Linux: in the "Open with" list of the file
//! manager, and with a key of the compositor.

use crate::{ICON, NAME};
use colony_ui::paths;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The types of the formats Levoire reads. Two of them have no official name, and
/// two others have an old one besides.
const TYPES: &[&str] = &[
    "application/vnd.comicbook+zip",
    "application/vnd.comicbook-rar",
    "application/x-cbz",
    "application/x-cbr",
    "application/x-cb7",
    "application/x-cbt",
    "application/epub+zip",
    "application/pdf",
];
/// Says that this file is ours, to replace or to remove.
const OURS: &str = "X-Levoire-Open-With=true";

/// The file that adds Levoire to the list. `None` on a system without a folder
/// for it.
pub fn file() -> Option<PathBuf> {
    let own = paths::locate::data_dir(NAME).ok()?;
    let data = own.parent()?.parent()?;
    Some(data.join("applications").join("levoire.desktop"))
}

/// Where the icon of the list goes: every desktop looks in this theme.
fn icon_of(file: &Path) -> Option<PathBuf> {
    let data = file.parent()?.parent()?;
    Some(data.join("icons/hicolor/512x512/apps/levoire.png"))
}

/// The program that runs now: Colony installs it in a folder that is not in
/// PATH.
pub fn binary() -> io::Result<PathBuf> {
    env::current_exe().map(without_mark)
}

/// Linux marks the path of a program whose file was replaced while it runs, as
/// an update does. The new file has the name without the mark.
fn without_mark(path: PathBuf) -> PathBuf {
    let new = path
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
        .map(PathBuf::from);
    new.filter(|_| !path.exists()).unwrap_or(path)
}

/// Whether the file is there and leads to this program.
pub fn is_offered(file: &Path, binary: &Path) -> bool {
    let wanted = entry(binary);
    wanted.is_ok_and(|wanted| fs::read_to_string(file).is_ok_and(|there| there == wanted))
}

/// Adds Levoire to the list. It does not make it the program that a double
/// click opens.
pub fn offer(file: &Path, binary: &Path) -> io::Result<()> {
    let entry = entry(binary)?;
    if is_from_another(file) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    if let Some(icon) = icon_of(file)
        && let Err(error) = write_icon(&icon)
    {
        tracing::info!("no icon in the list of the file manager: {error}");
    }
    let temporary = file.with_extension("desktop.tmp");
    let written = fs::write(&temporary, entry).and_then(|()| fs::rename(&temporary, file));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_icon(icon: &Path) -> io::Result<()> {
    fs::create_dir_all(icon.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    fs::write(icon, ICON)
}

/// Takes Levoire out of the list.
pub fn withdraw(file: &Path) -> io::Result<()> {
    if is_from_another(file) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if let Some(icon) = icon_of(file) {
        let _ = fs::remove_file(icon);
    }
    match fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// Some file managers only read the list that this program makes of the files.
/// Without it, the change shows after the next session starts.
pub fn refresh(file: &Path) {
    let Some(folder) = file.parent().map(Path::to_path_buf) else {
        return;
    };
    std::thread::spawn(move || {
        let done = Command::new("update-desktop-database")
            .arg(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if let Err(error) = done {
            tracing::info!("update-desktop-database: {error}");
        }
    });
}

/// Written by a package or by the user: not ours to touch.
fn is_from_another(file: &Path) -> bool {
    fs::read(file).is_ok_and(|there| !String::from_utf8_lossy(&there).contains(OURS))
}

fn entry(binary: &Path) -> io::Result<String> {
    let types = TYPES.join(";");
    let binary = quoted(binary)?;
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={NAME}\n\
         Comment=Read comics, manhwa, novels and PDF files\n\
         Comment[fr]=Lire des BD, des manhwa, des romans et des PDF\n\
         Exec={binary} %f\n\
         Icon=levoire\n\
         Terminal=false\n\
         NoDisplay=true\n\
         Categories=Graphics;Viewer;\n\
         MimeType={types};\n\
         {OURS}\n"
    ))
}

/// A path as the `Exec` key wants it. The value is read twice: once as a string,
/// once as a command.
fn quoted(path: &Path) -> io::Result<String> {
    let path = path.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    if path.chars().any(char::is_control) {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    let mut quoted = String::from("\"");
    for letter in path.chars() {
        match letter {
            // One for the command, doubled for the string.
            '"' | '`' | '$' => quoted.push_str("\\\\"),
            '\\' => quoted.push_str("\\\\\\"),
            '%' => quoted.push('%'),
            _ => {}
        }
        quoted.push(letter);
    }
    quoted.push('"');
    Ok(quoted)
}

/// The command that goes on with the last book, for a shell.
pub fn resume_command(binary: &Path) -> String {
    let path = binary.to_string_lossy();
    let is_plain = |letter: char| letter.is_alphanumeric() || "/._-+".contains(letter);
    if path.chars().all(is_plain) {
        format!("{path} resume")
    } else {
        format!("'{}' resume", path.replace('\'', r"'\''"))
    }
}

/// The lines that give this command a key in Hyprland, with the name of the file
/// each one is for. Its configuration is in Lua since version 0.55.
pub fn hyprland_lines(binary: &Path) -> [(&'static str, String); 2] {
    let command = resume_command(binary);
    let in_lua = command.replace('\\', "\\\\").replace('"', "\\\"");
    [
        (
            "hyprland.lua",
            format!("hl.bind(\"SUPER + B\", hl.dsp.exec_cmd(\"{in_lua}\"))"),
        ),
        ("hyprland.conf", format!("bind = SUPER, B, exec, {command}")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_written_and_removed_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("applications").join("levoire.desktop");
        let binary = Path::new("/data/Colony/apps/Levoire/levoire");
        assert!(!is_offered(&file, binary));
        withdraw(&file).unwrap();

        offer(&file, binary).unwrap();
        offer(&file, binary).unwrap();
        assert!(is_offered(&file, binary));
        assert!(!is_offered(&file, Path::new("/elsewhere/levoire")));
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("Exec=\"/data/Colony/apps/Levoire/levoire\" %f\n"));
        assert!(!text.to_lowercase().contains("default"));
        let icon = icon_of(&file).unwrap();
        assert_eq!(fs::read(&icon).unwrap(), ICON);
        withdraw(&file).unwrap();
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 0);
        assert!(!icon.exists());
    }

    #[test]
    fn the_file_of_a_package_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("levoire.desktop");
        fs::write(&file, "[Desktop Entry]\nName=Levoire\n").unwrap();
        assert!(offer(&file, Path::new("/x")).is_err());
        assert!(withdraw(&file).is_err());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "[Desktop Entry]\nName=Levoire\n"
        );
    }

    /// The path must not end the quotes, add an argument or start a new key.
    #[test]
    fn a_strange_path_stays_one_argument() {
        assert_eq!(quoted(Path::new("/a b/50%")).unwrap(), "\"/a b/50%%\"");
        assert_eq!(quoted(Path::new("/a\"$b")).unwrap(), r#""/a\\"\\$b""#);
        assert_eq!(quoted(Path::new(r"/a\b")).unwrap(), r#""/a\\\\b""#);
        assert!(quoted(Path::new("/a\nExec=evil")).is_err());
    }

    #[test]
    fn an_update_while_it_runs_does_not_change_the_path() {
        let updated = without_mark("/opt/levoire (deleted)".into());
        assert_eq!(updated, Path::new("/opt/levoire"));
        assert_eq!(
            without_mark("/opt/levoire".into()),
            Path::new("/opt/levoire")
        );
    }

    #[test]
    fn the_command_and_the_lines_keep_the_path_whole() {
        let command = resume_command(Path::new("/opt/levoire"));
        assert_eq!(command, "/opt/levoire resume");
        let strange = Path::new("/my \"apps\"/l'app/levoire");
        assert_eq!(
            resume_command(strange),
            r#"'/my "apps"/l'\''app/levoire' resume"#
        );
        let [(_, lua), (_, conf)] = hyprland_lines(strange);
        assert!(lua.contains(r#"'/my \"apps\"/l'\\''app/levoire' resume"#));
        assert!(conf.ends_with(&resume_command(strange)));
    }
}
