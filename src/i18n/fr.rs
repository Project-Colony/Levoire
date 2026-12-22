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
    // Books and pages that cannot be read
    (
        "book_missing",
        "Ce fichier n’est plus là. Il a été déplacé ou supprimé, ou son disque n’est pas branché.",
    ),
    (
        "book_unreadable",
        "Le système ne laisse pas Levoire lire ce fichier\u{a0}: {reason}",
    ),
    (
        "book_damaged",
        "Ce fichier est abîmé, ou n’est pas vraiment un CBZ. Essayez de le copier ou de le télécharger à nouveau.",
    ),
    (
        "book_too_large",
        "Ce fichier dépasse les limites\u{a0}: 8 Go, et 20 000 fichiers à l’intérieur.",
    ),
    (
        "book_no_pages",
        "Il n’y a aucune image dans ce fichier, donc rien à lire.",
    ),
    (
        "book_not_supported",
        "Pour l’instant, Levoire ne lit que les fichiers CBZ.",
    ),
    (
        "book_disguised",
        "Ce fichier est une archive RAR ou 7-Zip qui porte le nom d’un CBZ. Levoire ne sait pas la lire\u{a0}: transformez-la en vrai CBZ, qui est une archive ZIP.",
    ),
    (
        "page_damaged",
        "Cette page est abîmée. Les autres restent lisibles.",
    ),
    (
        "page_too_large",
        "Cette page dépasse les limites\u{a0}: 200 Mo, et 100 millions de pixels.",
    ),
    (
        "page_unsupported",
        "Levoire ne sait pas lire le format de cette page. Il lit les images PNG, JPEG, WebP et GIF.",
    ),
    (
        "page_locked",
        "Cette page est protégée par un mot de passe. Levoire ne peut pas l’ouvrir.",
    ),
    (
        "page_unreadable",
        "Le disque n’a pas pu être lu\u{a0}: {reason}",
    ),
    // The library file
    (
        "library_newer",
        "Votre bibliothèque a été enregistrée par un Levoire plus récent. Mettez celui-ci à jour pour la retrouver. D’ici là, votre place dans les livres et vos marque-pages ne sont pas enregistrés.",
    ),
    (
        "library_restored",
        "Le fichier de la bibliothèque était abîmé. La copie du {day} l’a remplacé, sans ce que vous avez lu depuis. Le fichier abîmé est gardé sous le nom {path}.",
    ),
    (
        "library_set_aside",
        "Le fichier de la bibliothèque était abîmé. Il est gardé sous le nom {path}, et un nouveau a été créé, sans votre place dans les livres ni vos marque-pages.",
    ),
    (
        "library_unavailable",
        "Le fichier de la bibliothèque ne s’ouvre pas, donc votre place dans les livres et vos marque-pages ne sont pas enregistrés\u{a0}: {reason}",
    ),
    (
        "library_not_saved",
        "Le dernier changement n’a pas été enregistré. Vérifiez que votre disque n’est pas plein\u{a0}: {reason}",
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
