use crate::cursor::CursorManager;
use crate::desktop::wallpaper::WallpaperManager;
use crate::devices::InputEvent;
use crate::graphics::{
    color::{Color, PixelFormat},
    drawing::{self, Rect, TextAlign},
    font_manager::{FontFamily, FontManager, FontWeight},
    surface::RasterTarget,
    text::draw_text,
    GraphicsError,
};
use crate::services::{ServiceId, ServiceStatus, MAX_SERVICES};
use crate::settings::{SettingEntry, SettingKey, SettingScope, SettingValue, SettingsManager};
use crate::storage::{BlockDeviceStatus, RegisteredBlockDevice};
use crate::{
    build_info::{BuildChannel, BuildMetadata},
    feedback::{FeedbackApplication, FeedbackContext},
    services::{LogLevel, LogRecord, LogStore},
};

use super::{
    explorer::{Explorer, NoStorageSource},
    feedback::{DesktopFeedbackCenter, FeedbackAction, FeedbackDialog},
    icons::IconManager,
    input,
    start_menu::StartMenu,
    taskbar::{NotificationArea, Taskbar, TaskbarAction},
    terminal::TerminalSession,
    theme::{Theme, Wallpaper},
    window::{
        AppId, WindowId, WindowManager, MAX_WINDOWS, SURFACE_HEIGHT, SURFACE_WIDTH, TASKBAR_HEIGHT,
    },
    DesktopError,
};

pub struct DesktopShell<'a> {
    windows: WindowManager<'a>,
    explorer: Explorer,
    theme: Theme,
    wallpaper: Wallpaper,
    icons: IconManager,
    start_menu: StartMenu,
    notifications: NotificationArea,
    pointer_x: i32,
    pointer_y: i32,
    previous_buttons: u8,
    alt_down: bool,
    last_icon_click: Option<usize>,
    context_open: bool,
    context_x: i32,
    context_y: i32,
    shutdown_menu_open: bool,
    settings: SettingsManager<64>,
    fonts: FontManager<'static>,
    wallpaper_manager: WallpaperManager<32>,
    cursor: CursorManager,
    feedback_center: DesktopFeedbackCenter,
    feedback_dialog: FeedbackDialog,
    system_log: LogStore<64>,
    terminal: TerminalSession,
    service_statuses: [Option<ServiceStatus>; MAX_SERVICES],
    service_selected: Option<usize>,
    pending_service_action: Option<(ServiceId, &'static str)>,
    service_action_status: &'static str,
    persistent_logs: [Option<LogRecord>; crate::services::MAX_PERSISTED_LOGS],
    storage_devices: [Option<RegisteredBlockDevice>; 8],
    persistent_volume: Option<u64>,
    recovery_status: Option<(u64, bool)>,
    persistence_available: bool,
    persistence_writable: bool,
    settings_save_status: &'static str,
}

impl<'a> DesktopShell<'a> {
    pub fn new(
        surfaces: &'a mut [u8],
        format: PixelFormat,
        width: usize,
        height: usize,
    ) -> Result<Self, DesktopError> {
        let fonts = FontManager::new(crate::desktop::theme::ThemeKind::Aero);
        let mut windows = WindowManager::new(surfaces, format, width, height)?;
        windows.create_window_with_font(AppId::Welcome, &fonts)?;
        windows.create_window_with_font(AppId::SystemInfo, &fonts)?;
        let pointer_x = (width / 2) as i32;
        let pointer_y = height.saturating_sub(TASKBAR_HEIGHT + 48) as i32;
        windows.set_pointer_position(pointer_x, pointer_y);
        let settings = SettingsManager::new();
        let feedback_enabled = settings
            .get(SettingScope::User, SettingKey::FeedbackEnabled)
            .and_then(|value| match value {
                SettingValue::Boolean(enabled) => Some(enabled),
                _ => None,
            })
            .unwrap_or(BuildMetadata::current().channel == BuildChannel::Beta);
        let feedback_center = DesktopFeedbackCenter::new(feedback_enabled);
        windows.set_feedback_enabled(feedback_enabled);
        let mut system_log = LogStore::new();
        system_log.append(None, LogLevel::Info, "desktop", "desktop session started")?;
        Ok(Self {
            windows,
            explorer: Explorer::new(),
            theme: Theme::nepos_vienna_aero(),
            wallpaper: Wallpaper::Vienna,
            icons: IconManager::new(),
            start_menu: StartMenu::new(),
            notifications: NotificationArea::unavailable(),
            pointer_x,
            pointer_y,
            previous_buttons: 0,
            alt_down: false,
            last_icon_click: None,
            context_open: false,
            context_x: 0,
            context_y: 0,
            shutdown_menu_open: false,
            settings,
            fonts,
            wallpaper_manager: WallpaperManager::new(),
            cursor: CursorManager::new(),
            feedback_center,
            feedback_dialog: FeedbackDialog::new(),
            system_log,
            terminal: TerminalSession::new(),
            service_statuses: [None; MAX_SERVICES],
            service_selected: None,
            pending_service_action: None,
            service_action_status: "NO SERVICE OPERATION",
            persistent_logs: [None; crate::services::MAX_PERSISTED_LOGS],
            storage_devices: [None; 8],
            persistent_volume: None,
            recovery_status: None,
            persistence_available: false,
            persistence_writable: false,
            settings_save_status: "PERSISTENCE UNAVAILABLE",
        })
    }

