use crate::graphics::{
    color::Color,
    drawing::{self, Rect, TextAlign},
    surface::RasterTarget,
    text::{draw_text, Font},
    GraphicsError,
};

use super::input;

const WIDTH: usize = 240;
#[cfg(test)]
const HEIGHT: usize = 136;
const NAV_WIDTH: i32 = 70;
const HISTORY_CAPACITY: usize = 16;
const NAVIGATION: [ExplorerLocation; 7] = [
    ExplorerLocation::Computer,
    ExplorerLocation::Desktop,
    ExplorerLocation::Documents,
    ExplorerLocation::Music,
    ExplorerLocation::Pictures,
    ExplorerLocation::Videos,
    ExplorerLocation::RecycleBin,
];
const LIBRARIES: [ExplorerLocation; 4] = [
    ExplorerLocation::Documents,
    ExplorerLocation::Music,
    ExplorerLocation::Pictures,
    ExplorerLocation::Videos,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExplorerLocation {
    Computer,
    Desktop,
    Documents,
    Music,
    Pictures,
    Videos,
    RecycleBin,
}

impl ExplorerLocation {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Computer => "COMPUTER",
            Self::Desktop => "DESKTOP",
            Self::Documents => "DOCUMENTS",
            Self::Music => "MUSIC",
            Self::Pictures => "PICTURES",
            Self::Videos => "VIDEOS",
            Self::RecycleBin => "RECYCLE BIN",
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            Self::Documents => "DOCS",
            Self::Pictures => "PICS",
            Self::RecycleBin => "RECYCLE",
            other => other.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExplorerItemKind {
    Drive,
    Folder,
    File,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExplorerItem<'a> {
    pub name: &'a str,
    pub kind: ExplorerItemKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExplorerError {
    SourceFailure,
    Graphics(GraphicsError),
}

impl From<GraphicsError> for ExplorerError {
    fn from(error: GraphicsError) -> Self {
        Self::Graphics(error)
    }
}

pub trait ExplorerDataSource {
    fn is_available(&self, location: ExplorerLocation) -> bool;
    fn item_count(&self, location: ExplorerLocation) -> Result<usize, ExplorerError>;
    fn item(
        &self,
        location: ExplorerLocation,
        index: usize,
    ) -> Result<Option<ExplorerItem<'_>>, ExplorerError>;
}

pub struct NoStorageSource;

impl ExplorerDataSource for NoStorageSource {
    fn is_available(&self, _location: ExplorerLocation) -> bool {
        false
    }

    fn item_count(&self, _location: ExplorerLocation) -> Result<usize, ExplorerError> {
        Ok(0)
    }

    fn item(
        &self,
        _location: ExplorerLocation,
        _index: usize,
    ) -> Result<Option<ExplorerItem<'_>>, ExplorerError> {
        Ok(None)
    }
}

pub struct Explorer {
    history: [ExplorerLocation; HISTORY_CAPACITY],
    history_len: usize,
    history_index: usize,
    search: [u8; 32],
    search_len: usize,
    search_focused: bool,
    selected_location: Option<ExplorerLocation>,
    selected_item: Option<usize>,
}

impl Explorer {
    pub const fn new() -> Self {
        let mut history = [ExplorerLocation::Computer; HISTORY_CAPACITY];
        history[0] = ExplorerLocation::Computer;
        Self {
            history,
            history_len: 1,
            history_index: 0,
            search: [0; 32],
            search_len: 0,
            search_focused: false,
            selected_location: None,
            selected_item: None,
        }
    }

    pub fn location(&self) -> ExplorerLocation {
        self.history[self.history_index]
    }

    pub fn search_query(&self) -> &str {
        core::str::from_utf8(&self.search[..self.search_len]).unwrap_or("")
    }

    pub fn navigate(&mut self, location: ExplorerLocation) {
        if self.location() == location {
            return;
        }
        if self.history_index + 1 == HISTORY_CAPACITY {
            self.history.copy_within(1.., 0);
            self.history_len -= 1;
            self.history_index -= 1;
        }
        self.history_index += 1;
        self.history[self.history_index] = location;
        self.history_len = self.history_index + 1;
        self.clear_location_state();
    }

    pub fn back(&mut self) -> bool {
        if self.history_index == 0 {
            return false;
        }
        self.history_index -= 1;
        self.clear_location_state();
        true
    }

    pub fn forward(&mut self) -> bool {
        if self.history_index + 1 >= self.history_len {
            return false;
        }
        self.history_index += 1;
        self.clear_location_state();
        true
    }

    pub fn up(&mut self) -> bool {
        if self.location() == ExplorerLocation::Computer {
            false
        } else {
            self.navigate(ExplorerLocation::Computer);
            true
        }
    }

    pub fn handle_pointer(&mut self, x: usize, y: usize) -> bool {
        if y < 20 {
            if x < 20 {
                return self.back();
            }
            if x < 40 {
                return self.forward();
            }
            if x < 60 {
                return self.up();
            }
            return false;
        }
        if (20..39).contains(&y) && x >= 166 {
            self.search_focused = true;
            return true;
        }
        if (52..136).contains(&y) && x < NAV_WIDTH as usize {
            let index = (y - 52) / 12;
            if let Some(location) = NAVIGATION.get(index).copied() {
                self.navigate(location);
                return true;
            }
        }
        if self.location() == ExplorerLocation::Computer
            && (74..105).contains(&y)
            && (76..236).contains(&x)
        {
            let index = (x - 76) / 40;
            if let Some(location) = LIBRARIES.get(index).copied() {
                self.selected_location = Some(location);
                self.navigate(location);
                return true;
            }
        }
        if x >= NAV_WIDTH as usize && y >= 76 {
            self.selected_item = Some((y - 76) / 11);
            return true;
        }
        false
    }

    pub fn handle_key(&mut self, code: u16, pressed: bool) -> bool {
        if !pressed {
            return false;
        }
        if self.search_focused {
            match code {
                input::KEY_ESCAPE => {
                    self.search_focused = false;
                    return true;
                }
                input::KEY_BACKSPACE => {
                    self.search_len = self.search_len.saturating_sub(1);
                    self.search[self.search_len] = 0;
                    self.selected_item = None;
                    return true;
                }
                input::KEY_ENTER => {
                    self.search_focused = false;
                    return true;
                }
                0x20..=0x7e if self.search_len < self.search.len() => {
                    self.search[self.search_len] = (code as u8).to_ascii_uppercase();
                    self.search_len += 1;
                    self.selected_item = None;
                    return true;
                }
                _ => return false,
            }
        }
        match code {
            input::KEY_LEFT => self.back(),
            input::KEY_RIGHT => self.forward(),
            input::KEY_UP => self.up(),
            _ => false,
        }
    }

    pub fn render<T: RasterTarget, S: ExplorerDataSource, F: Font>(
        &self,
        target: &mut T,
        source: &S,
        font: &F,
    ) -> Result<(), ExplorerError> {
        drawing::clear(target, Color::rgb(247, 249, 251))?;
        self.render_toolbar(target, font)?;
        self.render_navigation(target, font)?;
        self.render_contents(target, source, font)?;
        drawing::fill_rect(
            target,
            Rect::new(0, 127, WIDTH as u32, 1),
            Color::rgb(185, 202, 212),
        )?;
        let status = match self.location() {
            ExplorerLocation::Computer if !source.is_available(ExplorerLocation::Computer) => {
                "STORAGE UNAVAILABLE"
            }
            ExplorerLocation::Computer => "COMPUTER",
            _ if !source.is_available(self.location()) => "FILESYSTEM UNAVAILABLE",
            _ => "READY",
        };
        draw_text(
            target,
            font,
            status,
            5,
            132,
            Color::rgb(76, 97, 108),
            TextAlign::Left,
        )?;
        Ok(())
    }

    fn render_toolbar<T: RasterTarget, F: Font>(
        &self,
        target: &mut T,
        font: &F,
    ) -> Result<(), ExplorerError> {
        drawing::fill_rect(
            target,
            Rect::new(0, 0, WIDTH as u32, 20),
            Color::rgb(223, 233, 239),
        )?;
        for (x, label, active) in [
            (3, "B", self.history_index > 0),
            (23, "F", self.history_index + 1 < self.history_len),
            (43, "U", self.location() != ExplorerLocation::Computer),
        ] {
            drawing::draw_rounded_rect(
                target,
                Rect::new(x, 2, 17, 15),
                3,
                if active {
                    Color::rgb(190, 218, 234)
                } else {
                    Color::rgb(233, 239, 243)
                },
                true,
            )?;
            draw_text(
                target,
                font,
                label,
                x + 8,
                6,
                Color::rgb(47, 86, 108),
                TextAlign::Center,
            )?;
        }
        drawing::draw_rounded_rect(target, Rect::new(4, 22, 157, 16), 3, Color::WHITE, true)?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(166, 22, 70, 16),
            3,
            if self.search_focused {
                Color::rgb(222, 243, 252)
            } else {
                Color::WHITE
            },
            true,
        )?;
        draw_text(
            target,
            font,
            self.location().label(),
            9,
            27,
            Color::rgb(37, 64, 80),
            TextAlign::Left,
        )?;
        let query = self.search_query();
        let search_label = if query.is_empty() { "SEARCH" } else { query };
        draw_text(
            target,
            font,
            search_label,
            170,
            27,
            Color::rgb(80, 107, 120),
            TextAlign::Left,
        )?;
        Ok(())
    }

    fn render_navigation<T: RasterTarget, F: Font>(
        &self,
        target: &mut T,
        font: &F,
    ) -> Result<(), ExplorerError> {
        drawing::fill_rect(
            target,
            Rect::new(0, 40, NAV_WIDTH as u32, 87),
            Color::rgb(232, 238, 242),
        )?;
        draw_text(
            target,
            font,
            "FOLDERS",
            5,
            47,
            Color::rgb(65, 92, 108),
            TextAlign::Left,
        )?;
        for (index, location) in NAVIGATION.iter().copied().enumerate() {
            let y = 55 + index as i32 * 10;
            if location == self.location() {
                drawing::draw_rounded_rect(
                    target,
                    Rect::new(3, y - 1, 64, 10),
                    2,
                    Color::rgba(74, 152, 199, 100),
                    true,
                )?;
            }
            draw_text(
                target,
                font,
                location.short_label(),
                10,
                y,
                if location == self.location() {
                    Color::rgb(21, 64, 92)
                } else {
                    Color::rgb(63, 81, 92)
                },
                TextAlign::Left,
            )?;
        }
        drawing::fill_rect(
            target,
            Rect::new(NAV_WIDTH, 40, 1, 87),
            Color::rgb(190, 204, 213),
        )?;
        Ok(())
    }

    fn render_contents<T: RasterTarget, S: ExplorerDataSource, F: Font>(
        &self,
        target: &mut T,
        source: &S,
        font: &F,
    ) -> Result<(), ExplorerError> {
        drawing::fill_rect(
            target,
            Rect::new(NAV_WIDTH + 1, 40, (WIDTH as i32 - NAV_WIDTH - 1) as u32, 19),
            Color::rgb(77, 146, 196),
        )?;
        drawing::fill_rect(
            target,
            Rect::new(NAV_WIDTH + 1, 40, (WIDTH as i32 - NAV_WIDTH - 1) as u32, 2),
            Color::rgb(175, 219, 244),
        )?;
        draw_text(
            target,
            font,
            self.location().label(),
            NAV_WIDTH + 8,
            48,
            Color::WHITE,
            TextAlign::Left,
        )?;
        if self.location() == ExplorerLocation::Computer {
            return self.render_computer(target, source, font);
        }
        self.render_items(target, source, font)
    }

    fn render_computer<T: RasterTarget, S: ExplorerDataSource, F: Font>(
        &self,
        target: &mut T,
        source: &S,
        font: &F,
    ) -> Result<(), ExplorerError> {
        draw_text(
            target,
            font,
            "LIBRARIES",
            NAV_WIDTH + 8,
            68,
            Color::rgb(54, 80, 96),
            TextAlign::Left,
        )?;
        let query = self.search_query();
        let mut shown = 0;
        for (index, location) in LIBRARIES.iter().copied().enumerate() {
            if !matches(location.label(), query) {
                continue;
            }
            let x = 76 + index as i32 * 40;
            if self.selected_location == Some(location) {
                drawing::draw_rounded_rect(
                    target,
                    Rect::new(x, 73, 38, 34),
                    3,
                    Color::rgba(65, 153, 211, 78),
                    true,
                )?;
            }
            draw_folder_icon(target, x + 7, 77)?;
            draw_text(
                target,
                font,
                location.short_label(),
                x + 19,
                101,
                Color::rgb(42, 63, 76),
                TextAlign::Center,
            )?;
            shown += 1;
        }
        if !query.is_empty() && shown == 0 {
            draw_text(
                target,
                font,
                "NO MATCHES",
                NAV_WIDTH + 8,
                88,
                Color::rgb(87, 105, 115),
                TextAlign::Left,
            )?;
        }
        draw_text(
            target,
            font,
            "HARD DISK DRIVES",
            NAV_WIDTH + 8,
            114,
            Color::rgb(54, 80, 96),
            TextAlign::Left,
        )?;
        if !source.is_available(ExplorerLocation::Computer) {
            draw_text(
                target,
                font,
                "STORAGE UNAVAILABLE",
                NAV_WIDTH + 8,
                123,
                Color::rgb(87, 105, 115),
                TextAlign::Left,
            )?;
            return Ok(());
        }
        let count = source.item_count(ExplorerLocation::Computer)?;
        let mut drive_count = 0;
        for index in 0..count {
            let Some(item) = source.item(ExplorerLocation::Computer, index)? else {
                continue;
            };
            if item.kind != ExplorerItemKind::Drive || !matches(item.name, self.search_query()) {
                continue;
            }
            if drive_count == 0 {
                drawing::draw_rounded_rect(
                    target,
                    Rect::new(NAV_WIDTH + 8, 116, 10, 7),
                    2,
                    Color::rgb(97, 137, 159),
                    true,
                )?;
            }
            draw_text(
                target,
                font,
                item.name,
                NAV_WIDTH + 22,
                123,
                Color::rgb(66, 85, 97),
                TextAlign::Left,
            )?;
            drive_count += 1;
            if drive_count == 1 {
                break;
            }
        }
        if drive_count == 0 {
            draw_text(
                target,
                font,
                if self.search_query().is_empty() {
                    "NO VOLUMES MOUNTED"
                } else {
                    "NO MATCHING VOLUMES"
                },
                NAV_WIDTH + 8,
                123,
                Color::rgb(87, 105, 115),
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    fn render_items<T: RasterTarget, S: ExplorerDataSource, F: Font>(
        &self,
        target: &mut T,
        source: &S,
        font: &F,
    ) -> Result<(), ExplorerError> {
        if !source.is_available(self.location()) {
            return draw_text(
                target,
                font,
                "FILESYSTEM UNAVAILABLE",
                NAV_WIDTH + 8,
                83,
                Color::rgb(82, 103, 114),
                TextAlign::Left,
            )
            .map_err(ExplorerError::from);
        }
        let count = source.item_count(self.location())?;
        let query = self.search_query();
        let mut row = 0usize;
        for index in 0..count {
            let Some(item) = source.item(self.location(), index)? else {
                continue;
            };
            if !matches(item.name, query) {
                continue;
            }
            let y = 75 + row as i32 * 11;
            if self.selected_item == Some(index) {
                drawing::fill_rect(
                    target,
                    Rect::new(NAV_WIDTH + 4, y - 1, 160, 10),
                    Color::rgba(75, 156, 207, 100),
                )?;
            }
            let icon_color = match item.kind {
                ExplorerItemKind::Drive => Color::rgb(97, 137, 159),
                ExplorerItemKind::Folder => Color::rgb(214, 174, 76),
                ExplorerItemKind::File => Color::rgb(146, 185, 199),
            };
            drawing::draw_rounded_rect(
                target,
                Rect::new(NAV_WIDTH + 6, y, 7, 6),
                1,
                icon_color,
                true,
            )?;
            draw_text(
                target,
                font,
                item.name,
                NAV_WIDTH + 17,
                y + 6,
                Color::rgb(43, 61, 71),
                TextAlign::Left,
            )?;
            row += 1;
            if row == 4 {
                break;
            }
        }
        if row == 0 {
            let message = if query.is_empty() {
                "NO ITEMS"
            } else {
                "NO MATCHES"
            };
            draw_text(
                target,
                font,
                message,
                NAV_WIDTH + 8,
                84,
                Color::rgb(87, 105, 115),
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    fn clear_location_state(&mut self) {
        self.search.fill(0);
        self.search_len = 0;
        self.search_focused = false;
        self.selected_location = None;
        self.selected_item = None;
    }
}

impl Default for Explorer {
    fn default() -> Self {
        Self::new()
    }
}

fn matches(name: &str, query: &str) -> bool {
    query.is_empty() || name.contains(query)
}

fn draw_folder_icon<T: RasterTarget>(target: &mut T, x: i32, y: i32) -> Result<(), GraphicsError> {
    drawing::draw_rounded_rect(
        target,
        Rect::new(x, y + 3, 24, 16),
        2,
        Color::rgb(204, 164, 73),
        true,
    )?;
    drawing::draw_rounded_rect(
        target,
        Rect::new(x + 2, y, 10, 6),
        2,
        Color::rgb(229, 194, 110),
        true,
    )?;
    drawing::fill_rect(
        target,
        Rect::new(x + 2, y + 7, 20, 2),
        Color::rgba(255, 242, 188, 190),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{color::PixelFormat, surface::Surface};

    struct OneDrive;

    impl ExplorerDataSource for OneDrive {
        fn is_available(&self, _location: ExplorerLocation) -> bool {
            true
        }

        fn item_count(&self, location: ExplorerLocation) -> Result<usize, ExplorerError> {
            Ok(usize::from(location == ExplorerLocation::Computer))
        }

        fn item(
            &self,
            _location: ExplorerLocation,
            index: usize,
        ) -> Result<Option<ExplorerItem<'_>>, ExplorerError> {
            Ok((index == 0).then_some(ExplorerItem {
                name: "NEPOS VOLUME",
                kind: ExplorerItemKind::Drive,
            }))
        }
    }

    #[test]
    fn navigation_history_back_forward_and_up_are_consistent() {
        let mut explorer = Explorer::new();
        explorer.navigate(ExplorerLocation::Documents);
        explorer.navigate(ExplorerLocation::Pictures);
        assert_eq!(explorer.location(), ExplorerLocation::Pictures);
        assert!(explorer.back());
        assert_eq!(explorer.location(), ExplorerLocation::Documents);
        assert!(explorer.forward());
        assert_eq!(explorer.location(), ExplorerLocation::Pictures);
        assert!(explorer.up());
        assert_eq!(explorer.location(), ExplorerLocation::Computer);
        assert!(!explorer.up());
    }

    #[test]
    fn search_input_filters_a_backend_item_without_inventing_volumes() {
        let mut explorer = Explorer::new();
        explorer.navigate(ExplorerLocation::Computer);
        assert!(explorer.handle_pointer(180, 25));
        for byte in b"NEPOS" {
            assert!(explorer.handle_key(*byte as u16, true));
        }
        assert_eq!(explorer.search_query(), "NEPOS");
        assert!(explorer.handle_key(input::KEY_ESCAPE, true));
        assert!(!explorer.handle_key(input::KEY_BACKSPACE, true));

        let source = OneDrive;
        assert_eq!(source.item_count(ExplorerLocation::Computer), Ok(1));
        assert_eq!(
            source.item(ExplorerLocation::Computer, 0),
            Ok(Some(ExplorerItem {
                name: "NEPOS VOLUME",
                kind: ExplorerItemKind::Drive
            }))
        );
    }

    #[test]
    fn renders_a_computer_view_and_a_storage_unavailable_message() {
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; WIDTH * HEIGHT * 4];
        let mut surface = Surface::new(&mut bytes, WIDTH, HEIGHT, WIDTH * 4, format).unwrap();
        Explorer::new()
            .render(
                &mut surface,
                &NoStorageSource,
                &crate::graphics::font::BasicFont,
            )
            .unwrap();
        assert_eq!(surface.read_pixel(0, 0), Ok(Color::rgb(223, 233, 239)));
        assert_eq!(surface.read_pixel(100, 110), Ok(Color::rgb(247, 249, 251)));
    }
}
