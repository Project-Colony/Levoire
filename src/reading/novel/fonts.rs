//! The letters of a novel: a serif font of the system, or the one of the window.

use colony_ui::fonts::is_dyslexia_font;
use iced::Font;
use iced::advanced::graphics::text::cosmic_text::fontdb;
use iced::advanced::graphics::text::{FontSystem, Version, cosmic_text};
use iced::font::Family;
use std::sync::Mutex;

/// The first one that is there. Those of Windows and macOS come last.
const SERIFS: [&str; 9] = [
    "Literata",
    "Source Serif 4",
    "Source Serif Pro",
    "Noto Serif",
    "Liberation Serif",
    "DejaVu Serif",
    "Charter",
    "Georgia",
    "Times New Roman",
];

/// A font with the forms it has. Without one of them, the text would be written
/// with the letters of another font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    name: &'static str,
    is_serif: bool,
    has_bold: bool,
    has_italic: bool,
    has_both: bool,
}

impl Face {
    /// The font to read with. The one for dyslexia comes before any other. The
    /// answer is kept until other fonts are loaded: a system can have thousands.
    pub fn new(system: &mut FontSystem, is_serif: bool) -> Self {
        static KNOWN: Mutex<Option<(Version, bool, bool, Face)>> = Mutex::new(None);
        let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
        let (version, is_dyslexia) = (system.version(), is_dyslexia_font());
        match *known {
            Some((of, serif, dyslexia, face))
                if (of, serif, dyslexia) == (version, is_serif, is_dyslexia) =>
            {
                face
            }
            _ => {
                let face = Self::found(system, is_serif && !is_dyslexia);
                *known = Some((version, is_serif, is_dyslexia, face));
                face
            }
        }
    }

    fn found(system: &mut FontSystem, is_serif: bool) -> Self {
        let own = match colony_ui::ui_font().family {
            Family::Name(name) => name,
            _ => colony_ui::fonts::APP_FAMILY,
        };
        let faces = system.raw();
        let serifs = SERIFS.iter().filter(|_| is_serif);
        let found = serifs.copied().find_map(|name| Self::named(faces, name));
        found.or_else(|| Self::named(faces, own)).unwrap_or(Self {
            name: own,
            is_serif: false,
            has_bold: false,
            has_italic: false,
            has_both: false,
        })
    }

    fn named(system: &cosmic_text::FontSystem, name: &'static str) -> Option<Self> {
        let is_it = |face: &&fontdb::FaceInfo| {
            let is_normal = face.stretch == fontdb::Stretch::Normal;
            is_normal && face.families.iter().any(|(known, _)| known == name)
        };
        let faces: Vec<_> = system.db().faces().filter(is_it).collect();
        let has = |bold: bool, italic: bool| {
            faces.iter().any(|face| {
                let is_bold = face.weight == fontdb::Weight::BOLD;
                let is_regular = face.weight == fontdb::Weight::NORMAL;
                (if bold { is_bold } else { is_regular })
                    && (face.style != fontdb::Style::Normal) == italic
            })
        };
        has(false, false).then(|| Self {
            name,
            is_serif: SERIFS.contains(&name),
            has_bold: has(true, false),
            has_italic: has(false, true),
            has_both: has(true, true),
        })
    }

    /// The space at the start of a paragraph that follows another one: spaces that
    /// neither end a line nor grow in a justified one. Those of the other fonts are
    /// twice as wide.
    pub fn indent(&self) -> &'static str {
        const SPACES: &str = "\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}";
        const FEWER: usize = 2 * '\u{a0}'.len_utf8();
        if self.is_serif {
            SPACES
        } else {
            &SPACES[..FEWER]
        }
    }

    /// The width of a letter next to its height, on average.
    pub fn letter_width(&self) -> f32 {
        if self.is_serif { 0.51 } else { 0.6 }
    }

    /// For the words that the window writes around the text.
    pub fn font(&self) -> Font {
        Font::with_name(self.name)
    }

    pub fn attributes(&self, bold: bool, italic: bool) -> cosmic_text::Attrs<'static> {
        let has_both = !(bold && italic) || self.has_both;
        let bold = bold && self.has_bold;
        // One of the two is better than none.
        let italic = italic && self.has_italic && (has_both || !bold);
        let attributes = cosmic_text::Attrs::new().family(cosmic_text::Family::Name(self.name));
        attributes
            .weight(if bold {
                cosmic_text::Weight::BOLD
            } else {
                cosmic_text::Weight::NORMAL
            })
            .style(if italic {
                cosmic_text::Style::Italic
            } else {
                cosmic_text::Style::Normal
            })
    }
}

/// For what is written by a machine.
pub fn code() -> cosmic_text::Attrs<'static> {
    cosmic_text::Attrs::new().family(cosmic_text::Family::Name(colony_ui::fonts::APP_FAMILY))
}
