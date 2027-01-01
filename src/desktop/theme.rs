use crate::graphics::color::Color;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeKind {
    Aero,
    Basic,
    Classic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wallpaper {
    Vienna,
    Tidal,
    Aurora,
}

impl Wallpaper {
    pub const fn next(self) -> Self {
        match self {
            Self::Vienna => Self::Tidal,
            Self::Tidal => Self::Aurora,
            Self::Aurora => Self::Vienna,
        }
    }

    pub const fn colors(self) -> (Color, Color) {
        match self {
            Self::Vienna => (Color::rgb(10, 49, 77), Color::rgb(20, 92, 111)),
            Self::Tidal => (Color::rgb(12, 49, 67), Color::rgb(24, 126, 128)),
            Self::Aurora => (Color::rgb(29, 42, 87), Color::rgb(74, 68, 127)),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub kind: ThemeKind,
    pub desktop_top: Color,
    pub desktop_bottom: Color,
    pub taskbar: Color,
    pub taskbar_edge: Color,
    pub active_title: Color,
    pub inactive_title: Color,
    pub window_body: Color,
    pub border: Color,
    pub accent: Color,
    pub text: Color,
    pub muted_text: Color,
    pub shadow: Color,
}

impl Theme {
    pub const fn nepos_vienna_aero() -> Self {
        Self {
            kind: ThemeKind::Aero,
            desktop_top: Color::rgb(10, 49, 77),
            desktop_bottom: Color::rgb(20, 92, 111),
            taskbar: Color::rgba(11, 34, 52, 226),
            taskbar_edge: Color::rgba(160, 220, 246, 180),
            active_title: Color::rgba(58, 147, 195, 220),
            inactive_title: Color::rgba(48, 73, 91, 225),
            window_body: Color::rgba(231, 242, 248, 238),
            border: Color::rgba(208, 237, 250, 220),
            accent: Color::rgb(82, 202, 220),
            text: Color::rgb(18, 38, 51),
            muted_text: Color::rgb(183, 209, 222),
            shadow: Color::rgba(0, 0, 0, 92),
        }
    }

    pub const fn basic() -> Self {
        Self {
            kind: ThemeKind::Basic,
            desktop_top: Color::rgb(100, 100, 100),
            desktop_bottom: Color::rgb(160, 160, 160),
            taskbar: Color::rgba(128, 128, 128, 240),
            taskbar_edge: Color::rgba(220, 220, 220, 220),
            active_title: Color::rgba(100, 100, 100, 240),
            inactive_title: Color::rgba(150, 150, 150, 240),
            window_body: Color::rgba(235, 235, 235, 245),
            border: Color::rgba(200, 200, 200, 240),
            accent: Color::rgb(130, 130, 130),
            text: Color::rgb(24, 24, 24),
            muted_text: Color::rgb(190, 190, 190),
            shadow: Color::rgba(0, 0, 0, 64),
        }
    }

    pub const fn classic() -> Self {
        Self {
            kind: ThemeKind::Classic,
            desktop_top: Color::rgb(0, 128, 128),
            desktop_bottom: Color::rgb(0, 128, 128),
            taskbar: Color::rgba(192, 192, 192, 255),
            taskbar_edge: Color::rgba(255, 255, 255, 255),
            active_title: Color::rgba(0, 64, 128, 255),
            inactive_title: Color::rgba(128, 128, 128, 255),
            window_body: Color::rgba(192, 192, 192, 255),
            border: Color::rgba(255, 255, 255, 255),
            accent: Color::rgb(0, 64, 128),
            text: Color::rgb(0, 0, 0),
            muted_text: Color::rgb(96, 96, 96),
            shadow: Color::rgba(0, 0, 0, 64),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::nepos_vienna_aero()
    }
}
