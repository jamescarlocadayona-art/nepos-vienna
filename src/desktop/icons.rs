use crate::graphics::{
    color::Color,
    drawing::{self, Rect, TextAlign},
    font_manager::FontManager,
    surface::RasterTarget,
    text::draw_text,
    GraphicsError,
};

use super::{theme::Theme, window::AppId};

const ICON_COUNT: usize = 4;

#[derive(Clone, Copy)]
struct DesktopIcon {
    app: AppId,
    label: &'static str,
    x: i32,
    y: i32,
}

pub struct IconManager {
    icons: [DesktopIcon; ICON_COUNT],
    selected: Option<usize>,
    dragging: Option<usize>,
}

impl IconManager {
    pub const fn new() -> Self {
        Self {
            icons: [
                DesktopIcon {
                    app: AppId::SystemInfo,
                    label: "COMPUTER",
                    x: 24,
                    y: 28,
                },
                DesktopIcon {
                    app: AppId::Files,
                    label: "FILES",
                    x: 24,
                    y: 112,
                },
                DesktopIcon {
                    app: AppId::Settings,
                    label: "SETTINGS",
                    x: 24,
                    y: 196,
                },
                DesktopIcon {
                    app: AppId::Welcome,
                    label: "WELCOME",
                    x: 24,
                    y: 280,
                },
            ],
            selected: None,
            dragging: None,
        }
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        self.icons.iter().position(|icon| {
            x >= icon.x - 4 && x < icon.x + 72 && y >= icon.y - 4 && y < icon.y + 68
        })
    }

    pub fn select(&mut self, index: usize) {
        if index < ICON_COUNT {
            self.selected = Some(index);
            self.dragging = Some(index);
        }
    }

    pub fn release(&mut self) {
        self.dragging = None;
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    pub fn move_selected(&mut self, dx: i32, dy: i32, screen_width: usize, work_height: usize) {
        let Some(index) = self.dragging else {
            return;
        };
        let icon = &mut self.icons[index];
        icon.x = icon.x.saturating_add(dx).clamp(
            4.min(screen_width.saturating_sub(1) as i32),
            screen_width.saturating_sub(76).max(4) as i32,
        );
        icon.y = icon.y.saturating_add(dy).clamp(
            4.min(work_height.saturating_sub(1) as i32),
            work_height.saturating_sub(72).max(4) as i32,
        );
    }

    pub fn app_at(&self, index: usize) -> Option<AppId> {
        self.icons.get(index).map(|icon| icon.app)
    }

    pub fn render<T: RasterTarget>(
        &self,
        target: &mut T,
        theme: &Theme,
        pointer: (i32, i32),
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        for (index, icon) in self.icons.iter().enumerate() {
            let hovered = pointer.0 >= icon.x - 4
                && pointer.0 < icon.x + 72
                && pointer.1 >= icon.y - 4
                && pointer.1 < icon.y + 68;
            if self.selected == Some(index) || hovered {
                drawing::draw_rounded_rect(
                    target,
                    Rect::new(icon.x - 4, icon.y - 4, 76, 72),
                    7,
                    Color::rgba(theme.accent.red, theme.accent.green, theme.accent.blue, 86),
                    true,
                )?;
                drawing::draw_rounded_rect(
                    target,
                    Rect::new(icon.x - 4, icon.y - 4, 76, 72),
                    7,
                    Color::rgba(220, 247, 255, 190),
                    false,
                )?;
            }
            draw_icon_glyph(target, icon.app, icon.x + 17, icon.y + 5)?;
            draw_text(
                target,
                font,
                icon.label,
                icon.x + 34,
                icon.y + 53,
                Color::WHITE,
                TextAlign::Center,
            )?;
        }
        Ok(())
    }
}

impl Default for IconManager {
    fn default() -> Self {
        Self::new()
    }
}

fn draw_icon_glyph<T: RasterTarget>(
    target: &mut T,
    app: AppId,
    x: i32,
    y: i32,
) -> Result<(), GraphicsError> {
    let (main, accent) = match app {
        AppId::Welcome => (Color::rgb(34, 138, 187), Color::rgb(109, 225, 233)),
        AppId::Files => (Color::rgb(48, 139, 137), Color::rgb(224, 192, 106)),
        AppId::Settings => (Color::rgb(77, 111, 147), Color::rgb(195, 220, 229)),
        AppId::SystemInfo => (Color::rgb(63, 117, 153), Color::rgb(115, 215, 213)),
        _ => (Color::rgb(77, 111, 147), Color::rgb(195, 220, 229)),
    };
    drawing::draw_rounded_rect(
        target,
        Rect::new(x, y, 34, 32),
        5,
        Color::rgba(240, 250, 255, 225),
        true,
    )?;
    drawing::draw_rounded_rect(target, Rect::new(x + 3, y + 3, 28, 22), 3, main, true)?;
    drawing::fill_rect(
        target,
        Rect::new(x + 5, y + 6, 24, 2),
        Color::rgba(255, 255, 255, 180),
    )?;
    drawing::draw_rounded_rect(target, Rect::new(x + 9, y + 19, 17, 7), 2, accent, true)?;
    Ok(())
}
