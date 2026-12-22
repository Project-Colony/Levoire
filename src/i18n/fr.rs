//! French. Same keys as en.rs, written as French rather than translated word
//! for word. A no-break space keeps each colon on the line of the word before
//! it.

pub(super) const STRINGS: &[(&str, &str)] = &[
    // Command line
    (
        "usage",
        "Utilisation\u{a0}: {bin} [OPTION]\n\n\
         Sans option, {name} ouvre sa fenêtre.\n\n\
         Options\u{a0}:\n\
         \x20 -h, --help     Affiche cette aide et quitte\n\
         \x20 -V, --version  Affiche la version et quitte",
    ),
    ("unknown_argument", "Argument inconnu\u{a0}: {arg}"),
    // Sidebar
    ("nav_sections", "Sections"),
    ("nav_home", "Accueil"),
    (
        "nav_hint",
        "Cliquez sur {name} pour ouvrir les préférences, Échap les ferme",
    ),
    // Home
    ("home_empty", "Rien ici pour l’instant."),
    (
        "home_empty_desc",
        "Cette version de {name} est une base vide\u{a0}: seules les préférences fonctionnent.",
    ),
    // Preferences, beyond the shared Colony labels
    ("preferences_section_language", "Langue"),
    (
        "preferences_language_desc",
        "La langue de l’interface. Un changement s’applique aussitôt.",
    ),
    ("preferences_language", "Langue de l’interface"),
    (
        "preferences_language_auto_desc",
        "Automatique suit la langue du système.",
    ),
    ("preferences_language_auto", "Automatique"),
    ("preferences_language_en", "English"),
    ("preferences_language_fr", "Français"),
    (
        "preferences_about_desc",
        "Une base vide pour l’instant\u{a0}: seules les préférences fonctionnent.",
    ),
    ("preferences_about_version", "Version {version}"),
    (
        "preferences_about_license",
        "Licence\u{a0}: GPL-3.0-or-later",
    ),
    ("preferences_about_source", "Code source\u{a0}: {url}"),
    (
        "preferences_about_file",
        "Fichier de préférences\u{a0}: {path}",
    ),
    ("preferences_about_log", "Journal\u{a0}: {path}"),
    (
        "preferences_about_no_folder",
        "aucun, ce système n’a pas de dossier pour lui",
    ),
    (
        "preferences_save_failed",
        "Impossible d’enregistrer les préférences\u{a0}: {error}",
    ),
    (
        "preferences_load_failed",
        "Impossible de lire les préférences enregistrées, les valeurs par défaut sont utilisées\u{a0}: {error}",
    ),
];
