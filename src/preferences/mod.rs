//! What the user chose in Preferences, where it is kept, and the page itself.

mod elsewhere;
mod library;

use crate::app::{Copies, Message};
use crate::i18n::{self, Locale, t, t_with};
use crate::library::{Library, Places};
use crate::tab_order::tab_order;
use crate::{NAME, logging, reading};
use colony_ui::preferences::StandardPreferences;
use colony_ui::theme::Palette;
use colony_ui::widgets::{self, ABOUT_CATEGORY, PreferencesView, STANDARD_CATEGORIES};
use colony_ui::{Typography, paths};
use iced::widget::{Column, column, container, row, space, text};
use iced::{Element, Fill, Padding};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The key of the Language section, the program's own section in General.
const LANGUAGE_SECTION: &str = "language";

/// The theme of the approved drawing: white ceramic and ice blue.
const THEME: (&str, &str) = ("stellar_blade", "enya");

// The categories after the three that every Colony program has.
const LIBRARY: usize = STANDARD_CATEGORIES.len();
pub const SHORTCUTS: usize = LIBRARY + 1;
pub const ABOUT: usize = SHORTCUTS + 1;

/// Everything Preferences can change. The Colony keys sit at the top level of
/// the file, under the names every Colony program writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(flatten)]
    pub standard: StandardPreferences,
    #[serde(default, deserialize_with = "lenient")]
    pub language: Language,
    /// The folders of the library.
    #[serde(default, deserialize_with = "lenient")]
    pub folders: Vec<PathBuf>,
    /// How long a screen takes when a strip scrolls by itself. The reader has the
    /// last word on what makes sense.
    #[serde(default = "usual_pace", deserialize_with = "pace")]
    pub seconds_per_screen: f32,
    /// The letters and the lines of all the novels.
    #[serde(default, deserialize_with = "lenient")]
    pub novels: reading::NovelChoice,
}

fn usual_pace() -> f32 {
    reading::PACE
}

fn pace<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let pace: Option<f32> = lenient(deserializer)?;
    Ok(pace.unwrap_or_else(usual_pace))
}

impl Default for Prefs {
    fn default() -> Self {
        let (family, variant) = THEME;
        Self {
            standard: StandardPreferences {
                selected_theme: family.to_string(),
                selected_variant: variant.to_string(),
                ..StandardPreferences::default()
            },
            language: Language::default(),
            folders: Vec::new(),
            seconds_per_screen: usual_pace(),
            novels: reading::NovelChoice::default(),
        }
    }
}

impl Prefs {
    /// Puts every preference into effect: theme, accent, both text sizes,
    /// fonts, motion, then the language.
    pub fn apply(&self) {
        self.standard.apply();
        i18n::set_locale(self.language.locale());
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// The system's language, read at each launch.
    #[default]
    Auto,
    En,
    Fr,
}

impl Language {
    const ALL: [Self; 3] = [Self::Auto, Self::En, Self::Fr];

    pub fn locale(self) -> Locale {
        match self {
            Self::Auto => i18n::system_locale(),
            Self::En => Locale::En,
            Self::Fr => Locale::Fr,
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Auto => "preferences_language_auto",
            Self::En => "preferences_language_en",
            Self::Fr => "preferences_language_fr",
        }
    }
}

/// A language this build does not know, or a value of the wrong type, falls
/// back to its default instead of discarding the whole file, as the Colony
/// keys next to it do.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    deserializer: D,
) -> Result<T, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// `<config>/Colony/<Program>/preferences/preferences.json`, found without
/// creating anything. `None` on a system with no configuration folder.
pub fn file_path() -> Option<PathBuf> {
    paths::locate::config_dir(NAME)
        .ok()
        .map(|dir| dir.join("preferences").join("preferences.json"))
}

/// The preferences saved at `path`. A missing file is the defaults. A file
/// that cannot be read or parsed is an error for the caller to report; the
/// file itself is left alone until the user changes something.
pub fn load(path: &Path) -> Result<Prefs, String> {
    match fs::read_to_string(path) {
        Ok(json) => serde_json::from_str(&json).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Prefs::default()),
        Err(error) => Err(error.to_string()),
    }
}

