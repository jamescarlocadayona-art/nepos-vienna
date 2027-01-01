use crate::graphics::{
    color::Color,
    drawing::{self, Rect, TextAlign},
    font_manager::FontManager,
    surface::RasterTarget,
    text::draw_text,
    GraphicsError,
};

use super::{theme::Theme, window::AppId};

const MENU_WIDTH: u32 = 300;
const MENU_HEIGHT: u32 = 326;

pub struct StartMenu {
    pub open: bool,
    query: [u8; 32],
    query_len: usize,
    recent: [Option<AppId>; 4],
}

impl StartMenu {
    pub const fn new() -> Self {
        Self {
            open: false,
            query: [0; 32],
            query_len: 0,
            recent: [None; 4],
        }
    }

    pub fn record_launch(&mut self, app: AppId) {
        self.recent.rotate_right(1);
        self.recent[0] = Some(app);
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        if !self.open {
            self.clear_query();
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.clear_query();
    }

    pub fn push_character(&mut self, character: u8) {
        if self.query_len < self.query.len() && character.is_ascii_graphic() {
            self.query[self.query_len] = character.to_ascii_uppercase();
            self.query_len += 1;
        }
    }

    pub fn backspace(&mut self) {
        self.query_len = self.query_len.saturating_sub(1);
        self.query[self.query_len] = 0;
    }

    pub fn query(&self) -> &str {
        core::str::from_utf8(&self.query[..self.query_len]).unwrap_or("")
    }

    pub fn app_at(&self, x: i32, y: i32, screen_height: usize) -> Option<AppId> {
        if !self.open {
            return None;
        }
        let top = screen_height as i32 - MENU_HEIGHT as i32 - 34;
        let left = 8;
        if (left + 150..left + MENU_WIDTH as i32 - 4).contains(&x)
            && (top + 88..top + 216).contains(&y)
        {
            return self
                .recent
                .get(((y - top - 88) / 32) as usize)
                .copied()
                .flatten();
        }
        if x < left + 12 || x >= left + 148 || y < top + 78 || y >= top + 246 {
            return None;
        }
        let row = ((y - top - 78) / 42) as usize;
        if row >= 4 {
            return None;
        }
        self.matching_apps().nth(row)
    }

    pub fn first_match(&self) -> Option<AppId> {
        self.matching_apps().next()
    }

    pub fn render<T: RasterTarget>(
        &self,
        target: &mut T,
        theme: &Theme,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        if !self.open {
            return Ok(());
        }
        let x = 8;
        let y = target.height() as i32 - MENU_HEIGHT as i32 - 34;
        drawing::draw_shadow(
            target,
            Rect::new(x, y, MENU_WIDTH, MENU_HEIGHT),
            8,
            theme.shadow,
        )?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(x, y, MENU_WIDTH, MENU_HEIGHT),
            8,
            Color::rgba(19, 45, 62, 245),
            true,
        )?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(x + 3, y + 3, MENU_WIDTH - 6, MENU_HEIGHT - 6),
            6,
            Color::rgba(231, 242, 248, 248),
            true,
        )?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(x + 7, y + 7, MENU_WIDTH - 14, 43),
            5,
            Color::rgba(38, 113, 149, 230),
            true,
        )?;
        drawing::draw_circle(target, x + 28, y + 28, 13, Color::rgb(103, 210, 221), true)?;
        drawing::draw_circle(target, x + 28, y + 28, 7, Color::rgb(35, 91, 126), true)?;
        draw_text(
            target,
            font,
            "NEPOS VIENNA",
            x + 52,
            y + 24,
            Color::WHITE,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "APPLICATIONS",
            x + 17,
            y + 61,
            Color::rgb(42, 84, 105),
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "RECENT",
            x + 160,
            y + 61,
            Color::rgb(42, 84, 105),
            TextAlign::Left,
        )?;

        for (index, app) in self.matching_apps().take(4).enumerate() {
            let row_y = y + 78 + index as i32 * 42;
            drawing::draw_rounded_rect(
                target,
                Rect::new(x + 12, row_y, 132, 34),
                4,
                Color::rgba(88, 177, 201, 60),
                true,
            )?;
            draw_text(
                target,
                font,
                app.title(),
                x + 22,
                row_y + 13,
                theme.text,
                TextAlign::Left,
            )?;
            draw_text(
                target,
                font,
                app.category(),
                x + 22,
                row_y + 27,
                Color::rgb(73, 100, 113),
                TextAlign::Left,
            )?;
        }
        for (index, recent) in self.recent.iter().flatten().copied().enumerate() {
            draw_text(
                target,
                font,
                recent.title(),
                x + 160,
                y + 88 + index as i32 * 32,
                Color::rgb(73, 100, 113),
                TextAlign::Left,
            )?;
        }

        drawing::draw_rounded_rect(
            target,
            Rect::new(x + 12, y + 260, MENU_WIDTH - 24, 28),
            4,
            Color::rgb(245, 249, 251),
            true,
        )?;
        let query = self.query();
        if query.is_empty() {
            draw_text(
                target,
                font,
                "SEARCH APPLICATIONS",
                x + 20,
                y + 270,
                Color::rgb(115, 135, 145),
                TextAlign::Left,
            )?;
        } else {
            draw_text(
                target,
                font,
                query,
                x + 20,
                y + 270,
                theme.text,
                TextAlign::Left,
            )?;
        }
        drawing::fill_rect(
            target,
            Rect::new(x + 12, y + 298, MENU_WIDTH - 24, 1),
            Color::rgb(178, 200, 210),
        )?;
        draw_text(
            target,
            font,
            "SETTINGS",
            x + 20,
            y + 309,
            Color::rgb(42, 84, 105),
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "POWER",
            x + MENU_WIDTH as i32 - 66,
            y + 309,
            Color::rgb(42, 84, 105),
            TextAlign::Left,
        )?;
        Ok(())
    }

    fn matches(&self, app: AppId) -> bool {
        let query = self.query();
        query.is_empty() || app.title().contains(query) || app.category().contains(query)
    }

    fn matching_apps(&self) -> impl Iterator<Item = AppId> + '_ {
        AppId::ALL.into_iter().filter(|app| self.matches(*app))
    }

    fn clear_query(&mut self) {
        self.query.fill(0);
        self.query_len = 0;
    }
}

impl Default for StartMenu {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_filters_launcher_and_backspace_updates_query() {
        let mut menu = StartMenu::new();
        menu.open = true;
        menu.push_character(b's');
        assert_eq!(menu.query(), "S");
        assert_eq!(
            menu.app_at(30, 600 - MENU_HEIGHT as i32 - 34 + 90, 600),
            Some(AppId::Welcome)
        );
        menu.backspace();
        assert_eq!(menu.query(), "");
    }

    #[test]
    fn recently_launched_application_is_selectable_from_the_launcher() {
        let mut menu = StartMenu::new();
        menu.open = true;
        menu.record_launch(AppId::Settings);
        let top = 600 - MENU_HEIGHT as i32 - 34;
        assert_eq!(menu.app_at(180, top + 90, 600), Some(AppId::Settings));
    }

    #[test]
    fn terminal_is_discoverable_and_selectable_through_search() {
        let mut menu = StartMenu::new();
        menu.open = true;
        for character in "terminal".bytes() {
            menu.push_character(character);
        }
        let top = 600 - MENU_HEIGHT as i32 - 34;
        assert_eq!(menu.first_match(), Some(AppId::Terminal));
        assert_eq!(menu.app_at(30, top + 90, 600), Some(AppId::Terminal));
    }
}
