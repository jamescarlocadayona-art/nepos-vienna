use crate::graphics::{
    color::{Color, PixelFormat},
    drawing::{self, Rect, TextAlign},
    font::BasicFont,
    surface::{RasterTarget, Surface},
    text::{draw_text, Font},
    GraphicsError,
};

use super::{
    composition::{self, WindowSurfaceView},
    explorer::{Explorer, ExplorerError, NoStorageSource},
    theme::Theme,
};

pub const MAX_WINDOWS: usize = 4;
pub const SURFACE_WIDTH: usize = 240;
pub const SURFACE_HEIGHT: usize = 136;
pub const TASKBAR_HEIGHT: usize = 34;
pub const TITLE_HEIGHT: i32 = 30;
const MIN_WIDTH: u32 = 170;
const MIN_HEIGHT: u32 = 110;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum AppId {
    Welcome = 1,
    Files = 2,
    Settings = 3,
    SystemInfo = 4,
    ThemeStudio = 5,
    PasswordVault = 6,
    Calculator = 7,
    Sudoku = 8,
    Vector = 9,
    Finance = 10,
    PeriodicTable = 11,
    HardwareDiagnostics = 12,
    GameCenter = 13,
    Terminal = 14,
    ServiceManager = 15,
    SystemLogs = 16,
    StorageStatus = 17,
}