/// Saves `prefs` to `path` without ever leaving a truncated file: the JSON
/// goes to a temporary file in the same folder, reaches the disk, then
/// replaces the old file in one rename.
pub fn save(path: &Path, prefs: &Prefs) -> io::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    fs::create_dir_all(folder)?;

    let temporary = path.with_extension("json.tmp");
    let written = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(prefs)?)?;
        file.sync_all()
    })()
    .and_then(|()| fs::rename(&temporary, path));

    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// The Preferences page: General (with Language), Appearance and
/// Accessibility from the Colony kit, then Library, Shortcuts and About. In a
/// narrow window, the categories are in a list above the content.
#[expect(clippy::too_many_arguments, reason = "each one is a part of the state")]
pub fn page<'a>(
    typo: &Typography,
    prefs: &Prefs,
    library: &Library,
    copies: &Copies,
    expanded: &HashSet<String>,
    category: usize,
    file: Option<&Path>,
    is_narrow: bool,
) -> Element<'a, Message> {
    let kit = PreferencesView::new(
        *typo,
        &prefs.standard,
        expanded,
        Message::Preference,
        Message::ToggleSection,
    );

    let content: Element<'a, Message> = match category {
        0 => kit
            .general()
            .push(language_section(
                typo,
                prefs.language,
                expanded.contains(LANGUAGE_SECTION),
            ))
            .push(elsewhere::section(
                typo,
                expanded.contains(elsewhere::SECTION),
                is_narrow,
            ))
            .into(),
        1 => kit.appearance().into(),
        2 => kit.accessibility().into(),
        LIBRARY => library::category(typo, prefs, library, copies).into(),
        SHORTCUTS => shortcuts(typo, is_narrow).into(),
        _ => about(typo, file).into(),
    };

    let labels = STANDARD_CATEGORIES.iter().map(|key| t(key)).chain([
        t("preferences_cat_library"),
        t("preferences_cat_shortcuts"),
        t(ABOUT_CATEGORY),
    ]);

    let (categories, content): (Element<'a, Message>, Element<'a, Message>) = if is_narrow {
        let options = labels.map(String::from).enumerate();
        let list = widgets::dropdown(typo, options, &category, Message::Category);
        let content = column![list, content].spacing(18);
        (space().into(), content.into())
    } else {
        let list = widgets::category_list(typo, labels, category, Message::Category);
        (list, content)
    };
    // The line around a button in focus is cut at the edge of what scrolls.
    let content = container(tab_order(content).on_hidden(Message::ScrollPreferences))
        .padding(Padding::from([5, 0]).left(5));
    widgets::preferences_page(typo, categories, content, Message::TogglePreferences)
}

fn language_section<'a>(
    typo: &Typography,
    language: Language,
    expanded: bool,
) -> Element<'a, Message> {
    let options = Language::ALL.map(|choice| (choice, t(choice.label_key()).to_string()));

    widgets::collapsible_section(
        typo,
        t("preferences_section_language"),
        expanded,
        Message::ToggleSection(LANGUAGE_SECTION),
        column![
            widgets::section_description(typo, t("preferences_language_desc")),
            widgets::setting_row(
                typo,
                t("preferences_language"),
                t("preferences_language_auto_desc"),
                widgets::dropdown(typo, options, &language, Message::Language),
            ),
        ]
        .into(),
    )
}

fn words<'a>(typo: &Typography, value: String) -> Element<'a, Message> {
    text(value)
        .size(typo.sz(13))
        .font(typo.regular)
        .color(Palette::TEXT_SECONDARY())
        .into()
}

fn quiet<'a>(typo: &Typography, value: &str) -> iced::widget::Text<'a> {
    text(value.to_string())
        .size(typo.sz(12))
        .font(typo.regular)
        .color(Palette::TEXT_MUTED())
}