    pub fn window_manager(&self) -> &WindowManager<'a> {
        &self.windows
    }

    pub fn window_manager_mut(&mut self) -> &mut WindowManager<'a> {
        &mut self.windows
    }

    pub fn set_notifications(&mut self, notifications: NotificationArea) {
        self.notifications = notifications;
    }

    pub fn set_theme(&mut self, theme: Theme) -> Result<(), DesktopError> {
        self.theme = theme;
        self.fonts.set_theme(self.theme.kind);
        self.apply_font_settings();
        self.refresh_font_rendering()
    }

    pub fn settings(&self) -> &SettingsManager<64> {
        &self.settings
    }

    pub fn settings_mut(&mut self) -> &mut SettingsManager<64> {
        &mut self.settings
    }

    pub fn restore_persistent_settings(
        &mut self,
        entries: &[Option<SettingEntry>; 4],
        persistence_available: bool,
    ) -> Result<(), DesktopError> {
        self.settings
            .set_persistence_available(persistence_available);
        for entry in entries.iter().flatten() {
            if entry.scope == SettingScope::User {
                self.settings.set_user_preference(entry.key, entry.value)?;
            }
        }
        self.settings_save_status = if persistence_available {
            "READY - SAVES ON CHANGE"
        } else {
            "PERSISTENCE UNAVAILABLE"
        };
        self.apply_settings_theme()
    }

    pub fn persistent_desktop_settings(&self) -> [Option<SettingEntry>; 4] {
        let keys = [
            SettingKey::FontFamily,
            SettingKey::TextScale,
            SettingKey::FontWeight,
            SettingKey::FeedbackEnabled,
        ];
        core::array::from_fn(|index| {
            self.settings
                .entries()
                .find(|entry| entry.scope == SettingScope::User && entry.key == keys[index])
        })
    }

    pub fn set_settings_save_result(&mut self, success: bool) -> Result<(), DesktopError> {
        self.settings_save_status = if success {
            "SAVED TO SYSTEM VOLUME"
        } else {
            "SAVE FAILED - CHECK STORAGE"
        };
        self.refresh_settings_window()
    }

    pub fn set_persistent_diagnostics(
        &mut self,
        logs: [Option<LogRecord>; crate::services::MAX_PERSISTED_LOGS],
        devices: [Option<RegisteredBlockDevice>; 8],
        persistence_available: bool,
        persistence_writable: bool,
        volume_partition_lba: Option<u64>,
        recovery_status: Option<(u64, bool)>,
    ) {
        self.persistent_logs = logs;
        self.storage_devices = devices;
        self.persistence_available = persistence_available;
        self.persistence_writable = persistence_writable;
        self.persistent_volume = volume_partition_lba;
        self.recovery_status = recovery_status;
    }

    pub fn set_feedback_enabled(&mut self, enabled: bool) -> Result<(), DesktopError> {
        self.settings
            .set_user_preference(SettingKey::FeedbackEnabled, SettingValue::Boolean(enabled))?;
        self.feedback_center.set_enabled(enabled);
        self.windows.set_feedback_enabled(enabled);
        if !enabled {
            self.feedback_dialog.close();
        }
        let settings_window = self
            .windows
            .windows()
            .find(|window| window.app == AppId::Settings)
            .map(|window| window.id);
        if let Some(id) = settings_window {
            self.windows
                .set_settings_feedback_state_with_font(id, enabled, &self.fonts)?;
        }
        Ok(())
    }

    pub fn feedback_center(&self) -> &DesktopFeedbackCenter {
        &self.feedback_center
    }

    pub fn feedback_exported_text(&self) -> Option<&str> {
        self.feedback_dialog.exported_text()
    }

    pub fn record_system_event(
        &mut self,
        level: LogLevel,
        source: &str,
        message: &str,
    ) -> Result<u64, DesktopError> {
        Ok(self.system_log.append(None, level, source, message)?)
    }

    pub fn system_events(&self) -> impl Iterator<Item = LogRecord> + '_ {
        self.system_log.records()
    }

    pub fn set_service_statuses(&mut self, statuses: [Option<ServiceStatus>; MAX_SERVICES]) {
        self.service_statuses = statuses;
    }

    pub fn take_service_action(&mut self) -> Option<(ServiceId, &'static str)> {
        self.pending_service_action.take()
    }

    pub const fn service_action_status(&self) -> &'static str {
        self.service_action_status
    }

    pub fn set_service_action_result(
        &mut self,
        action: &'static str,
        result: Result<(), crate::services::ServiceError>,
    ) -> Result<(), DesktopError> {
        self.service_action_status = match (action, result) {
            (_, Err(crate::services::ServiceError::CriticalServiceProtected)) => {
                "OPERATION BLOCKED: CRITICAL SERVICE"
            }
            (_, Err(crate::services::ServiceError::DependencyFailed)) => {
                "OPERATION FAILED: DEPENDENCY"
            }
            (_, Err(_)) => "OPERATION FAILED",
            ("start", Ok(())) => "SERVICE STARTED",
            ("stop", Ok(())) => "SERVICE STOPPED",
            ("restart", Ok(())) => "SERVICE RESTARTED",
            ("refresh", Ok(())) => "STATUS REFRESHED",
            ("startup", Ok(())) => "STARTUP POLICY SAVED",
            (_, Ok(())) => "OPERATION COMPLETED",
        };
        let manager_window = {
            self.windows
                .windows()
                .find(|window| window.app == AppId::ServiceManager)
                .map(|window| window.id)
        };
        if let Some(id) = manager_window {
            self.render_service_manager_surface(id)?;
        }
        Ok(())
    }

    pub fn export_diagnostics<W: core::fmt::Write>(&self, output: &mut W) -> core::fmt::Result {
        let build = BuildMetadata::current();
        writeln!(
            output,
            "NepOS Vienna session diagnostics; version {}; build {}",
            build.version, build.build_number
        )?;
        for event in self.system_events() {
            writeln!(
                output,
                "{} {:?} [{}] {}",
                event.sequence,
                event.level,
                event.source.as_str(),
                event.message.as_str()
            )?;
        }
        Ok(())
    }

    pub fn wallpaper_manager(&self) -> &WallpaperManager<32> {
        &self.wallpaper_manager
    }

    pub fn cursor(&self) -> &CursorManager {
        &self.cursor
    }

    pub fn cursor_mut(&mut self) -> &mut CursorManager {
        &mut self.cursor
    }

    pub fn apply_settings_theme(&mut self) -> Result<(), DesktopError> {
        self.theme = match self.settings.theme() {
            crate::desktop::theme::ThemeKind::Aero => Theme::nepos_vienna_aero(),
            crate::desktop::theme::ThemeKind::Basic => Theme::basic(),
            crate::desktop::theme::ThemeKind::Classic => Theme::classic(),
        };
        self.wallpaper = self.settings.wallpaper();
        self.fonts.set_theme(self.theme.kind);
        self.apply_font_settings();
        self.refresh_font_rendering()
    }

    fn apply_font_settings(&self) {
        let family = match self
            .settings
            .get(SettingScope::User, SettingKey::FontFamily)
        {
            Some(SettingValue::Unsigned(1)) => Some(FontFamily::Inter),
            Some(SettingValue::Unsigned(2)) => Some(FontFamily::OpenSans),
            _ => None,
        };
        let weight = self
            .settings
            .get(SettingScope::User, SettingKey::FontWeight)
            .and_then(|value| match value {
                SettingValue::Unsigned(value) => FontWeight::from_value(value),
                _ => None,
            })
            .unwrap_or(FontWeight::Regular);
        let scale = self
            .settings
            .get(SettingScope::User, SettingKey::TextScale)
            .and_then(|value| match value {
                SettingValue::Unsigned(value) => Some(value),
                _ => None,
            })
            .unwrap_or(100)
            .clamp(80, 120);
        self.fonts.set_family_override(family);
        self.fonts.set_weight(weight);
        self.fonts.set_text_scale(scale as u16);
    }

    fn refresh_settings_window(&mut self) -> Result<(), DesktopError> {
        let Some(id) = self
            .windows
            .windows()
            .find(|window| window.app == AppId::Settings)
            .map(|window| window.id)
        else {
            return Ok(());
        };
        let family = self.fonts.primary_family().display_name();
        let weight = match self.fonts.weight() {
            FontWeight::Regular => "REGULAR",
            FontWeight::Medium => "MEDIUM",
            FontWeight::SemiBold => "SEMIBOLD",
            FontWeight::Bold => "BOLD",
        };
        self.windows.set_settings_typography_state(
            id,
            &self.fonts,
            family,
            self.fonts.text_scale_percent(),
            weight,
            self.feedback_center.enabled(),
        )?;
        self.windows
            .set_settings_persistence_state(id, &self.fonts, self.settings_save_status)?;
        Ok(())
    }

    fn refresh_font_rendering(&mut self) -> Result<(), DesktopError> {
        self.windows.refresh_app_surfaces(&self.fonts)?;
        let mut open_windows = [None; MAX_WINDOWS];
        for (index, window) in self.windows.windows().take(MAX_WINDOWS).enumerate() {
            open_windows[index] = Some((window.id, window.app));
        }
        for (id, app) in open_windows.into_iter().flatten() {
            match app {
                AppId::Files => self.render_explorer_surface(id)?,
                AppId::Terminal => self.render_terminal_surface(id)?,
                AppId::ServiceManager => self.render_service_manager_surface(id)?,
                AppId::SystemLogs => self.render_system_logs_surface(id)?,
                AppId::StorageStatus => self.render_storage_status_surface(id)?,
                _ => {}
            }
        }
        self.refresh_settings_window()
    }

    pub fn set_wallpaper(&mut self, wallpaper: Wallpaper) {
        self.wallpaper = wallpaper;
    }

    pub fn process_event(&mut self, event: InputEvent) -> Result<bool, DesktopError> {
        match event {
            InputEvent::Pointer {
                delta_x,
                delta_y,
                buttons,
            } => {
                self.process_pointer(delta_x, delta_y, buttons)?;
            }
            InputEvent::Key { code, pressed } => self.process_key(code, pressed)?,
        }
        Ok(true)
    }

    pub fn render<T: RasterTarget>(
        &mut self,
        target: &mut T,
        clock: &str,
        date: &str,
    ) -> Result<(), GraphicsError> {
        draw_wallpaper(target, &self.theme, self.wallpaper)?;
        self.icons.render(
            target,
            &self.theme,
            (self.pointer_x, self.pointer_y),
            &self.fonts,
        )?;
        super::watermark::BetaWatermark::render(
            target,
            crate::build_info::BuildMetadata::current(),
            TASKBAR_HEIGHT,
            &self.fonts,
        )?;
        self.windows
            .render_with_font(target, &self.theme, &self.fonts)?;
        Taskbar::render(
            target,
            &self.theme,
            self.windows.windows(),
            &self.notifications,
            clock,
            date,
            &self.fonts,
        )?;
        self.start_menu.render(target, &self.theme, &self.fonts)?;
        if self.context_open {
            self.render_context_menu(target)?;
        }
        if self.shutdown_menu_open {
            self.render_shutdown_menu(target)?;
        }
        if self.feedback_dialog.is_open() {
            self.feedback_dialog
                .render(target, &self.theme, &self.feedback_center, &self.fonts)?;
        }
        self.cursor.render(target)
    }

    fn process_pointer(
        &mut self,
        delta_x: i16,
        delta_y: i16,
        buttons: u8,
    ) -> Result<(), DesktopError> {
        let old_x = self.pointer_x;
        let old_y = self.pointer_y;
        let screen_width = self.windows_screen_width();
        let screen_height = self.windows_screen_height();
        self.pointer_x = self
            .pointer_x
            .saturating_add(delta_x as i32)
            .clamp(0, screen_width.saturating_sub(1) as i32);
        self.pointer_y = self
            .pointer_y
            .saturating_sub(delta_y as i32)
            .clamp(0, screen_height.saturating_sub(1) as i32);
        self.cursor.move_to(self.pointer_x, self.pointer_y);
        self.windows
            .set_pointer_position(self.pointer_x, self.pointer_y);
        let left_was_down = self.previous_buttons & 1 != 0;
        let left_is_down = buttons & 1 != 0;
        let right_was_down = self.previous_buttons & 2 != 0;
        let right_is_down = buttons & 2 != 0;
        let moved_x = self.pointer_x - old_x;
        let moved_y = self.pointer_y - old_y;

        if left_is_down && !left_was_down {
            self.left_click()?;
        } else if left_is_down {
            if self.icons_dragging() {
                self.icons.move_selected(
                    moved_x,
                    moved_y,
                    screen_width,
                    screen_height.saturating_sub(TASKBAR_HEIGHT),
                );
            } else {
                self.windows.pointer_move(self.pointer_x, self.pointer_y)?;
            }
        }
        if left_was_down && !left_is_down {
            self.windows.pointer_up();
            self.icons.release();
        }
        if right_is_down && !right_was_down {
            self.right_click();
        }
        self.previous_buttons = buttons;
        Ok(())
    }

    fn process_key(&mut self, code: u16, pressed: bool) -> Result<(), DesktopError> {
        if self.feedback_dialog.is_open() {
            if pressed {
                let action = self.feedback_dialog.handle_key(code);
                self.handle_feedback_action(action);
            }
            return Ok(());
        }
        if code == input::KEY_LEFT_ALT || code == input::KEY_RIGHT_ALT {
            self.alt_down = pressed;
            return Ok(());
        }
        if !pressed {
            return Ok(());
        }
        if code == input::KEY_LEFT_SUPER || code == input::KEY_RIGHT_SUPER {
            self.start_menu.toggle();
            self.context_open = false;
            return Ok(());
        }
        if self.alt_down && code == input::KEY_TAB {
            self.windows.cycle_focus();
            return Ok(());
        }
        if self.alt_down && code == input::KEY_F4 {
            if let Some(id) = self.windows.focused() {
                self.windows.destroy_window(id)?;
            }
            return Ok(());
        }
        if !self.start_menu.open {
            if let Some(id) = self.focused_terminal_window() {
                if self.terminal.handle_key(code) {
                    self.render_terminal_surface(id)?;
                    return Ok(());
                }
            }
            if let Some(id) = self.focused_explorer_window() {
                if self.explorer.handle_key(code, pressed) {
                    self.render_explorer_surface(id)?;
                    return Ok(());
                }
            }
        }
        if code == input::KEY_ESCAPE {
            self.start_menu.close();
            self.context_open = false;
            self.shutdown_menu_open = false;
            return Ok(());
        }
        if !self.start_menu.open {
            return Ok(());
        }
        match code {
            input::KEY_BACKSPACE => self.start_menu.backspace(),
            input::KEY_ENTER => {
                if let Some(app) = self.start_menu.first_match() {
                    self.launch_app(app)?;
                    self.start_menu.close();
                }
            }
            0x20..=0x7e => self.start_menu.push_character(code as u8),
            _ => {}
        }
        Ok(())
    }

    fn left_click(&mut self) -> Result<(), DesktopError> {
        let (x, y) = (self.pointer_x, self.pointer_y);
        if self.feedback_dialog.is_open() {
            let action = self.feedback_dialog.pointer_down(
                x,
                y,
                self.windows_screen_width(),
                self.windows_screen_height(),
                &self.feedback_center,
            );
            self.handle_feedback_action(action);
            return Ok(());
        }
        if self.context_open {
            if x >= self.context_x
                && x < self.context_x + 162
                && y >= self.context_y
                && y < self.context_y + 110
            {
                if y < self.context_y + 38 {
                    self.context_open = false;
                } else if y < self.context_y + 74 {
                    self.context_open = false;
                    self.launch_app(AppId::Settings)?;
                } else {
                    self.wallpaper = self.wallpaper.next();
                    self.context_open = false;
                }
                return Ok(());
            }
            self.context_open = false;
        }
        if self.shutdown_menu_open {
            self.shutdown_menu_open = false;
            return Ok(());
        }
        if self.start_menu.open {
            if let Some(app) = self.start_menu.app_at(x, y, self.windows_screen_height()) {
                self.launch_app(app)?;
                self.start_menu.close();
                return Ok(());
            }
            let menu_top = self.windows_screen_height() as i32 - 326 - TASKBAR_HEIGHT as i32;
            if y >= menu_top + 298 {
                if x < 166 {
                    self.launch_app(AppId::Settings)?;
                } else {
                    self.shutdown_menu_open = true;
                }
                self.start_menu.close();
                return Ok(());
            }
            self.start_menu.close();
        }
        if let Some(action) = Taskbar::hit_test(
            x,
            y,
            self.windows_screen_width(),
            self.windows_screen_height(),
            self.windows.windows(),
        ) {
            match action {
                TaskbarAction::Start => {
                    self.start_menu.toggle();
                    self.context_open = false;
                }
                TaskbarAction::Pinned(app) => {
                    self.launch_app(app)?;
                }
                TaskbarAction::Window(id) => {
                    if self
                        .windows
                        .window_info(id)
                        .is_some_and(|window| window.focused)
                    {
                        self.windows.minimize(id)?;
                    } else {
                        self.windows.restore(id)?;
                    }
                }
            }
            return Ok(());
        }
        self.context_open = false;
        if let Some(icon) = self.icons.hit_test(x, y) {
            let double_click = self.last_icon_click == Some(icon);
            self.icons.select(icon);
            self.last_icon_click = Some(icon);
            if double_click {
                if let Some(app) = self.icons.app_at(icon) {
                    self.launch_app(app)?;
                }
            }
            return Ok(());
        }
        self.last_icon_click = None;
        if let Some(id) = self.windows.feedback_button_hit(x, y) {
            if let Some(window) = self.windows.window_info(id) {
                let context = FeedbackContext::new(
                    FeedbackApplication::from_builtin(window.app),
                    window.app.title(),
                    BuildMetadata::current(),
                )?;
                self.feedback_dialog.open(context);
            }
            return Ok(());
        }
        if let Some(id) = self.windows.pointer_down(x, y)? {
            if self
                .windows
                .window_info(id)
                .is_some_and(|window| window.app == AppId::Files)
            {
                if let Some((local_x, local_y, client_width, client_height)) =
                    self.windows.client_coordinates(id, x, y)
                {
                    let surface_x = local_x * SURFACE_WIDTH / client_width;
                    let surface_y = local_y * SURFACE_HEIGHT / client_height;
                    if self.explorer.handle_pointer(surface_x, surface_y) {
                        self.render_explorer_surface(id)?;
                    }
                }
            }
            if self
                .windows
                .window_info(id)
                .is_some_and(|window| window.app == AppId::Settings)
            {
                if let Some((local_x, local_y, client_width, client_height)) =
                    self.windows.client_coordinates(id, x, y)
                {
                    let surface_x = local_x * SURFACE_WIDTH / client_width;
                    let surface_y = local_y * SURFACE_HEIGHT / client_height;
                    self.handle_settings_click(id, surface_x, surface_y)?;
                }
            }
            if self
                .windows
                .window_info(id)
                .is_some_and(|window| window.app == AppId::ServiceManager)
            {
                if let Some((local_x, local_y, client_width, client_height)) =
                    self.windows.client_coordinates(id, x, y)
                {
                    let surface_x = local_x * SURFACE_WIDTH / client_width;
                    let surface_y = local_y * SURFACE_HEIGHT / client_height;
                    let statuses: [Option<ServiceStatus>; MAX_SERVICES] = self.service_statuses;
                    if (24..104).contains(&surface_y) {
                        let index = (surface_y as usize - 24) / 20;
                        if index < MAX_SERVICES && statuses[index].is_some() {
                            self.service_selected = Some(index);
                            self.render_service_manager_surface(id)?;
                        }
                    }
                    if (118..132).contains(&surface_y) {
                        let action_index = ((surface_x as i32 - 4) / 46).clamp(0, 4) as usize;
                        if let Some(status) =
                            self.service_selected.and_then(|index| statuses[index])
                        {
                            if status.critical && matches!(action_index, 1 | 2 | 4) {
                                return Ok(());
                            }
                            let action = match action_index {
                                0 => "start",
                                1 => "stop",
                                2 => "restart",
                                3 => "refresh",
                                _ => "startup",
                            };
                            self.pending_service_action = Some((status.id, action));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn handle_settings_click(
        &mut self,
        id: WindowId,
        x: usize,
        y: usize,
    ) -> Result<(), DesktopError> {
        if (34..50).contains(&y) && (12..226).contains(&x) {
            let current = match self
                .settings
                .get(SettingScope::User, SettingKey::FontFamily)
            {
                Some(SettingValue::Unsigned(value)) if value <= 2 => value,
                _ => 0,
            };
            return self.set_typography_setting(
                SettingKey::FontFamily,
                SettingValue::Unsigned((current + 1) % 3),
            );
        }
        if (52..68).contains(&y) && (12..226).contains(&x) {
            let current = self
                .settings
                .get(SettingScope::User, SettingKey::TextScale)
                .and_then(|value| match value {
                    SettingValue::Unsigned(value) => Some(value),
                    _ => None,
                })
                .unwrap_or(100)
                .clamp(80, 120);
            let next = if x < 120 {
                current.saturating_sub(10).max(80)
            } else {
                current.saturating_add(10).min(120)
            };
            return self
                .set_typography_setting(SettingKey::TextScale, SettingValue::Unsigned(next));
        }
        if (70..86).contains(&y) && (12..226).contains(&x) {
            let current = self
                .settings
                .get(SettingScope::User, SettingKey::FontWeight)
                .and_then(|value| match value {
                    SettingValue::Unsigned(value) => FontWeight::from_value(value),
                    _ => None,
                })
                .unwrap_or(FontWeight::Regular);
            return self.set_typography_setting(
                SettingKey::FontWeight,
                SettingValue::Unsigned(current.next().value() as u32),
            );
        }
        if (103..126).contains(&y) && (12..140).contains(&x) {
            self.settings
                .set_user_preference(SettingKey::FontFamily, SettingValue::Unsigned(0))?;
            self.settings
                .set_user_preference(SettingKey::TextScale, SettingValue::Unsigned(100))?;
            self.settings
                .set_user_preference(SettingKey::FontWeight, SettingValue::Unsigned(400))?;
            self.apply_font_settings();
            return self.refresh_font_rendering();
        }
        if (103..126).contains(&y) && (148..226).contains(&x) {
            self.set_feedback_enabled(!self.feedback_center.enabled())?;
            self.windows.set_settings_typography_state(
                id,
                &self.fonts,
                self.fonts.primary_family().display_name(),
                self.fonts.text_scale_percent(),
                match self.fonts.weight() {
                    FontWeight::Regular => "REGULAR",
                    FontWeight::Medium => "MEDIUM",
                    FontWeight::SemiBold => "SEMIBOLD",
                    FontWeight::Bold => "BOLD",
                },
                self.feedback_center.enabled(),
            )?;
        }
        Ok(())
    }

    fn set_typography_setting(
        &mut self,
        key: SettingKey,
        value: SettingValue,
    ) -> Result<(), DesktopError> {
        self.settings.set_user_preference(key, value)?;
        self.apply_font_settings();
        self.refresh_font_rendering()
    }

    fn handle_feedback_action(&mut self, action: FeedbackAction) {
        match action {
            FeedbackAction::None => {}
            FeedbackAction::Close => self.feedback_dialog.close(),
            FeedbackAction::SaveDraft(draft) => {
                let message = match self.feedback_center.save_draft(draft) {
                    Ok(()) => "Draft saved in memory for this session.",
                    Err(error) => error.message(),
                };
                self.feedback_dialog.set_status(message);
            }
            FeedbackAction::Submit(draft) => {
                let message = match self.feedback_center.submit_offline(draft) {
                    Ok(_) => "Saved locally. No online backend is configured.",
                    Err(error) => error.message(),
                };
                self.feedback_dialog.set_status(message);
            }
            FeedbackAction::LoadDraft(index) => match self.feedback_center.remove_draft(index) {
                Ok(draft) => self.feedback_dialog.load_draft(draft),
                Err(error) => self.feedback_dialog.set_status(error.message()),
            },
            FeedbackAction::RemoveDraft(index) => {
                let message = match self.feedback_center.remove_draft(index) {
                    Ok(_) => "Draft removed from this session.",
                    Err(error) => error.message(),
                };
                self.feedback_dialog.set_status(message);
            }
        }
    }

    fn right_click(&mut self) {
        self.start_menu.close();
        self.context_open = true;
        self.context_x = self
            .pointer_x
            .clamp(0, self.windows_screen_width().saturating_sub(170) as i32);
        self.context_y = self
            .pointer_y
            .clamp(0, self.windows_screen_height().saturating_sub(118) as i32);
        self.shutdown_menu_open = false;
    }

    fn launch_app(&mut self, app: AppId) -> Result<WindowId, DesktopError> {
        self.start_menu.record_launch(app);
        let existing = self
            .windows
            .windows()
            .find(|window| window.app == app)
            .map(|window| window.id);
        if let Some(id) = existing {
            self.windows.restore(id)?;
            if app == AppId::Files {
                self.render_explorer_surface(id)?;
            } else if app == AppId::Terminal {
                self.render_terminal_surface(id)?;
            } else if app == AppId::Settings {
                self.refresh_settings_window()?;
            } else if app == AppId::ServiceManager {
                self.render_service_manager_surface(id)?;
            } else if app == AppId::SystemLogs {
                self.render_system_logs_surface(id)?;
            } else if app == AppId::StorageStatus {
                self.render_storage_status_surface(id)?;
            }
            return Ok(id);
        }
        let id = self.windows.create_window_with_font(app, &self.fonts)?;
        if app == AppId::Settings {
            self.refresh_settings_window()?;
        }
        if app == AppId::Files {
            self.render_explorer_surface(id)?;
        } else if app == AppId::Terminal {
            self.render_terminal_surface(id)?;
        } else if app == AppId::SystemLogs {
            self.render_system_logs_surface(id)?;
        } else if app == AppId::StorageStatus {
            self.render_storage_status_surface(id)?;
        }
        self.record_system_event(LogLevel::Info, app.title(), "application window opened")?;
        Ok(id)
    }

    fn focused_explorer_window(&self) -> Option<WindowId> {
        let id = self.windows.focused()?;
        self.windows
            .window_info(id)
            .filter(|window| window.app == AppId::Files)
            .map(|window| window.id)
    }

    fn focused_terminal_window(&self) -> Option<WindowId> {
        let id = self.windows.focused()?;
        self.windows
            .window_info(id)
            .filter(|window| window.app == AppId::Terminal)
            .map(|window| window.id)
    }

    fn render_terminal_surface(&mut self, id: WindowId) -> Result<(), DesktopError> {
        let mut surface = self.windows.surface_mut(id)?;
        self.terminal.render(&mut surface, &self.fonts)?;
        Ok(())
    }

    fn render_service_manager_surface(&mut self, id: WindowId) -> Result<(), DesktopError> {
        let mut surface = self.windows.surface_mut(id)?;
        drawing::clear(&mut surface, Color::rgb(238, 246, 248))?;
        draw_text(
            &mut surface,
            &self.fonts,
            "SERVICE MANAGER",
            8,
            8,
            self.theme.text,
            TextAlign::Left,
        )?;
        for (index, status) in self.service_statuses.iter().flatten().take(4).enumerate() {
            let y = 24 + index as i32 * 20;
            let selected = self.service_selected == Some(index);
            if selected {
                drawing::fill_rect(
                    &mut surface,
                    Rect::new(4, y - 3, 232, 18),
                    Color::rgb(194, 224, 238),
                )?;
            }
            let line = status.name;
            draw_text(
                &mut surface,
                &self.fonts,
                line,
                8,
                y,
                self.theme.text,
                TextAlign::Left,
            )?;
            draw_text(
                &mut surface,
                &self.fonts,
                service_state_label(status.state),
                232,
                y,
                self.theme.text,
                TextAlign::Right,
            )?;
        }
        if let Some(status) = self
            .service_selected
            .and_then(|index| self.service_statuses[index])
        {
            let diagnostic = match status.last_error {
                Some(crate::services::ServiceError::InitializationFailed) => {
                    "ERROR: INITIALIZATION FAILED"
                }
                Some(crate::services::ServiceError::StartFailed) => "ERROR: START FAILED",
                Some(crate::services::ServiceError::StopFailed) => "ERROR: STOP FAILED",
                Some(crate::services::ServiceError::DependencyFailed) => "ERROR: DEPENDENCY FAILED",
                Some(_) => "ERROR: SERVICE FAILED",
                None => "NO RECENT STARTUP ERROR",
            };
            draw_text(
                &mut surface,
                &self.fonts,
                self.service_action_status,
                8,
                88,
                self.theme.text,
                TextAlign::Left,
            )?;
            draw_text(
                &mut surface,
                &self.fonts,
                diagnostic,
                8,
                80,
                self.theme.text,
                TextAlign::Left,
            )?;
            let dependency_text = if let Some(dependency) = status.dependencies.first() {
                self.service_statuses
                    .iter()
                    .flatten()
                    .find(|candidate| candidate.id == *dependency)
                    .map(|dependency_status| {
                        (
                            dependency_status.name,
                            service_state_label(dependency_status.state),
                        )
                    })
            } else {
                None
            };
            if let Some((name, state)) = dependency_text {
                draw_text(
                    &mut surface,
                    &self.fonts,
                    name,
                    8,
                    96,
                    self.theme.text,
                    TextAlign::Left,
                )?;
                draw_text(
                    &mut surface,
                    &self.fonts,
                    state,
                    232,
                    96,
                    self.theme.text,
                    TextAlign::Right,
                )?;
            } else {
                draw_text(
                    &mut surface,
                    &self.fonts,
                    if status.dependencies.is_empty() {
                        "DEPENDENCIES: NONE"
                    } else {
                        "DEPENDENCY STATUS: UNAVAILABLE"
                    },
                    8,
                    96,
                    self.theme.text,
                    TextAlign::Left,
                )?;
            }
            draw_text(
                &mut surface,
                &self.fonts,
                status.description,
                8,
                104,
                self.theme.text,
                TextAlign::Left,
            )?;
            let startup = match status.startup {
                crate::services::StartupMode::Automatic => "STARTUP: AUTOMATIC",
                crate::services::StartupMode::Manual => "STARTUP: MANUAL",
            };
            draw_text(
                &mut surface,
                &self.fonts,
                startup,
                8,
                112,
                self.theme.text,
                TextAlign::Left,
            )?;
        }
        let critical = self
            .service_selected
            .and_then(|index| self.service_statuses[index])
            .is_some_and(|status| status.critical);
        for (index, label) in [
            "START",
            if critical { "LOCKED" } else { "STOP" },
            if critical { "LOCKED" } else { "RESTART" },
            "REFRESH",
            if critical { "LOCKED" } else { "STARTUP" },
        ]
        .iter()
        .enumerate()
        {
            let x = 4 + index as i32 * 46;
            drawing::draw_rounded_rect(
                &mut surface,
                Rect::new(x, 118, 44, 14),
                3,
                Color::rgb(74, 145, 176),
                true,
            )?;
            draw_text(
                &mut surface,
                &self.fonts,
                label,
                x + 22,
                125,
                Color::WHITE,
                TextAlign::Center,
            )?;
        }
        Ok(())
    }

    fn render_system_logs_surface(&mut self, id: WindowId) -> Result<(), DesktopError> {
        let mut surface = self.windows.surface_mut(id)?;
        drawing::clear(&mut surface, Color::rgb(238, 246, 248))?;
        draw_text(
            &mut surface,
            &self.fonts,
            "PERSISTED SYSTEM LOG",
            8,
            8,
            self.theme.text,
            TextAlign::Left,
        )?;
        let records: [Option<LogRecord>; crate::services::MAX_PERSISTED_LOGS] =
            self.persistent_logs;
        let start = records.len().saturating_sub(5);
        let visible = records.iter().skip(start).flatten().copied();
        for (index, record) in visible.enumerate() {
            let y = 24 + index as i32 * 20;
            draw_text(
                &mut surface,
                &self.fonts,
                record.source.as_str(),
                8,
                y,
                self.theme.text,
                TextAlign::Left,
            )?;
            draw_text(
                &mut surface,
                &self.fonts,
                log_level_label(record.level),
                232,
                y,
                self.theme.text,
                TextAlign::Right,
            )?;
            draw_text(
                &mut surface,
                &self.fonts,
                record.message.as_str(),
                8,
                y + 8,
                self.theme.text,
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    fn render_storage_status_surface(&mut self, id: WindowId) -> Result<(), DesktopError> {
        let mut surface = self.windows.surface_mut(id)?;
        drawing::clear(&mut surface, Color::rgb(238, 246, 248))?;
        draw_text(
            &mut surface,
            &self.fonts,
            "STORAGE AND RECOVERY STATUS",
            8,
            8,
            self.theme.text,
            TextAlign::Left,
        )?;
        let persistence = match (self.persistence_available, self.persistence_writable) {
            (true, true) => "SYSTEM VOLUME: MOUNTED / WRITABLE",
            (true, false) => "SYSTEM VOLUME: MOUNTED / READ ONLY",
            (false, _) => "SYSTEM VOLUME: UNAVAILABLE",
        };
        draw_text(
            &mut surface,
            &self.fonts,
            persistence,
            8,
            24,
            self.theme.text,
            TextAlign::Left,
        )?;
        if let Some(partition_lba) = self.persistent_volume {
            let mut text = FixedText::<48>::new();
            let _ = write!(&mut text, "NEPOS SYS partition LBA {}", partition_lba);
            draw_text(
                &mut surface,
                &self.fonts,
                text.as_str(),
                8,
                34,
                self.theme.text,
                TextAlign::Left,
            )?;
        }
        draw_text(
            &mut surface,
            &self.fonts,
            "RECOVERY: SAFE STATUS ONLY; NO REPAIR WRITES",
            8,
            46,
            self.theme.text,
            TextAlign::Left,
        )?;
        let mut boot_text = FixedText::<48>::new();
        match self.recovery_status {
            Some((count, true)) => {
                let _ = write!(&mut boot_text, "BOOT {}: LAST START COMPLETE", count);
            }
            Some((count, false)) => {
                let _ = write!(&mut boot_text, "BOOT {}: LAST START INCOMPLETE", count);
            }
            None => {
                let _ = boot_text.write_str("PREVIOUS BOOT STATUS UNAVAILABLE");
            }
        }
        draw_text(
            &mut surface,
            &self.fonts,
            boot_text.as_str(),
            8,
            56,
            self.theme.text,
            TextAlign::Left,
        )?;
        let devices = self.storage_devices;
        for (index, device) in devices.iter().flatten().take(4).enumerate() {
            let y = 72 + index as i32 * 14;
            let mut text = FixedText::<64>::new();
            let state = match device.status {
                BlockDeviceStatus::Present => "PRESENT",
                BlockDeviceStatus::Removed => "REMOVED",
            };
            let kind = match device.id {
                1..=8 => "BLOCK",
                101..=108 => "AHCI",
                201..=208 => "USB",
                301..=308 => "NVME",
                _ => "DISK",
            };
            let _ = write!(
                &mut text,
                "{} {} {}: {} x {}B {}",
                kind,
                device.id,
                state,
                device.info.block_count,
                device.info.block_size,
                if device.read_only { "RO" } else { "RW" }
            );
            draw_text(
                &mut surface,
                &self.fonts,
                text.as_str(),
                8,
                y,
                self.theme.text,
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    fn render_explorer_surface(&mut self, id: WindowId) -> Result<(), DesktopError> {
        let mut surface = self.windows.surface_mut(id)?;
        self.explorer
            .render(&mut surface, &NoStorageSource, &self.fonts)?;
        Ok(())
    }

    fn render_context_menu<T: RasterTarget>(&self, target: &mut T) -> Result<(), GraphicsError> {
        let x = self.context_x;
        let y = self.context_y;
        drawing::draw_shadow(target, Rect::new(x, y, 162, 110), 5, self.theme.shadow)?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(x, y, 162, 110),
            5,
            Color::rgb(235, 244, 248),
            true,
        )?;
        for (index, label) in ["REFRESH DESKTOP", "DISPLAY SETTINGS", "CHANGE WALLPAPER"]
            .iter()
            .enumerate()
        {
            draw_text(
                target,
                &self.fonts,
                label,
                x + 10,
                y + 17 + index as i32 * 34,
                self.theme.text,
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    fn render_shutdown_menu<T: RasterTarget>(&self, target: &mut T) -> Result<(), GraphicsError> {
        let y = target.height() as i32 - TASKBAR_HEIGHT as i32 - 48;
        drawing::draw_rounded_rect(
            target,
            Rect::new(8, y, 176, 42),
            5,
            Color::rgb(240, 246, 249),
            true,
        )?;
        draw_text(
            target,
            &self.fonts,
            "POWER CONTROL N/A",
            18,
            y + 18,
            self.theme.text,
            TextAlign::Left,
        )
    }

    fn icons_dragging(&self) -> bool {
        self.previous_buttons & 1 != 0 && self.icons.is_dragging()
    }

    fn windows_screen_width(&self) -> usize {
        self.windows.screen_width()
    }

    fn windows_screen_height(&self) -> usize {
        self.windows.screen_height()
    }
}

fn service_state_label(state: crate::services::ServiceState) -> &'static str {
    use crate::services::ServiceState;
    match state {
        ServiceState::Registered => "REGISTERED",
        ServiceState::Initializing => "INITIALIZING",
        ServiceState::Initialized => "INITIALIZED",
        ServiceState::Starting => "STARTING",
        ServiceState::Running => "RUNNING",
        ServiceState::Stopping => "STOPPING",
        ServiceState::Stopped => "STOPPED",
        ServiceState::Failed => "FAILED",
        ServiceState::Disabled => "DISABLED",
    }
}

fn log_level_label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Debug => "DEBUG",
        LogLevel::Info => "INFO",
        LogLevel::Warning => "WARN",
        LogLevel::Error => "ERROR",
        LogLevel::Critical => "CRITICAL",
    }
}

struct FixedText<const N: usize> {
    bytes: [u8; N],
    length: usize,
}

impl<const N: usize> FixedText<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            length: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).unwrap_or("")
    }
}

impl<const N: usize> core::fmt::Write for FixedText<N> {
    fn write_str(&mut self, value: &str) -> core::fmt::Result {
        let end = self
            .length
            .checked_add(value.len())
            .filter(|end| *end <= N)
            .ok_or(core::fmt::Error)?;
        self.bytes[self.length..end].copy_from_slice(value.as_bytes());
        self.length = end;
        Ok(())
    }
}

fn draw_wallpaper<T: RasterTarget>(
    target: &mut T,
    theme: &Theme,
    wallpaper: Wallpaper,
) -> Result<(), GraphicsError> {
    let (desktop_top, desktop_bottom) = match wallpaper {
        Wallpaper::Vienna => (theme.desktop_top, theme.desktop_bottom),
        _ => wallpaper.colors(),
    };
    let bands = 24usize;
    for band in 0..bands {
        let y0 = target.height() * band / bands;
        let y1 = target.height() * (band + 1) / bands;
        let blend = band as u32 * 255 / bands as u32;
        let channel = |top: u8, bottom: u8| {
            ((top as u32 * (255 - blend) + bottom as u32 * blend) / 255) as u8
        };
        drawing::fill_rect(
            target,
            Rect::new(0, y0 as i32, target.width() as u32, (y1 - y0) as u32),
            Color::rgb(
                channel(desktop_top.red, desktop_bottom.red),
                channel(desktop_top.green, desktop_bottom.green),
                channel(desktop_top.blue, desktop_bottom.blue),
            ),
        )?;
    }
    let width = target.width() as i32;
    let height = target.height().saturating_sub(TASKBAR_HEIGHT) as i32;
    drawing::draw_line(
        target,
        width / 3,
        0,
        width / 2,
        height,
        Color::rgba(theme.accent.red, theme.accent.green, theme.accent.blue, 70),
    )?;
    drawing::draw_line(
        target,
        width / 3 + 4,
        0,
        width / 2 + 28,
        height,
        Color::rgba(214, 249, 246, 42),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::window::{MAX_WINDOWS, SURFACE_HEIGHT, SURFACE_WIDTH, TITLE_HEIGHT};
    use crate::graphics::surface::{RasterTarget, Surface};

    const W: usize = 800;
    const H: usize = 600;

    fn shell<'a>(backing: &'a mut [u8]) -> DesktopShell<'a> {
        DesktopShell::new(
            backing,
            PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap(),
            W,
            H,
        )
        .unwrap()
    }

    fn desktop_backing() -> Vec<u8> {
        vec![0; MAX_WINDOWS * SURFACE_WIDTH * SURFACE_HEIGHT * 4]
    }

    fn click_surface(shell: &mut DesktopShell<'_>, id: WindowId, x: usize, y: usize) {
        let window = shell.window_manager().window_info(id).unwrap();
        let client_width = window.width.saturating_sub(16) as usize;
        let client_height = window.height.saturating_sub(TITLE_HEIGHT as u32 + 13) as usize;
        let screen_x = window.x + 8 + (x * client_width / SURFACE_WIDTH) as i32;
        let screen_y = window.y + TITLE_HEIGHT + 5 + (y * client_height / SURFACE_HEIGHT) as i32;
        shell
            .process_event(InputEvent::Pointer {
                delta_x: i16::try_from(screen_x - shell.pointer_x).unwrap(),
                delta_y: i16::try_from(shell.pointer_y - screen_y).unwrap(),
                buttons: 1,
            })
            .unwrap();
        shell
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
    }

    #[test]
    fn desktop_settings_restore_and_export_only_supported_non_secret_preferences() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let entries = [
            Some(SettingEntry {
                scope: SettingScope::User,
                key: SettingKey::FontFamily,
                value: SettingValue::Unsigned(1),
            }),
            Some(SettingEntry {
                scope: SettingScope::User,
                key: SettingKey::TextScale,
                value: SettingValue::Unsigned(110),
            }),
            Some(SettingEntry {
                scope: SettingScope::User,
                key: SettingKey::FontWeight,
                value: SettingValue::Unsigned(600),
            }),
            Some(SettingEntry {
                scope: SettingScope::User,
                key: SettingKey::FeedbackEnabled,
                value: SettingValue::Boolean(false),
            }),
        ];
        desktop.restore_persistent_settings(&entries, true).unwrap();
        assert_eq!(desktop.persistent_desktop_settings(), entries);
        assert_eq!(
            desktop
                .settings()
                .get(SettingScope::User, SettingKey::TextScale),
            Some(SettingValue::Unsigned(110))
        );
        desktop.set_settings_save_result(false).unwrap();
        assert_eq!(desktop.settings_save_status, "SAVE FAILED - CHECK STORAGE");
    }

    #[test]
    fn settings_controls_change_validated_preferences_for_persistence_bridge() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        desktop
            .restore_persistent_settings(&[None; 4], true)
            .unwrap();
        let window = desktop.launch_app(AppId::Settings).unwrap();
        let sequence = desktop.settings().change_sequence();
        click_surface(&mut desktop, window, 80, 42);
        assert_eq!(
            desktop
                .settings()
                .get(SettingScope::User, SettingKey::FontFamily),
            Some(SettingValue::Unsigned(1))
        );
        assert!(desktop.settings().change_sequence() > sequence);
        assert!(desktop
            .persistent_desktop_settings()
            .iter()
            .flatten()
            .any(|entry| entry.key == SettingKey::FontFamily));
    }

    #[test]
    fn log_viewer_and_storage_status_render_from_supplied_persistent_snapshots() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let record = LogRecord {
            sequence: 9,
            timestamp_ms: Some(12),
            level: LogLevel::Warning,
            source: crate::services::BoundedText::new("recovery").unwrap(),
            message: crate::services::BoundedText::new("previous boot incomplete").unwrap(),
        };
        desktop.set_persistent_diagnostics(
            [Some(record); crate::services::MAX_PERSISTED_LOGS],
            [Some(RegisteredBlockDevice {
                id: 7,
                status: BlockDeviceStatus::Present,
                read_only: false,
                info: crate::devices::StorageInfo {
                    block_size: 512,
                    block_count: 1024,
                    removable: false,
                },
            }); 8],
            true,
            true,
            Some(2048),
            Some((4, false)),
        );
        let logs = desktop.launch_app(AppId::SystemLogs).unwrap();
        let storage = desktop.launch_app(AppId::StorageStatus).unwrap();
        assert_eq!(
            desktop.window_manager().window_info(logs).unwrap().app,
            AppId::SystemLogs
        );
        assert_eq!(
            desktop.window_manager().window_info(storage).unwrap().app,
            AppId::StorageStatus
        );
    }

    #[test]
    fn service_manager_actions_are_connected_and_critical_services_are_locked() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let critical_id = ServiceId::new(1).unwrap();
        let status = ServiceStatus {
            id: critical_id,
            name: "critical-core",
            description: "required system service",
            startup: crate::services::StartupMode::Automatic,
            dependencies: &[],
            state: crate::services::ServiceState::Running,
            failures: 0,
            retry_at_ms: None,
            last_error: None,
            critical: true,
        };
        let mut statuses = [None; MAX_SERVICES];
        statuses[0] = Some(status);
        desktop.set_service_statuses(statuses);
        let window = desktop.launch_app(AppId::ServiceManager).unwrap();
        click_surface(&mut desktop, window, 20, 30);
        click_surface(&mut desktop, window, 54, 123);
        assert_eq!(desktop.take_service_action(), None);
        click_surface(&mut desktop, window, 150, 123);
        assert_eq!(
            desktop.take_service_action(),
            Some((critical_id, "refresh"))
        );
        desktop
            .set_service_action_result(
                "stop",
                Err(crate::services::ServiceError::CriticalServiceProtected),
            )
            .unwrap();
        assert_eq!(
            desktop.service_action_status(),
            "OPERATION BLOCKED: CRITICAL SERVICE"
        );

        let optional_id = ServiceId::new(7).unwrap();
        statuses[0] = Some(ServiceStatus {
            id: optional_id,
            name: "optional-service",
            description: "optional service",
            startup: crate::services::StartupMode::Manual,
            dependencies: &[],
            state: crate::services::ServiceState::Stopped,
            failures: 0,
            retry_at_ms: None,
            last_error: None,
            critical: false,
        });
        desktop.set_service_statuses(statuses);
        click_surface(&mut desktop, window, 20, 30);
        click_surface(&mut desktop, window, 196, 123);
        assert_eq!(
            desktop.take_service_action(),
            Some((optional_id, "startup"))
        );
        desktop
            .set_service_action_result("startup", Ok(()))
            .unwrap();
        assert_eq!(desktop.service_action_status(), "STARTUP POLICY SAVED");
    }

    #[test]
    fn terminal_window_accepts_input_and_surfaces_the_runtime_limitation() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let id = desktop.launch_app(AppId::Terminal).unwrap();
        assert_eq!(
            desktop.window_manager().window_info(id).unwrap().app,
            AppId::Terminal
        );
        for character in b"echo hello" {
            desktop
                .process_event(InputEvent::Key {
                    code: *character as u16,
                    pressed: true,
                })
                .unwrap();
        }
        desktop
            .process_event(InputEvent::Key {
                code: input::KEY_ENTER,
                pressed: true,
            })
            .unwrap();
        assert_eq!(desktop.terminal.last_command(), Some("echo hello"));
        assert_eq!(
            desktop.terminal.last_command_status(),
            "BASH RUNTIME UNAVAILABLE"
        );
    }

    #[test]
    fn launcher_keyboard_search_and_shortcuts_focus_windows() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let first = desktop.window_manager().focused().unwrap();
        desktop
            .process_event(InputEvent::Key {
                code: input::KEY_LEFT_SUPER,
                pressed: true,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Key {
                code: b'S' as u16,
                pressed: true,
            })
            .unwrap();
        assert_eq!(desktop.start_menu.query(), "S");
        desktop
            .process_event(InputEvent::Key {
                code: input::KEY_ESCAPE,
                pressed: true,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Key {
                code: input::KEY_LEFT_ALT,
                pressed: true,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Key {
                code: input::KEY_TAB,
                pressed: true,
            })
            .unwrap();
        assert_ne!(desktop.window_manager().focused(), Some(first));
    }

    #[test]
    fn mouse_taskbar_restores_and_desktop_icons_open_apps() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let width = W;
        let height = H;
        desktop.pointer_x = 20;
        desktop.pointer_y = height as i32 - 15;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert!(desktop.start_menu.open);
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
        desktop.pointer_x = 35;
        desktop.pointer_y = 150;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert_eq!(desktop.window_manager().windows().count(), 3);

        let mut pixels = vec![0; width * height * 4];
        let mut target = Surface::new(
            &mut pixels,
            width,
            height,
            width * 4,
            PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap(),
        )
        .unwrap();
        desktop.render(&mut target, "12:00", "01-01-2027").unwrap();
        assert_eq!(
            target.read_pixel(0, 0).unwrap(),
            Wallpaper::Vienna.colors().0
        );
    }

    #[test]
    fn taskbar_click_minimizes_and_restores_the_running_window() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let id = desktop.window_manager().focused().unwrap();
        desktop.pointer_x = 350;
        desktop.pointer_y = H as i32 - 15;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert_eq!(
            desktop.window_manager().window_info(id).unwrap().state,
            super::super::window::WindowState::Minimized
        );
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert_eq!(
            desktop.window_manager().window_info(id).unwrap().state,
            super::super::window::WindowState::Normal
        );
    }

    #[test]
    fn wallpaper_can_be_changed_without_recreating_the_shell() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        desktop.set_wallpaper(Wallpaper::Aurora);
        assert_eq!(desktop.wallpaper, Wallpaper::Aurora);
    }

    #[test]
    fn session_diagnostics_are_bounded_and_exportable() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        desktop.launch_app(AppId::Calculator).unwrap();
        let mut report = std::string::String::new();
        desktop.export_diagnostics(&mut report).unwrap();
        assert!(report.contains("NepOS Vienna session diagnostics"));
        assert!(report.contains("NEPOS CALCULATOR"));

        for _ in 0..64 {
            desktop
                .record_system_event(LogLevel::Warning, "test", "bounded event")
                .unwrap();
        }

        let events: std::vec::Vec<_> = desktop.system_events().collect();
        assert_eq!(events.len(), 64);
        assert_eq!(events.first().unwrap().message.as_str(), "bounded event");
        assert_eq!(events.last().unwrap().source.as_str(), "test");
        assert!(events
            .iter()
            .all(|event| event.message.as_str() == "bounded event"));
    }

    #[test]
    fn native_feedback_title_button_opens_modal_and_escape_cancels() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        desktop.set_feedback_enabled(true).unwrap();
        let window = desktop
            .window_manager()
            .window_info(desktop.window_manager().focused().unwrap())
            .unwrap();
        desktop.pointer_x = window.x + window.width as i32 - 103;
        desktop.pointer_y = window.y + 7;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert!(desktop.feedback_dialog.is_open());
        desktop
            .process_event(InputEvent::Key {
                code: input::KEY_ESCAPE,
                pressed: true,
            })
            .unwrap();
        assert!(!desktop.feedback_dialog.is_open());
    }

    #[test]
    fn settings_feedback_preference_toggles_the_global_title_control() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let id = desktop.launch_app(AppId::Settings).unwrap();
        let initially_enabled = desktop.feedback_center.enabled();
        assert_eq!(
            initially_enabled,
            BuildMetadata::current().channel == BuildChannel::Beta
        );
        let window = desktop.window_manager().window_info(id).unwrap();
        let client_width = window.width as usize - 16;
        let client_height = window.height as usize - TITLE_HEIGHT as usize - 13;
        desktop.pointer_x = window.x + 8 + (184 * client_width / SURFACE_WIDTH) as i32;
        desktop.pointer_y =
            window.y + TITLE_HEIGHT as i32 + 5 + (114 * client_height / SURFACE_HEIGHT) as i32;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert_eq!(desktop.feedback_center.enabled(), !initially_enabled);
        assert_eq!(
            desktop
                .settings()
                .get(SettingScope::User, SettingKey::FeedbackEnabled),
            Some(SettingValue::Boolean(!initially_enabled))
        );
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert_eq!(desktop.feedback_center.enabled(), initially_enabled);
    }

    #[test]
    fn typography_settings_change_family_scale_weight_and_restore_theme_defaults() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let id = desktop.launch_app(AppId::Settings).unwrap();

        desktop.handle_settings_click(id, 160, 40).unwrap();
        assert_eq!(desktop.fonts.primary_family(), FontFamily::Inter);
        desktop.handle_settings_click(id, 160, 40).unwrap();
        assert_eq!(desktop.fonts.primary_family(), FontFamily::OpenSans);
        desktop.handle_settings_click(id, 160, 60).unwrap();
        desktop.handle_settings_click(id, 160, 78).unwrap();
        assert_eq!(desktop.fonts.text_scale_percent(), 110);
        assert_eq!(desktop.fonts.weight(), FontWeight::Medium);
        assert_eq!(
            desktop
                .settings()
                .get(SettingScope::User, SettingKey::FontWeight),
            Some(SettingValue::Unsigned(500))
        );

        desktop.handle_settings_click(id, 20, 112).unwrap();
        assert_eq!(desktop.fonts.primary_family(), FontFamily::Inter);
        assert_eq!(desktop.fonts.text_scale_percent(), 100);
        assert_eq!(desktop.fonts.weight(), FontWeight::Regular);
        assert_eq!(
            desktop
                .settings()
                .get(SettingScope::User, SettingKey::FontFamily),
            Some(SettingValue::Unsigned(0))
        );
    }

    #[test]
    fn pinned_taskbar_application_launches_a_window() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        desktop.pointer_x = 130;
        desktop.pointer_y = H as i32 - 15;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        let id = desktop
            .window_manager()
            .windows()
            .find(|window| window.app == AppId::Files)
            .unwrap()
            .id;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();

        let window = desktop.window_manager().window_info(id).unwrap();
        let client_width = window.width as usize - 16;
        let client_height = window.height as usize - TITLE_HEIGHT as usize - 13;
        desktop.pointer_x = window.x + 8 + (180 * client_width / SURFACE_WIDTH) as i32;
        desktop.pointer_y =
            window.y + TITLE_HEIGHT as i32 + 5 + (30 * client_height / SURFACE_HEIGHT) as i32;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Key {
                code: b'd' as u16,
                pressed: true,
            })
            .unwrap();
        assert_eq!(desktop.explorer.search_query(), "D");

        desktop.pointer_x = window.x + 8 + (20 * client_width / SURFACE_WIDTH) as i32;
        desktop.pointer_y =
            window.y + TITLE_HEIGHT as i32 + 5 + (78 * client_height / SURFACE_HEIGHT) as i32;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        assert_eq!(
            desktop.explorer.location(),
            super::super::explorer::ExplorerLocation::Documents
        );
    }

    #[test]
    fn desktop_context_menu_switches_the_wallpaper() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        desktop.pointer_x = 400;
        desktop.pointer_y = 200;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 2,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 20,
                delta_y: -84,
                buttons: 3,
            })
            .unwrap();
        assert_eq!(desktop.wallpaper, Wallpaper::Tidal);
        assert!(!desktop.context_open);
    }

    #[test]
    fn mouse_drag_and_resize_change_the_focused_window_geometry() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        let id = desktop.window_manager().focused().unwrap();
        let original = desktop.window_manager().window_info(id).unwrap();
        desktop.pointer_x = original.x + 100;
        desktop.pointer_y = original.y + 12;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 20,
                delta_y: -15,
                buttons: 1,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
        let moved = desktop.window_manager().window_info(id).unwrap();
        assert_eq!((moved.x, moved.y), (original.x + 20, original.y + 15));

        desktop.pointer_x = moved.x + moved.width as i32 - 4;
        desktop.pointer_y = moved.y + moved.height as i32 - 4;
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 1,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 20,
                delta_y: -10,
                buttons: 1,
            })
            .unwrap();
        desktop
            .process_event(InputEvent::Pointer {
                delta_x: 0,
                delta_y: 0,
                buttons: 0,
            })
            .unwrap();
        let resized = desktop.window_manager().window_info(id).unwrap();
        assert_eq!(
            (resized.width, resized.height),
            (moved.width + 20, moved.height + 10)
        );
    }

    #[test]
    fn launcher_and_desktop_context_menu_render_without_unsupported_glyphs() {
        let mut backing = desktop_backing();
        let mut desktop = shell(&mut backing);
        desktop.start_menu.open = true;
        desktop.start_menu.record_launch(AppId::Settings);
        desktop.context_open = true;
        desktop.context_x = 500;
        desktop.context_y = 200;
        let mut pixels = vec![0; W * H * 4];
        let mut target = Surface::new(
            &mut pixels,
            W,
            H,
            W * 4,
            PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap(),
        )
        .unwrap();
        desktop.render(&mut target, "12:00", "01-01-27").unwrap();
    }
}
use core::fmt::Write as _;
