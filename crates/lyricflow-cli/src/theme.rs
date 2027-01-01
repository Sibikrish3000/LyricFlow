//! The terminal's colours.

use ratatui::style::{Color, Modifier, Style};

type Rgb = (u8, u8, u8);

/// Each colour twice: exactly, and as the nearest of the 16 every terminal has.
#[derive(Debug)]
pub struct Theme {
    pub name: &'static str,
    sung: (Rgb, Color),
    accent: (Rgb, Color),
}

/// The first is the standard one.
pub const THEMES: &[Theme] = &[
    Theme { name: "amber", sung: ((255, 196, 84), Color::Yellow), accent: ((110, 200, 220), Color::Cyan) },
    Theme { name: "ocean", sung: ((94, 200, 255), Color::LightCyan), accent: ((120, 150, 240), Color::Blue) },
    Theme { name: "rose", sung: ((255, 130, 170), Color::LightMagenta), accent: ((240, 190, 150), Color::Yellow) },
    Theme { name: "forest", sung: ((140, 220, 130), Color::LightGreen), accent: ((210, 200, 120), Color::Yellow) },
    Theme { name: "violet", sung: ((190, 150, 255), Color::LightMagenta), accent: ((120, 210, 200), Color::Cyan) },
    Theme { name: "crimson", sung: ((255, 105, 97), Color::LightRed), accent: ((200, 170, 170), Color::Gray) },
    Theme { name: "mono", sung: ((255, 255, 255), Color::White), accent: ((170, 170, 170), Color::Gray) },
];

/// The standard one for a name this version doesn't know.
pub fn theme(name: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.name == name).unwrap_or(&THEMES[0])
}

const UNSUNG: Rgb = (150, 150, 160);

/// What the terminal can show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Depth {
    /// `NO_COLOR`: bold and underlined instead.
    None,
    #[default]
    Basic,
    /// The word being sung fades in.
    True,
}

impl Depth {
    pub fn detect() -> Self {
        let var = |n| std::env::var(n).unwrap_or_default();
        if !var("NO_COLOR").is_empty() {
            Self::None
        } else if matches!(var("COLORTERM").as_str(), "truecolor" | "24bit") {
            Self::True
        } else {
            Self::Basic
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub depth: Depth,
    pub theme: &'static Theme,
    /// The terminal gives combining marks no room, as kitty does.
    pub narrow_marks: bool,
}

impl Look {
    /// The line being sung, `part` of the way (0 to 1) through a character.
    pub fn fill(self, part: f32) -> Style {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        match self.depth {
            Depth::None if part >= 0.5 => bold.add_modifier(Modifier::UNDERLINED),
            Depth::None => bold,
            Depth::Basic if part >= 0.5 => bold.fg(self.theme.sung.1),
            // Grey next to the colours that are nearly white.
            Depth::Basic if self.theme.sung.1 == Color::White => Style::new().fg(Color::Gray),
            Depth::Basic => bold,
            Depth::True => {
                let (from, to) = (UNSUNG, self.theme.sung.0);
                let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * part) as u8;
                bold.fg(Color::Rgb(mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2)))
            }
        }
    }

    pub fn dim(self) -> Style {
        match self.depth {
            Depth::None => Style::new().add_modifier(Modifier::DIM),
            _ => Style::new().fg(Color::DarkGray),
        }
    }

    pub fn accent(self) -> Style {
        match self.depth {
            Depth::None => Style::new().add_modifier(Modifier::BOLD),
            Depth::Basic => Style::new().fg(self.theme.accent.1),
            Depth::True => {
                let (r, g, b) = self.theme.accent.0;
                Style::new().fg(Color::Rgb(r, g, b))
            }
        }
    }
}