fn title<'a>(typo: &Typography, key: &str) -> Element<'a, Message> {
    text(t(key))
        .size(typo.sz(15))
        .font(typo.bold)
        .color(Palette::TEXT_PRIMARY())
        .into()
}

/// The keys, on the shelves then in a book.
const KEYS: [(&str, &[(&str, &str)]); 5] = [
    (
        "keys_shelves",
        &[
            ("key_arrows", "keys_walk"),
            ("key_ctrl_ends", "keys_shelf_ends"),
            ("key_pages", "keys_scroll"),
            ("key_enter", "keys_open"),
            ("key_menu", "keys_sheet"),
            ("key_volume", "keys_volume"),
            ("key_ctrl_enter", "keys_series"),
            ("key_typing", "keys_search"),
            ("key_ctrl_z", "keys_undo"),
            ("key_f5", "keys_refresh"),
        ],
    ),
    (
        "keys_book",
        &[
            ("key_space", "keys_step"),
            ("key_pages", "keys_screen"),
            ("key_left_right", "keys_turn"),
            ("key_up_down", "keys_line"),
            ("key_home_end", "keys_ends"),
            ("key_ctrl_pages", "keys_chapter"),
            ("key_l", "keys_mode"),
            ("key_w", "keys_fit"),
            ("key_d", "keys_direction"),
            ("key_zoom", "keys_zoom"),
            ("key_z", "keys_loupe"),
            ("key_a", "keys_steady"),
            ("key_t", "keys_two"),
            ("key_p", "keys_shift"),
            ("key_m", "keys_margins"),
            ("key_c", "keys_parts"),
            ("key_f", "keys_fullscreen"),
            ("key_g", "keys_go_to"),
            ("key_backspace", "keys_return"),
            ("key_forward", "keys_forward"),
            ("key_ctrl_d", "keys_bookmark"),
            ("key_b", "keys_bookmarks"),
            ("key_tab", "keys_controls"),
            ("key_r", "keys_retry"),
        ],
    ),
    (
        "keys_document",
        &[
            ("key_ctrl_f", "keys_find"),
            ("key_f3", "keys_next_match"),
            ("key_n", "keys_page_link"),
        ],
    ),
    (
        "keys_novel",
        &[
            ("key_space", "keys_novel_screen"),
            ("key_up_down", "keys_line"),
            ("key_ctrl_pages", "keys_chapter"),
            ("key_c", "keys_contents"),
            ("key_ctrl_f", "keys_find"),
            ("key_f3", "keys_next_match"),
            ("key_n", "keys_link"),
            ("key_zoom", "keys_letters"),
            ("key_h", "keys_line_height"),
            ("key_w", "keys_column"),
            ("key_j", "keys_justified"),
            ("key_s", "keys_serif"),
            ("key_g", "keys_percent"),
            ("key_ctrl_d", "keys_bookmark"),
            ("key_right_click", "keys_mark_sentence"),
        ],
    ),
    (
        "keys_everywhere",
        &[
            ("key_ctrl_o", "keys_file"),
            ("key_f11", "keys_fullscreen"),
            ("key_f1", "keys_help"),
            ("key_ctrl_comma", "keys_preferences"),
            ("key_escape", "keys_back"),
            ("key_ctrl_q", "keys_quit"),
        ],
    ),
];

fn shortcuts<'a>(typo: &Typography, is_narrow: bool) -> Column<'a, Message> {
    let mut page = widgets::category_heading(
        typo,
        t("preferences_cat_shortcuts"),
        t("preferences_shortcuts_desc"),
    );
    for (name, keys) in KEYS {
        page = page.push(title(typo, name));
        for (key, effect) in keys {
            let key = text(t(key))
                .size(typo.sz(13))
                .font(typo.bold)
                .color(Palette::TEXT_PRIMARY());
            let effect = text(t(effect))
                .size(typo.sz(13))
                .font(typo.regular)
                .color(Palette::TEXT_SECONDARY())
                .width(Fill);
            page = page.push(if is_narrow {
                Element::from(column![key, effect].spacing(2))
            } else {
                row![key.width(170.0 * typo.scale), effect]
                    .spacing(12)
                    .into()
            });
        }
        page = page.push(space().height(8));
    }
    page
}