impl AppId {
    pub const ALL: [Self; 17] = [
        Self::Welcome,
        Self::Files,
        Self::Settings,
        Self::SystemInfo,
        Self::ThemeStudio,
        Self::PasswordVault,
        Self::Calculator,
        Self::Sudoku,
        Self::Vector,
        Self::Finance,
        Self::PeriodicTable,
        Self::HardwareDiagnostics,
        Self::GameCenter,
        Self::Terminal,
        Self::ServiceManager,
        Self::SystemLogs,
        Self::StorageStatus,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Welcome => "NEPOS VIENNA",
            Self::Files => "MY COMPUTER",
            Self::Settings => "SYSTEM SETTINGS",
            Self::SystemInfo => "SYSTEM OVERVIEW",
            Self::ThemeStudio => "THEME STUDIO",
            Self::PasswordVault => "PASSWORD VAULT",
            Self::Calculator => "NEPOS CALCULATOR",
            Self::Sudoku => "NEPOS SUDOKU",
            Self::Vector => "NEPOS VECTOR",
            Self::Finance => "NEPOS FINANCE",
            Self::PeriodicTable => "PERIODIC TABLE",
            Self::HardwareDiagnostics => "HARDWARE DIAGNOSTICS",
            Self::GameCenter => "GAME CENTER",
            Self::Terminal => "NEPOS TERMINAL",
            Self::ServiceManager => "SERVICE MANAGER",
            Self::SystemLogs => "SYSTEM LOG VIEWER",
            Self::StorageStatus => "STORAGE STATUS",
        }
    }

    pub const fn application_id(self) -> u32 {
        self as u32
    }

    pub const fn application_name(self) -> &'static str {
        match self {
            Self::Welcome => "NepOS Welcome",
            Self::Files => "NepOS File Explorer",
            Self::Settings => "NepOS Settings",
            Self::SystemInfo => "NepOS System Information",
            Self::ThemeStudio => "NepOS Theme Studio",
            Self::PasswordVault => "NepOS Password Vault",
            Self::Calculator => "NepOS Calculator",
            Self::Sudoku => "NepOS Sudoku",
            Self::Vector => "NepOS Vector",
            Self::Finance => "NepOS Finance",
            Self::PeriodicTable => "NepOS Periodic Table",
            Self::HardwareDiagnostics => "NepOS Hardware Diagnostics",
            Self::GameCenter => "NepOS Game Center",
            Self::Terminal => "NepOS Terminal",
            Self::ServiceManager => "NepOS Service Manager",
            Self::SystemLogs => "NepOS System Log Viewer",
            Self::StorageStatus => "NepOS Storage Status",
        }
    }

    pub fn feedback_eligible(self) -> bool {
        Self::ALL.contains(&self)
    }

    pub const fn category(self) -> &'static str {
        match self {
            Self::Welcome => "ACCESSORIES",
            Self::Files => "FILES",
            Self::Settings => "SYSTEM",
            Self::SystemInfo => "SYSTEM",
            Self::ThemeStudio => "PERSONALIZATION",
            Self::PasswordVault => "SECURITY",
            Self::Calculator => "UTILITIES",
            Self::Sudoku => "GAMES",
            Self::Vector => "CREATIVE",
            Self::Finance => "BUSINESS",
            Self::PeriodicTable => "EDUCATION",
            Self::HardwareDiagnostics => "HARDWARE",
            Self::GameCenter => "GAMES",
            Self::Terminal => "DEVELOPMENT",
            Self::ServiceManager => "SYSTEM",
            Self::SystemLogs => "SYSTEM",
            Self::StorageStatus => "SYSTEM",
        }
    }

    pub const fn icon_asset(self) -> &'static str {
        match self {
            Self::Welcome => "assets/icons/nepos-browser.svg",
            Self::Files => "assets/icons/nepos-explorer.svg",
            Self::Settings => "assets/icons/nepos-settings.svg",
            Self::SystemInfo => "assets/icons/nepos-task-manager.svg",
            Self::ThemeStudio => "assets/icons/nepos-settings.svg",
            Self::PasswordVault => "assets/icons/nepos-security.svg",
            Self::Calculator => "assets/icons/nepos-calculator.svg",
            Self::Sudoku => "assets/icons/nepos-game.svg",
            Self::Vector => "assets/icons/nepos-image-editor.svg",
            Self::Finance => "assets/icons/nepos-sheet.svg",
            Self::PeriodicTable => "assets/icons/nepos-database.svg",
            Self::HardwareDiagnostics => "assets/icons/nepos-task-manager.svg",
            Self::GameCenter => "assets/icons/nepos-media-player.svg",
            Self::Terminal => "assets/icons/nepos-terminal.svg",
            Self::ServiceManager => "assets/icons/nepos-task-manager.svg",
            Self::SystemLogs => "assets/icons/nepos-task-manager.svg",
            Self::StorageStatus => "assets/icons/nepos-task-manager.svg",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowState {
    Normal,
    Minimized,
    Maximized,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowError {
    CapacityReached,
    InvalidGeometry,
    NotFound,
    Graphics(GraphicsError),
    Explorer(ExplorerError),
}

impl From<GraphicsError> for WindowError {
    fn from(error: GraphicsError) -> Self {
        Self::Graphics(error)
    }
}

impl From<ExplorerError> for WindowError {
    fn from(error: ExplorerError) -> Self {
        Self::Explorer(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub app: AppId,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub state: WindowState,
    pub focused: bool,
}

#[derive(Clone, Copy)]
struct Window {
    id: WindowId,
    app: AppId,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    restore: Rect,
    state: WindowState,
    minimized_from: Option<WindowState>,
}

impl Window {
    fn info(self, focused: bool) -> WindowInfo {
        WindowInfo {
            id: self.id,
            app: self.app,
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            state: self.state,
            focused,
        }
    }

    fn rect(self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }

    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x
            && y >= self.y
            && (x as i64) < self.x as i64 + self.width as i64
            && (y as i64) < self.y as i64 + self.height as i64
    }
}

pub struct WindowManager<'a> {
    windows: [Option<Window>; MAX_WINDOWS],
    stack: [usize; MAX_WINDOWS],
    stack_len: usize,
    next_id: u32,
    focused: Option<WindowId>,
    surface_bytes: &'a mut [u8],
    surface_pitch: usize,
    surface_size: usize,
    surface_width: usize,
    surface_height: usize,
    format: PixelFormat,
    screen_width: usize,
    screen_height: usize,
    drag: Option<(WindowId, i32, i32, i32, i32)>,
    resize: Option<(WindowId, i32, i32, u32, u32)>,
    pointer_position: (i32, i32),
    feedback_enabled: bool,
}

impl<'a> WindowManager<'a> {
    pub fn new(
        surface_bytes: &'a mut [u8],
        format: PixelFormat,
        screen_width: usize,
        screen_height: usize,
    ) -> Result<Self, WindowError> {
        let surface_pitch = SURFACE_WIDTH
            .checked_mul(format.bytes_per_pixel())
            .ok_or(WindowError::InvalidGeometry)?;
        let surface_size = surface_pitch
            .checked_mul(SURFACE_HEIGHT)
            .ok_or(WindowError::InvalidGeometry)?;
        if screen_width == 0
            || screen_height <= TASKBAR_HEIGHT
            || surface_bytes.len() < surface_size.saturating_mul(MAX_WINDOWS)
        {
            return Err(WindowError::InvalidGeometry);
        }
        Ok(Self {
            windows: [None; MAX_WINDOWS],
            stack: [0; MAX_WINDOWS],
            stack_len: 0,
            next_id: 1,
            focused: None,
            surface_bytes,
            surface_pitch,
            surface_size,
            surface_width: SURFACE_WIDTH,
            surface_height: SURFACE_HEIGHT,
            format,
            screen_width,
            screen_height,
            drag: None,
            resize: None,
            pointer_position: (0, 0),
            feedback_enabled: false,
        })
    }

    pub fn create_window(&mut self, app: AppId) -> Result<WindowId, WindowError> {
        self.create_window_with_font(app, &BasicFont)
    }

    pub fn create_window_with_font<F: Font>(
        &mut self,
        app: AppId,
        font: &F,
    ) -> Result<WindowId, WindowError> {
        let index = self
            .windows
            .iter()
            .position(Option::is_none)
            .ok_or(WindowError::CapacityReached)?;
        let id = WindowId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let width = 400.min(self.screen_width.max(1)) as u32;
        let height = 276.min(
            self.screen_height
                .saturating_sub(TASKBAR_HEIGHT + 20)
                .max(MIN_HEIGHT as usize),
        ) as u32;
        let stagger = index as i32 * 24;
        let max_x = self.screen_width.saturating_sub(width as usize) as i32;
        let max_y = self
            .screen_height
            .saturating_sub(TASKBAR_HEIGHT + height as usize) as i32;
        let rect = Rect::new(
            (72 + stagger).min(max_x),
            (48 + stagger).min(max_y),
            width,
            height,
        );
        self.paint_app_surface(index, app, font)?;
        self.windows[index] = Some(Window {
            id,
            app,
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
            restore: rect,
            state: WindowState::Normal,
            minimized_from: None,
        });
        self.stack[self.stack_len] = index;
        self.stack_len += 1;
        self.focused = Some(id);
        Ok(id)
    }

    pub fn destroy_window(&mut self, id: WindowId) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        self.windows[index] = None;
        self.stack.retain_prefix_remove(&mut self.stack_len, index);
        if self.focused == Some(id) {
            self.focused = self.topmost_id();
        }
        self.drag = None;
        self.resize = None;
        Ok(())
    }

    pub fn focus(&mut self, id: WindowId) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        if self.windows[index].is_some_and(|window| window.state == WindowState::Minimized) {
            self.restore(id)?;
        }
        self.stack.retain_prefix_remove(&mut self.stack_len, index);
        self.stack[self.stack_len] = index;
        self.stack_len += 1;
        self.focused = Some(id);
        Ok(())
    }

    pub fn minimize(&mut self, id: WindowId) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        let window = self.windows[index].as_mut().ok_or(WindowError::NotFound)?;
        if window.state != WindowState::Minimized {
            window.minimized_from = Some(window.state);
        }
        window.state = WindowState::Minimized;
        if self.focused == Some(id) {
            self.focused = self.topmost_id();
        }
        self.drag = None;
        self.resize = None;
        Ok(())
    }

    pub fn maximize(&mut self, id: WindowId) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        let window = self.windows[index].as_mut().ok_or(WindowError::NotFound)?;
        if window.state != WindowState::Maximized {
            window.restore = window.rect();
            window.x = 0;
            window.y = 0;
            window.width = self.screen_width as u32;
            window.height = self.screen_height.saturating_sub(TASKBAR_HEIGHT) as u32;
            window.state = WindowState::Maximized;
            window.minimized_from = None;
        }
        self.focus(id)
    }

    pub fn restore(&mut self, id: WindowId) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        let window = self.windows[index].as_mut().ok_or(WindowError::NotFound)?;
        if window.state == WindowState::Maximized {
            window.x = window.restore.x;
            window.y = window.restore.y;
            window.width = window.restore.width;
            window.height = window.restore.height;
            window.state = WindowState::Normal;
        } else if window.state == WindowState::Minimized {
            window.state = window.minimized_from.take().unwrap_or(WindowState::Normal);
        }
        self.focus(id)
    }

    pub fn move_window(&mut self, id: WindowId, x: i32, y: i32) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        let window = self.windows[index].as_mut().ok_or(WindowError::NotFound)?;
        if window.state != WindowState::Normal {
            return Err(WindowError::InvalidGeometry);
        }
        let max_x = self.screen_width.saturating_sub(window.width as usize) as i32;
        let max_y = self
            .screen_height
            .saturating_sub(TASKBAR_HEIGHT + window.height as usize) as i32;
        window.x = x.clamp(0, max_x.max(0));
        window.y = y.clamp(0, max_y.max(0));
        Ok(())
    }

    pub fn resize_window(
        &mut self,
        id: WindowId,
        width: u32,
        height: u32,
    ) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        let window = self.windows[index].as_mut().ok_or(WindowError::NotFound)?;
        if window.state != WindowState::Normal || width < MIN_WIDTH || height < MIN_HEIGHT {
            return Err(WindowError::InvalidGeometry);
        }
        window.width = width.min(
            self.screen_width
                .saturating_sub(window.x.max(0) as usize)
                .max(MIN_WIDTH as usize) as u32,
        );
        window.height = height.min(
            self.screen_height
                .saturating_sub(TASKBAR_HEIGHT + window.y.max(0) as usize)
                .max(MIN_HEIGHT as usize) as u32,
        );
        window.x = window
            .x
            .min(self.screen_width.saturating_sub(window.width as usize) as i32);
        window.y = window.y.min(
            self.screen_height
                .saturating_sub(TASKBAR_HEIGHT + window.height as usize) as i32,
        );
        Ok(())
    }

    pub fn focused(&self) -> Option<WindowId> {
        self.focused
    }

    pub fn set_pointer_position(&mut self, x: i32, y: i32) {
        self.pointer_position = (x, y);
    }

    pub fn set_feedback_enabled(&mut self, enabled: bool) {
        self.feedback_enabled = enabled;
    }

    pub fn set_settings_feedback_state(
        &mut self,
        id: WindowId,
        enabled: bool,
    ) -> Result<(), WindowError> {
        self.set_settings_feedback_state_with_font(id, enabled, &BasicFont)
    }

    pub fn set_settings_feedback_state_with_font<F: Font>(
        &mut self,
        id: WindowId,
        enabled: bool,
        font: &F,
    ) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        if !self.windows[index].is_some_and(|window| window.app == AppId::Settings) {
            return Err(WindowError::NotFound);
        }
        let start = index * self.surface_size;
        let mut surface = Surface::new(
            &mut self.surface_bytes[start..start + self.surface_size],
            self.surface_width,
            self.surface_height,
            self.surface_pitch,
            self.format,
        )?;
        drawing::draw_rounded_rect(
            &mut surface,
            Rect::new(148, 103, 78, 23),
            4,
            if enabled {
                Color::rgb(183, 226, 198)
            } else {
                Color::rgb(226, 226, 226)
            },
            true,
        )?;
        draw_text(
            &mut surface,
            font,
            if enabled { "ON" } else { "OFF" },
            187,
            111,
            Color::rgb(42, 59, 70),
            TextAlign::Center,
        )?;
        Ok(())
    }

    pub fn set_settings_persistence_state<F: Font>(
        &mut self,
        id: WindowId,
        font: &F,
        status: &str,
    ) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        if !self.windows[index].is_some_and(|window| window.app == AppId::Settings) {
            return Err(WindowError::NotFound);
        }
        let start = index * self.surface_size;
        let mut surface = Surface::new(
            &mut self.surface_bytes[start..start + self.surface_size],
            self.surface_width,
            self.surface_height,
            self.surface_pitch,
            self.format,
        )?;
        drawing::fill_rect(
            &mut surface,
            Rect::new(8, 86, 224, 12),
            Color::rgb(240, 246, 249),
        )?;
        draw_text(
            &mut surface,
            font,
            status,
            10,
            88,
            Color::rgb(42, 84, 105),
            TextAlign::Left,
        )?;
        Ok(())
    }

    pub fn set_settings_typography_state<F: Font>(
        &mut self,
        id: WindowId,
        font: &F,
        family: &str,
        scale: u16,
        weight: &str,
        feedback_enabled: bool,
    ) -> Result<(), WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        if !self.windows[index].is_some_and(|window| window.app == AppId::Settings) {
            return Err(WindowError::NotFound);
        }
        let start = index * self.surface_size;
        let mut surface = Surface::new(
            &mut self.surface_bytes[start..start + self.surface_size],
            self.surface_width,
            self.surface_height,
            self.surface_pitch,
            self.format,
        )?;
        paint_settings_surface(&mut surface, font, family, scale, weight)?;
        draw_settings_feedback_button(&mut surface, font, feedback_enabled)?;
        Ok(())
    }

    pub fn feedback_button_hit(&self, x: i32, y: i32) -> Option<WindowId> {
        if !self.feedback_enabled {
            return None;
        }
        let index = self.hit_index(x, y)?;
        let window = self.windows[index]?;
        if !window.app.feedback_eligible() {
            return None;
        }
        let left = window.x + window.width as i32 - 104;
        let top = window.y + 6;
        (x >= left && x < left + 22 && y >= top && y < top + 17).then_some(window.id)
    }

    pub const fn screen_width(&self) -> usize {
        self.screen_width
    }

    pub const fn screen_height(&self) -> usize {
        self.screen_height
    }

    pub fn window_info(&self, id: WindowId) -> Option<WindowInfo> {
        self.find_index(id)
            .and_then(|index| self.windows[index])
            .map(|window| window.info(self.focused == Some(id)))
    }

    pub fn windows(&self) -> impl Iterator<Item = WindowInfo> + '_ {
        self.windows
            .iter()
            .flatten()
            .copied()
            .map(|window| window.info(self.focused == Some(window.id)))
    }

    pub fn cycle_focus(&mut self) -> Option<WindowId> {
        let visible: [Option<WindowId>; MAX_WINDOWS] = core::array::from_fn(|position| {
            (position < self.stack_len)
                .then(|| self.windows[self.stack[position]])
                .flatten()
                .filter(|window| window.state != WindowState::Minimized)
                .map(|window| window.id)
        });
        let (ids, count): ([WindowId; MAX_WINDOWS], usize) = {
            let mut output = [WindowId(0); MAX_WINDOWS];
            let mut count = 0;
            for id in visible.into_iter().flatten() {
                output[count] = id;
                count += 1;
            }
            if count == 0 {
                return None;
            }
            (output, count)
        };
        let current = ids[..count]
            .iter()
            .position(|id| Some(*id) == self.focused)
            .unwrap_or(0);
        let next = ids[(current + 1) % count];
        let _ = self.focus(next);
        Some(next)
    }

    pub fn pointer_down(&mut self, x: i32, y: i32) -> Result<Option<WindowId>, WindowError> {
        let Some(index) = self.hit_index(x, y) else {
            return Ok(None);
        };
        let window = self.windows[index].ok_or(WindowError::NotFound)?;
        self.focus(window.id)?;
        let local_x = x - window.x;
        let local_y = y - window.y;
        let right = window.x + window.width as i32;
        let button_y = window.y + 5;
        if local_y < TITLE_HEIGHT {
            if self.feedback_button_hit(x, y).is_some() {
                return Ok(Some(window.id));
            }
            if x >= right - 25 && y <= button_y + 20 {
                self.destroy_window(window.id)?;
                return Ok(Some(window.id));
            }
            if x >= right - 50 && x < right - 25 && y <= button_y + 20 {
                if window.state == WindowState::Maximized {
                    self.restore(window.id)?;
                } else {
                    self.maximize(window.id)?;
                }
                return Ok(Some(window.id));
            }
            if x >= right - 75 && x < right - 50 && y <= button_y + 20 {
                self.minimize(window.id)?;
                return Ok(Some(window.id));
            }
            if window.state == WindowState::Normal {
                self.drag = Some((window.id, x, y, window.x, window.y));
            }
        } else if window.state == WindowState::Normal
            && local_x >= window.width as i32 - 14
            && local_y >= window.height as i32 - 14
        {
            self.resize = Some((window.id, x, y, window.width, window.height));
        }
        Ok(Some(window.id))
    }

    pub fn pointer_move(&mut self, x: i32, y: i32) -> Result<(), WindowError> {
        if let Some((id, start_x, start_y, origin_x, origin_y)) = self.drag {
            self.move_window(
                id,
                origin_x.saturating_add(x - start_x),
                origin_y.saturating_add(y - start_y),
            )?;
        }
        if let Some((id, start_x, start_y, width, height)) = self.resize {
            let new_width = (width as i64 + x as i64 - start_x as i64)
                .clamp(MIN_WIDTH as i64, self.screen_width as i64)
                as u32;
            let new_height = (height as i64 + y as i64 - start_y as i64).clamp(
                MIN_HEIGHT as i64,
                self.screen_height.saturating_sub(TASKBAR_HEIGHT) as i64,
            ) as u32;
            self.resize_window(id, new_width, new_height)?;
        }
        Ok(())
    }

    pub fn pointer_up(&mut self) {
        self.drag = None;
        self.resize = None;
    }

    pub fn render<T: RasterTarget>(
        &self,
        target: &mut T,
        theme: &Theme,
    ) -> Result<(), GraphicsError> {
        self.render_with_font(target, theme, &BasicFont)
    }

    pub fn render_with_font<T: RasterTarget, F: Font>(
        &self,
        target: &mut T,
        theme: &Theme,
        font: &F,
    ) -> Result<(), GraphicsError> {
        for position in 0..self.stack_len {
            let index = self.stack[position];
            let Some(window) = self.windows[index] else {
                continue;
            };
            if window.state == WindowState::Minimized {
                continue;
            }
            let active = self.focused == Some(window.id);
            render_window(
                target,
                window,
                active,
                theme,
                self.pointer_position,
                self.feedback_enabled,
                font,
                WindowSurfaceView {
                    pixels: &self.surface_bytes
                        [index * self.surface_size..(index + 1) * self.surface_size],
                    pitch: self.surface_pitch,
                    width: self.surface_width,
                    height: self.surface_height,
                    format: self.format,
                },
            )?;
        }
        Ok(())
    }

    pub fn refresh_app_surfaces<F: Font>(&mut self, font: &F) -> Result<(), WindowError> {
        for index in 0..MAX_WINDOWS {
            let Some(window) = self.windows[index] else {
                continue;
            };
            self.paint_app_surface(index, window.app, font)?;
        }
        Ok(())
    }

    pub fn surface_mut(&mut self, id: WindowId) -> Result<Surface<'_>, WindowError> {
        let index = self.find_index(id).ok_or(WindowError::NotFound)?;
        let start = index * self.surface_size;
        Surface::new(
            &mut self.surface_bytes[start..start + self.surface_size],
            self.surface_width,
            self.surface_height,
            self.surface_pitch,
            self.format,
        )
        .map_err(WindowError::from)
    }

    pub fn client_coordinates(
        &self,
        id: WindowId,
        x: i32,
        y: i32,
    ) -> Option<(usize, usize, usize, usize)> {
        let index = self.find_index(id)?;
        let window = self.windows[index]?;
        if window.state == WindowState::Minimized {
            return None;
        }
        let client_x = window.x + 8;
        let client_y = window.y + TITLE_HEIGHT + 5;
        let client_width = window.width.saturating_sub(16) as usize;
        let client_height = window.height.saturating_sub(TITLE_HEIGHT as u32 + 13) as usize;
        if x < client_x
            || y < client_y
            || (x as i64) >= client_x as i64 + client_width as i64
            || (y as i64) >= client_y as i64 + client_height as i64
        {
            return None;
        }
        Some((
            (x - client_x) as usize,
            (y - client_y) as usize,
            client_width,
            client_height,
        ))
    }

    fn paint_app_surface<F: Font>(
        &mut self,
        index: usize,
        app: AppId,
        font: &F,
    ) -> Result<(), WindowError> {
        let start = index * self.surface_size;
        let mut surface = Surface::new(
            &mut self.surface_bytes[start..start + self.surface_size],
            self.surface_width,
            self.surface_height,
            self.surface_pitch,
            self.format,
        )?;
        drawing::clear(&mut surface, Color::rgb(240, 246, 249))?;
        if app == AppId::Files {
            Explorer::new().render(&mut surface, &NoStorageSource, font)?;
            return Ok(());
        }
        if app == AppId::Terminal {
            drawing::clear(&mut surface, Color::rgb(20, 27, 35))?;
            draw_text(
                &mut surface,
                font,
                "BASH RUNTIME UNAVAILABLE",
                8,
                12,
                Color::rgb(255, 190, 115),
                TextAlign::Left,
            )?;
            draw_text(
                &mut surface,
                font,
                "OPEN TERMINAL FOR DETAILS",
                8,
                30,
                Color::WHITE,
                TextAlign::Left,
            )?;
            return Ok(());
        }
        if app == AppId::Settings {
            paint_settings_surface(&mut surface, font, "AUTO", 100, "REGULAR")?;
            draw_settings_feedback_button(&mut surface, font, self.feedback_enabled)?;
            return Ok(());
        }
        let (heading, lines): (&str, &[&str]) = match app {
            AppId::Welcome => (
                "WELCOME TO NEPOS",
                &["VIENNA DESKTOP", "A NEW SESSION IS READY."],
            ),
            AppId::Files => ("MY COMPUTER", &["NO VOLUMES MOUNTED"]),
            AppId::Settings => (
                "SYSTEM SETTINGS",
                &[
                    "DISPLAY",
                    "PERSONALIZATION",
                    "NETWORK SOUND STORAGE",
                    "CONTROL PANEL CATEGORY ICON",
                    "WINDOW FEEDBACK",
                ],
            ),
            AppId::SystemInfo => (
                "SYSTEM OVERVIEW",
                &[
                    "NEPOS VIENNA",
                    "SOFTWARE FRAMEBUFFER",
                    "HARDWARE STATUS IN TRAY",
                ],
            ),
            app => (app.title(), &[app.category()]),
        };
        draw_text(
            &mut surface,
            font,
            heading,
            12,
            12,
            Color::rgb(26, 94, 121),
            TextAlign::Left,
        )?;
        drawing::fill_rect(
            &mut surface,
            Rect::new(12, 27, (self.surface_width - 24) as u32, 1),
            Color::rgb(135, 186, 203),
        )?;
        for (row, line) in lines.iter().enumerate() {
            draw_text(
                &mut surface,
                font,
                line,
                12,
                42 + row as i32 * 17,
                Color::rgb(42, 59, 70),
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    fn find_index(&self, id: WindowId) -> Option<usize> {
        self.windows
            .iter()
            .position(|window| window.is_some_and(|window| window.id == id))
    }

    fn topmost_id(&self) -> Option<WindowId> {
        (0..self.stack_len).rev().find_map(|position| {
            self.windows[self.stack[position]]
                .filter(|window| window.state != WindowState::Minimized)
                .map(|window| window.id)
        })
    }

    fn hit_index(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.stack_len).rev().find_map(|position| {
            let index = self.stack[position];
            self.windows[index]
                .filter(|window| window.state != WindowState::Minimized && window.contains(x, y))
                .map(|_| index)
        })
    }
}

fn paint_settings_surface<F: Font>(
    surface: &mut Surface<'_>,
    font: &F,
    family: &str,
    scale: u16,
    weight: &str,
) -> Result<(), GraphicsError> {
    drawing::clear(surface, Color::rgb(240, 246, 249))?;
    draw_text(
        surface,
        font,
        "SYSTEM SETTINGS",
        12,
        12,
        Color::rgb(26, 94, 121),
        TextAlign::Left,
    )?;
    drawing::fill_rect(
        surface,
        Rect::new(12, 27, (SURFACE_WIDTH - 24) as u32, 1),
        Color::rgb(135, 186, 203),
    )?;
    for (label, value, y) in [
        ("FONT FAMILY", family, 40),
        ("TEXT SCALE", "", 58),
        ("FONT WEIGHT", weight, 76),
    ] {
        draw_text(
            surface,
            font,
            label,
            12,
            y,
            Color::rgb(42, 59, 70),
            TextAlign::Left,
        )?;
        let value = if label == "TEXT SCALE" {
            if scale == 100 {
                "100%"
            } else {
                match scale {
                    80 => "80%",
                    90 => "90%",
                    110 => "110%",
                    120 => "120%",
                    130 => "120%",
                    140 => "120%",
                    150 => "120%",
                    _ => "100%",
                }
            }
        } else {
            value
        };
        draw_text(
            surface,
            font,
            value,
            132,
            y,
            Color::rgb(42, 59, 70),
            TextAlign::Left,
        )?;
    }
    draw_text(
        surface,
        font,
        "PREVIEW: Aa 0123",
        12,
        94,
        Color::rgb(26, 94, 121),
        TextAlign::Left,
    )?;
    draw_text(
        surface,
        font,
        "RESTORE DEFAULTS",
        12,
        112,
        Color::rgb(42, 59, 70),
        TextAlign::Left,
    )?;
    draw_text(
        surface,
        font,
        "FEEDBACK",
        12,
        124,
        Color::rgb(42, 59, 70),
        TextAlign::Left,
    )
}

fn draw_settings_feedback_button<F: Font>(
    surface: &mut Surface<'_>,
    font: &F,
    enabled: bool,
) -> Result<(), GraphicsError> {
    drawing::draw_rounded_rect(
        surface,
        Rect::new(148, 103, 78, 23),
        4,
        if enabled {
            Color::rgb(183, 226, 198)
        } else {
            Color::rgb(226, 226, 226)
        },
        true,
    )?;
    draw_text(
        surface,
        font,
        if enabled { "ON" } else { "OFF" },
        187,
        111,
        Color::rgb(42, 59, 70),
        TextAlign::Center,
    )
}

trait StackRemove {
    fn retain_prefix_remove(&mut self, len: &mut usize, index: usize);
}

impl StackRemove for [usize; MAX_WINDOWS] {
    fn retain_prefix_remove(&mut self, len: &mut usize, index: usize) {
        let Some(position) = self[..*len].iter().position(|slot| *slot == index) else {
            return;
        };
        for cursor in position..(*len - 1) {
            self[cursor] = self[cursor + 1];
        }
        *len -= 1;
    }
}

fn render_window<T: RasterTarget>(
    target: &mut T,
    window: Window,
    active: bool,
    theme: &Theme,
    pointer_position: (i32, i32),
    feedback_enabled: bool,
    font: &impl Font,
    surface: WindowSurfaceView<'_>,
) -> Result<(), GraphicsError> {
    let rect = window.rect();
    drawing::draw_shadow(target, rect, 9, theme.shadow)?;
    drawing::draw_rounded_rect(target, rect, 8, theme.border, true)?;
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    drawing::draw_rounded_rect(target, inner, 7, theme.window_body, true)?;
    let title_rect = Rect::new(
        rect.x + 2,
        rect.y + 2,
        rect.width.saturating_sub(4),
        (TITLE_HEIGHT - 2) as u32,
    );
    drawing::draw_rounded_rect(
        target,
        title_rect,
        6,
        if active {
            theme.active_title
        } else {
            theme.inactive_title
        },
        true,
    )?;
    drawing::fill_rect(
        target,
        Rect::new(title_rect.x, title_rect.y + 12, title_rect.width, 13),
        if active {
            theme.active_title
        } else {
            theme.inactive_title
        },
    )?;
    draw_text(
        target,
        font,
        window.app.title(),
        rect.x + 12,
        rect.y + 11,
        Color::WHITE,
        TextAlign::Left,
    )?;
    if feedback_enabled && window.app.feedback_eligible() {
        render_feedback_button(
            target,
            rect.x + rect.width as i32 - 104,
            rect.y + 6,
            theme,
            pointer_position,
            font,
        )?;
    }
    draw_caption_button(
        target,
        rect.x + rect.width as i32 - 78,
        rect.y + 6,
        "-",
        theme,
        false,
        font,
    )?;
    draw_caption_button(
        target,
        rect.x + rect.width as i32 - 52,
        rect.y + 6,
        "O",
        theme,
        false,
        font,
    )?;
    draw_caption_button(
        target,
        rect.x + rect.width as i32 - 26,
        rect.y + 6,
        "X",
        theme,
        true,
        font,
    )?;

    let client = Rect::new(
        rect.x + 8,
        rect.y + TITLE_HEIGHT + 5,
        rect.width.saturating_sub(16),
        rect.height.saturating_sub(TITLE_HEIGHT as u32 + 13),
    );
    composition::composite_window_surface(target, client, surface)?;
    let grip_x = rect.x + rect.width as i32 - 9;
    let grip_y = rect.y + rect.height as i32 - 9;
    for step in 0..3 {
        drawing::draw_line(
            target,
            grip_x + step * 3,
            grip_y + 8,
            grip_x + 8,
            grip_y + step * 3,
            Color::rgba(90, 128, 145, 190),
        )?;
    }
    Ok(())
}

fn render_feedback_button<T: RasterTarget>(
    target: &mut T,
    x: i32,
    y: i32,
    theme: &Theme,
    pointer: (i32, i32),
    font: &impl Font,
) -> Result<(), GraphicsError> {
    drawing::draw_rounded_rect(
        target,
        Rect::new(x, y, 22, 17),
        3,
        Color::rgba(225, 243, 250, 155),
        true,
    )?;
    drawing::draw_rounded_rect(
        target,
        Rect::new(x + 6, y + 4, 10, 7),
        2,
        Color::rgba(45, 93, 119, 230),
        false,
    )?;
    drawing::draw_line(
        target,
        x + 8,
        y + 11,
        x + 6,
        y + 13,
        Color::rgba(45, 93, 119, 230),
    )?;
    drawing::draw_line(
        target,
        x + 6,
        y + 13,
        x + 11,
        y + 11,
        Color::rgba(45, 93, 119, 230),
    )?;
    if pointer.0 >= x && pointer.0 < x + 22 && pointer.1 >= y && pointer.1 < y + 17 {
        let tooltip = Rect::new(x - 70, y + 21, 88, 18);
        drawing::draw_shadow(target, tooltip, 3, theme.shadow)?;
        drawing::draw_rounded_rect(target, tooltip, 3, Color::rgb(245, 249, 251), true)?;
        draw_text(
            target,
            font,
            "SEND FEEDBACK",
            tooltip.x + 5,
            tooltip.y + 5,
            theme.text,
            TextAlign::Left,
        )?;
    }
    Ok(())
}

fn draw_caption_button<T: RasterTarget>(
    target: &mut T,
    x: i32,
    y: i32,
    label: &str,
    theme: &Theme,
    close: bool,
    font: &impl Font,
) -> Result<(), GraphicsError> {
    drawing::draw_rounded_rect(
        target,
        Rect::new(x, y, 22, 17),
        3,
        if close {
            Color::rgba(179, 73, 69, 220)
        } else {
            Color::rgba(210, 235, 245, 160)
        },
        true,
    )?;
    draw_text(
        target,
        font,
        label,
        x + 11,
        y + 5,
        if close { Color::WHITE } else { theme.text },
        TextAlign::Center,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::color::PixelFormat;

    fn manager<'a>(bytes: &'a mut [u8]) -> WindowManager<'a> {
        WindowManager::new(
            bytes,
            PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap(),
            800,
            600,
        )
        .unwrap()
    }

    fn backing() -> Vec<u8> {
        vec![0; MAX_WINDOWS * SURFACE_WIDTH * SURFACE_HEIGHT * 4]
    }

    #[test]
    fn creates_multiple_windows_and_moves_focus_to_the_top() {
        let mut backing = backing();
        let mut wm = manager(&mut backing);
        let first = wm.create_window(AppId::Welcome).unwrap();
        let second = wm.create_window(AppId::Files).unwrap();
        assert_eq!(wm.focused(), Some(second));
        wm.focus(first).unwrap();
        assert_eq!(wm.focused(), Some(first));
        assert_eq!(wm.windows().count(), 2);
        assert_eq!(wm.window_info(first).unwrap().app, AppId::Welcome);
    }

    #[test]
    fn feedback_title_control_is_hidden_until_enabled_and_hits_only_native_windows() {
        let mut backing = backing();
        let mut wm = manager(&mut backing);
        let id = wm.create_window(AppId::Settings).unwrap();
        let window = wm.window_info(id).unwrap();
        let button_x = window.x + window.width as i32 - 103;
        let button_y = window.y + 7;
        assert_eq!(wm.feedback_button_hit(button_x, button_y), None);
        wm.set_feedback_enabled(true);
        assert_eq!(wm.feedback_button_hit(button_x, button_y), Some(id));
        assert_eq!(wm.feedback_button_hit(button_x - 2, button_y), None);
        wm.set_feedback_enabled(false);
        assert_eq!(wm.feedback_button_hit(button_x, button_y), None);
        assert!(AppId::ALL.iter().all(|app| app.feedback_eligible()));
    }

    #[test]
    fn clamps_movement_resizes_and_restores_maximized_geometry() {
        let mut backing = backing();
        let mut wm = manager(&mut backing);
        let id = wm.create_window(AppId::Welcome).unwrap();
        wm.move_window(id, 900, 900).unwrap();
        assert_eq!(wm.window_info(id).unwrap().x, 400);
        assert_eq!(wm.window_info(id).unwrap().y, 290);
        wm.resize_window(id, 100, 100).unwrap_err();
        wm.resize_window(id, 220, 180).unwrap();
        let before = wm.window_info(id).unwrap();
        wm.maximize(id).unwrap();
        assert_eq!(wm.window_info(id).unwrap().state, WindowState::Maximized);
        wm.restore(id).unwrap();
        let after = wm.window_info(id).unwrap();
        assert_eq!(
            (after.x, after.y, after.width, after.height),
            (before.x, before.y, before.width, before.height)
        );
    }

    #[test]
    fn minimizing_a_maximized_window_restores_its_maximized_state() {
        let mut backing = backing();
        let mut wm = manager(&mut backing);
        let id = wm.create_window(AppId::Welcome).unwrap();
        wm.maximize(id).unwrap();
        wm.minimize(id).unwrap();
        wm.restore(id).unwrap();
        let window = wm.window_info(id).unwrap();
        assert_eq!(window.state, WindowState::Maximized);
        assert_eq!(
            (window.x, window.y, window.width, window.height),
            (0, 0, 800, 566)
        );
    }

    #[test]
    fn destroys_windows_and_reuses_surface_slots() {
        let mut backing = backing();
        let mut wm = manager(&mut backing);
        let id = wm.create_window(AppId::Welcome).unwrap();
        wm.destroy_window(id).unwrap();
        assert_eq!(wm.windows().count(), 0);
        let settings_id = wm.create_window(AppId::Settings).unwrap();
        wm.destroy_window(settings_id).unwrap();
    }

    #[test]
    fn window_surfaces_are_independent_and_writable() {
        let mut backing = backing();
        let mut wm = manager(&mut backing);
        let first = wm.create_window(AppId::Welcome).unwrap();
        let second = wm.create_window(AppId::Files).unwrap();
        wm.surface_mut(first)
            .unwrap()
            .write_pixel(0, 0, Color::rgb(250, 1, 2))
            .unwrap();
        assert_eq!(
            wm.surface_mut(first).unwrap().read_pixel(0, 0),
            Ok(Color::rgb(250, 1, 2))
        );
        assert_ne!(
            wm.surface_mut(second).unwrap().read_pixel(0, 0),
            Ok(Color::rgb(250, 1, 2))
        );
    }

    #[test]
    fn compositor_presents_each_window_surface_inside_its_client_area() {
        let mut backing = backing();
        let mut wm = manager(&mut backing);
        let id = wm.create_window(AppId::Welcome).unwrap();
        drawing::clear(&mut wm.surface_mut(id).unwrap(), Color::rgb(215, 30, 45)).unwrap();
        let mut screen_bytes = vec![0; 800 * 600 * 4];
        let mut screen = Surface::new(
            &mut screen_bytes,
            800,
            600,
            800 * 4,
            PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap(),
        )
        .unwrap();
        wm.render(&mut screen, &Theme::default()).unwrap();
        let window = wm.window_info(id).unwrap();
        assert_eq!(
            screen.read_pixel(window.x as usize + 10, window.y as usize + 40),
            Ok(Color::rgb(215, 30, 45))
        );
    }
}
