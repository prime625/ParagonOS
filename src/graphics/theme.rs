//! Fixed-capacity desktop theme and wallpaper palettes.
//! Persistence is handled by the desktop preferences module.

use super::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Midnight,
    Light,
    Aurora,
}

impl Theme {
    pub const fn index(self) -> u8 {
        match self { Self::Midnight => 0, Self::Light => 1, Self::Aurora => 2 }
    }
    pub fn from_index(index: u8) -> Option<Self> {
        match index { 0 => Some(Self::Midnight), 1 => Some(Self::Light), 2 => Some(Self::Aurora), _ => None }
    }
    pub const fn next(self) -> Self {
        match self { Self::Midnight => Self::Light, Self::Light => Self::Aurora, Self::Aurora => Self::Midnight }
    }
    pub const fn name(self) -> &'static str {
        match self { Self::Midnight => "MIDNIGHT", Self::Light => "LIGHT", Self::Aurora => "AURORA" }
    }
    pub const fn palette(self) -> Palette {
        match self {
            Self::Midnight => Palette {
                accent: Color { red: 36, green: 184, blue: 218 },
                panel: Color { red: 19, green: 31, blue: 51 },
                panel_light: Color { red: 31, green: 48, blue: 72 },
                text: Color { red: 232, green: 240, blue: 250 },
                muted: Color { red: 151, green: 174, blue: 198 },
                window_body: Color { red: 230, green: 237, blue: 246 },
                window_ink: Color { red: 28, green: 45, blue: 68 },
                window_muted: Color { red: 65, green: 91, blue: 125 },
                line: Color { red: 194, green: 207, blue: 223 },
                row: Color { red: 214, green: 225, blue: 239 },
            },
            Self::Light => Palette {
                accent: Color { red: 34, green: 119, blue: 184 },
                panel: Color { red: 225, green: 234, blue: 244 },
                panel_light: Color { red: 196, green: 213, blue: 232 },
                text: Color { red: 25, green: 43, blue: 64 },
                muted: Color { red: 75, green: 99, blue: 126 },
                window_body: Color { red: 249, green: 251, blue: 254 },
                window_ink: Color { red: 28, green: 45, blue: 68 },
                window_muted: Color { red: 75, green: 99, blue: 126 },
                line: Color { red: 190, green: 205, blue: 222 },
                row: Color { red: 218, green: 231, blue: 245 },
            },
            Self::Aurora => Palette {
                accent: Color { red: 105, green: 220, blue: 185 },
                panel: Color { red: 24, green: 38, blue: 57 },
                panel_light: Color { red: 43, green: 67, blue: 83 },
                text: Color { red: 235, green: 250, blue: 246 },
                muted: Color { red: 153, green: 194, blue: 187 },
                window_body: Color { red: 231, green: 244, blue: 239 },
                window_ink: Color { red: 28, green: 61, blue: 57 },
                window_muted: Color { red: 65, green: 112, blue: 103 },
                line: Color { red: 183, green: 216, blue: 205 },
                row: Color { red: 204, green: 231, blue: 220 },
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wallpaper { DeepSpace, AuroraWave, EmberDusk }

impl Wallpaper {
    pub const fn index(self) -> u8 {
        match self { Self::DeepSpace => 0, Self::AuroraWave => 1, Self::EmberDusk => 2 }
    }
    pub fn from_index(index: u8) -> Option<Self> {
        match index { 0 => Some(Self::DeepSpace), 1 => Some(Self::AuroraWave), 2 => Some(Self::EmberDusk), _ => None }
    }
    pub const fn next(self) -> Self {
        match self { Self::DeepSpace => Self::AuroraWave, Self::AuroraWave => Self::EmberDusk, Self::EmberDusk => Self::DeepSpace }
    }
    pub const fn name(self) -> &'static str {
        match self { Self::DeepSpace => "DEEP SPACE", Self::AuroraWave => "AURORA WAVE", Self::EmberDusk => "EMBER DUSK" }
    }
    /// Deterministic, allocation-free gradient with a subtle horizontal wave.
    pub fn color_at(self, x: usize, y: usize, width: usize, height: usize) -> Color {
        let vertical = y.saturating_mul(100) / height.max(1);
        let horizontal = x.saturating_mul(24) / width.max(1);
        match self {
            Self::DeepSpace => Color { red: (8 + vertical / 5 + horizontal / 4) as u8,
                green: (15 + vertical / 3 + horizontal / 3) as u8,
                blue: (38 + vertical / 2 + horizontal) as u8 },
            Self::AuroraWave => Color { red: (7 + vertical / 4 + horizontal / 3) as u8,
                green: (25 + vertical / 2 + horizontal) as u8,
                blue: (38 + vertical / 2 + horizontal / 2) as u8 },
            Self::EmberDusk => Color { red: (24 + vertical / 2 + horizontal) as u8,
                green: (12 + vertical / 4 + horizontal / 3) as u8,
                blue: (31 + vertical / 3 + horizontal / 4) as u8 },
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub accent: Color,
    pub panel: Color,
    pub panel_light: Color,
    pub text: Color,
    pub muted: Color,
    pub window_body: Color,
    pub window_ink: Color,
    pub window_muted: Color,
    pub line: Color,
    pub row: Color,
}

pub fn self_test() -> bool {
    let midnight = Theme::Midnight.palette();
    let light = Theme::Light.palette();
    let aurora = Theme::Aurora.palette();
    Theme::Midnight.next() == Theme::Light
        && Theme::Light.next() == Theme::Aurora
        && Theme::Aurora.next() == Theme::Midnight
        && midnight.panel != light.panel
        && light.accent != aurora.accent
        && Wallpaper::DeepSpace.next() == Wallpaper::AuroraWave
        && Wallpaper::AuroraWave.next() == Wallpaper::EmberDusk
        && Wallpaper::EmberDusk.next() == Wallpaper::DeepSpace
        && Wallpaper::DeepSpace.color_at(0, 0, 640, 480)
            != Wallpaper::EmberDusk.color_at(0, 0, 640, 480)
}