fn about<'a>(typo: &Typography, file: Option<&Path>) -> Column<'a, Message> {
    let line = |value: String| words(typo, value);
    let path_line = |key, path: Option<String>| {
        let path = path.unwrap_or_else(|| t("preferences_about_no_folder").to_string());
        line(t_with(key, &[("path", &path)]))
    };

    widgets::category_heading(typo, t(ABOUT_CATEGORY), t("preferences_about_desc"))
        .push(line(t_with(
            "preferences_about_version",
            &[("version", env!("CARGO_PKG_VERSION"))],
        )))
        .push(line(t("preferences_about_license").to_string()))
        .push(line(t_with(
            "preferences_about_source",
            &[("url", env!("CARGO_PKG_REPOSITORY"))],
        )))
        .push(path_line(
            "preferences_about_file",
            file.map(|path| path.display().to_string()),
        ))
        .push(path_line(
            "preferences_about_log",
            logging::file_path().map(|path| path.display().to_string()),
        ))
        .push(path_line(
            "preferences_about_library",
            Places::usual()
                .ok()
                .map(|places| places.database.display().to_string()),
        ))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use colony_ui::{FontSize, TextSize};

    /// A temporary folder, removed when the test ends.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(test: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "{}-{test}-{}",
                env!("CARGO_PKG_NAME"),
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn custom() -> Prefs {
        let mut prefs = Prefs {
            language: Language::Fr,
            folders: vec!["/home/tester/BD".into(), "/mnt/Élan/Séries".into()],
            ..Prefs::default()
        };
        prefs.standard.selected_theme = "nord".to_string();
        prefs.standard.selected_variant = "dark".to_string();
        prefs.standard.selected_accent = Some("violet".to_string());
        prefs.standard.font_size = FontSize::Large;
        prefs.standard.text_size_a11y = TextSize::XLarge;
        prefs.standard.dyslexia_font = true;
        prefs
    }

    #[test]
    fn preferences_round_trip_and_leave_no_temporary_file() {
        let folder = Folder::new("prefs-round-trip");
        let path = folder.0.join("preferences").join("preferences.json");

        assert_eq!(load(&path), Ok(Prefs::default()), "no file is the defaults");
        save(&path, &Prefs::default()).unwrap();
        save(&path, &custom()).unwrap();

        assert_eq!(load(&path), Ok(custom()));
        let files: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(files, ["preferences.json"]);
    }

    #[test]
    fn a_corrupt_file_is_an_error_and_is_kept() {
        let folder = Folder::new("prefs-corrupt");
        let path = folder.0.join("preferences.json");
        fs::write(&path, "{ not json").unwrap();

        assert!(load(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn a_bad_value_falls_back_and_keeps_the_rest() {
        let folder = Folder::new("prefs-lenient");
        let path = folder.0.join("preferences.json");
        fs::write(
            &path,
            r#"{"language": 42, "folders": "/a", "selected_theme": "nord", "font_size": "huge", "unknown": true}"#,
        )
        .unwrap();

        let prefs = load(&path).unwrap();

        assert_eq!(prefs.language, Language::Auto);
        assert!(prefs.folders.is_empty());
        assert_eq!(prefs.standard.selected_theme, "nord");
        assert_eq!(prefs.standard.font_size, FontSize::Default);
    }

    #[test]
    fn files_sit_in_the_colony_layout() {
        let program = Path::new("Colony").join(NAME);
        let log = concat!(env!("CARGO_PKG_NAME"), ".log");

        assert!(
            file_path()
                .unwrap()
                .ends_with(program.join("preferences").join("preferences.json"))
        );
        assert!(logging::file_path().unwrap().ends_with(program.join(log)));
    }
}
