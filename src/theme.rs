use std::sync::RwLock;

use ratatui::style::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub name: &'static str,
    /// main foreground text color
    pub text: Color,
    pub accent: Color,
    /// editable values / selections
    pub input: Color,
    pub success: Color,
    pub error: Color,
    pub warning: Color,
    pub muted: Color,
    /// top to bottom gradient of the logo
    pub logo: [Color; 5],
}

pub const THEMES: [Theme; 10] = [
    Theme {
        name: "silwave",
        text: Color::White,
        accent: Color::Cyan,
        input: Color::Yellow,
        success: Color::Green,
        error: Color::Red,
        warning: Color::Yellow,
        muted: Color::DarkGray,
        logo: [
            Color::Rgb(0, 220, 255),
            Color::Rgb(0, 180, 255),
            Color::Rgb(90, 130, 255),
            Color::Rgb(160, 80, 255),
            Color::Rgb(220, 60, 220),
        ],
    },
    Theme {
        name: "Catppuccin Mocha",
        text: Color::Rgb(0xCD, 0xD6, 0xF4),
        accent: Color::Rgb(0x89, 0xB4, 0xFA),
        input: Color::Rgb(0xF9, 0xE2, 0xAF),
        success: Color::Rgb(0xA6, 0xE3, 0xA1),
        error: Color::Rgb(0xF3, 0x8B, 0xA8),
        warning: Color::Rgb(0xFA, 0xB3, 0x87),
        muted: Color::Rgb(0x6C, 0x70, 0x86),
        logo: [
            Color::Rgb(0x89, 0xB4, 0xFA),
            Color::Rgb(0x74, 0xC7, 0xEC),
            Color::Rgb(0xB4, 0xBE, 0xFE),
            Color::Rgb(0xCB, 0xA6, 0xF7),
            Color::Rgb(0xF5, 0xC2, 0xE7),
        ],
    },
    Theme {
        name: "Dracula",
        text: Color::Rgb(0xF8, 0xF8, 0xF2),
        accent: Color::Rgb(0xBD, 0x93, 0xF9),
        input: Color::Rgb(0xF1, 0xFA, 0x8C),
        success: Color::Rgb(0x50, 0xFA, 0x7B),
        error: Color::Rgb(0xFF, 0x55, 0x55),
        warning: Color::Rgb(0xFF, 0xB8, 0x6C),
        muted: Color::Rgb(0x62, 0x72, 0xA4),
        logo: [
            Color::Rgb(0x8B, 0xE9, 0xFD),
            Color::Rgb(0xBD, 0x93, 0xF9),
            Color::Rgb(0xFF, 0x79, 0xC6),
            Color::Rgb(0xFF, 0xB8, 0x6C),
            Color::Rgb(0x50, 0xFA, 0x7B),
        ],
    },
    Theme {
        name: "Nord",
        text: Color::Rgb(0xEC, 0xEF, 0xF4),
        accent: Color::Rgb(0x88, 0xC0, 0xD0),
        input: Color::Rgb(0xEB, 0xCB, 0x8B),
        success: Color::Rgb(0xA3, 0xBE, 0x8C),
        error: Color::Rgb(0xBF, 0x61, 0x6A),
        warning: Color::Rgb(0xEB, 0xCB, 0x8B),
        muted: Color::Rgb(0x4C, 0x56, 0x6A),
        logo: [
            Color::Rgb(0x88, 0xC0, 0xD0),
            Color::Rgb(0x81, 0xA1, 0xC1),
            Color::Rgb(0x5E, 0x81, 0xAC),
            Color::Rgb(0xB4, 0x8E, 0xAD),
            Color::Rgb(0x8F, 0xBC, 0xBB),
        ],
    },
    Theme {
        name: "Gruvbox Dark",
        text: Color::Rgb(0xEB, 0xDB, 0xB2),
        accent: Color::Rgb(0xFA, 0xBD, 0x2F),
        input: Color::Rgb(0xFA, 0xBD, 0x2F),
        success: Color::Rgb(0xB8, 0xBB, 0x26),
        error: Color::Rgb(0xFB, 0x49, 0x34),
        warning: Color::Rgb(0xFE, 0x80, 0x19),
        muted: Color::Rgb(0x92, 0x83, 0x74),
        logo: [
            Color::Rgb(0xFA, 0xBD, 0x2F),
            Color::Rgb(0xFB, 0x49, 0x34),
            Color::Rgb(0xB8, 0xBB, 0x26),
            Color::Rgb(0x83, 0xA5, 0x98),
            Color::Rgb(0xD3, 0x86, 0x9B),
        ],
    },
    Theme {
        name: "Tokyo Night",
        text: Color::Rgb(0xC0, 0xCA, 0xF5),
        accent: Color::Rgb(0x7A, 0xA2, 0xF7),
        input: Color::Rgb(0xE0, 0xAF, 0x68),
        success: Color::Rgb(0x9E, 0xCE, 0x6A),
        error: Color::Rgb(0xF7, 0x76, 0x8E),
        warning: Color::Rgb(0xE0, 0xAF, 0x68),
        muted: Color::Rgb(0x56, 0x5F, 0x89),
        logo: [
            Color::Rgb(0x7A, 0xA2, 0xF7),
            Color::Rgb(0xBB, 0x9A, 0xF7),
            Color::Rgb(0xF7, 0x76, 0x8E),
            Color::Rgb(0xFF, 0x9E, 0x64),
            Color::Rgb(0x9E, 0xCE, 0x6A),
        ],
    },
    Theme {
        name: "Solarized Dark",
        text: Color::Rgb(0x93, 0xA1, 0xA1),
        accent: Color::Rgb(0x26, 0x8B, 0xD2),
        input: Color::Rgb(0xB5, 0x89, 0x00),
        success: Color::Rgb(0x85, 0x99, 0x00),
        error: Color::Rgb(0xDC, 0x32, 0x2F),
        warning: Color::Rgb(0xCB, 0x4B, 0x16),
        muted: Color::Rgb(0x58, 0x6E, 0x75),
        logo: [
            Color::Rgb(0x26, 0x8B, 0xD2),
            Color::Rgb(0x2A, 0xA1, 0x98),
            Color::Rgb(0x85, 0x99, 0x00),
            Color::Rgb(0xB5, 0x89, 0x00),
            Color::Rgb(0x6C, 0x71, 0xC4),
        ],
    },
    Theme {
        name: "One Dark",
        text: Color::Rgb(0xAB, 0xB2, 0xBF),
        accent: Color::Rgb(0x61, 0xAF, 0xEF),
        input: Color::Rgb(0xE5, 0xC0, 0x7B),
        success: Color::Rgb(0x98, 0xC3, 0x79),
        error: Color::Rgb(0xE0, 0x6C, 0x75),
        warning: Color::Rgb(0xE5, 0xC0, 0x7B),
        muted: Color::Rgb(0x5C, 0x63, 0x70),
        logo: [
            Color::Rgb(0x61, 0xAF, 0xEF),
            Color::Rgb(0xC6, 0x78, 0xDD),
            Color::Rgb(0xE0, 0x6C, 0x75),
            Color::Rgb(0x98, 0xC3, 0x79),
            Color::Rgb(0x56, 0xB6, 0xC2),
        ],
    },
    Theme {
        name: "Monokai",
        text: Color::Rgb(0xF8, 0xF8, 0xF2),
        accent: Color::Rgb(0x66, 0xD9, 0xEF),
        input: Color::Rgb(0xE6, 0xDB, 0x74),
        success: Color::Rgb(0xA6, 0xE2, 0x2E),
        error: Color::Rgb(0xF9, 0x26, 0x72),
        warning: Color::Rgb(0xFD, 0x97, 0x1F),
        muted: Color::Rgb(0x75, 0x71, 0x5E),
        logo: [
            Color::Rgb(0xF9, 0x26, 0x72),
            Color::Rgb(0xFD, 0x97, 0x1F),
            Color::Rgb(0xE6, 0xDB, 0x74),
            Color::Rgb(0xA6, 0xE2, 0x2E),
            Color::Rgb(0x66, 0xD9, 0xEF),
        ],
    },
    Theme {
        name: "Rose Pine",
        text: Color::Rgb(0xE0, 0xDE, 0xF4),
        accent: Color::Rgb(0xC4, 0xA7, 0xE7),
        input: Color::Rgb(0xF6, 0xC1, 0x77),
        success: Color::Rgb(0x9C, 0xCF, 0xD8),
        error: Color::Rgb(0xEB, 0x6F, 0x92),
        warning: Color::Rgb(0xF6, 0xC1, 0x77),
        muted: Color::Rgb(0x6E, 0x6A, 0x86),
        logo: [
            Color::Rgb(0xEB, 0x6F, 0x92),
            Color::Rgb(0xF6, 0xC1, 0x77),
            Color::Rgb(0xEB, 0xBC, 0xBA),
            Color::Rgb(0x9C, 0xCF, 0xD8),
            Color::Rgb(0xC4, 0xA7, 0xE7),
        ],
    },
];

static CURRENT: RwLock<Theme> = RwLock::new(THEMES[0]);

pub fn theme() -> Theme {
    *CURRENT.read().unwrap()
}

pub fn set_theme(theme: Theme) {
    *CURRENT.write().unwrap() = theme;
}

pub fn index_of(name: &str) -> Option<usize> {
    THEMES.iter().position(|theme| theme.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_are_named_uniquely_and_findable() {
        for (index, theme) in THEMES.iter().enumerate() {
            assert_eq!(index_of(theme.name), Some(index));
        }
        let mut names: Vec<&str> = THEMES.iter().map(|theme| theme.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), THEMES.len());
    }

    #[test]
    fn every_theme_defines_a_text_color() {
        for theme in THEMES {
            assert_ne!(theme.text, Color::Reset, "{} has no text color", theme.name);
            assert_ne!(theme.text, Color::Black, "{} uses black text", theme.name);
        }
    }

    #[test]
    fn current_theme_is_swappable() {
        let original = theme();
        set_theme(THEMES[2]);
        assert_eq!(theme().name, THEMES[2].name);
        set_theme(original);
    }
}
