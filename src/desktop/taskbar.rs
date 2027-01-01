use crate::graphics::{
    color::Color,
    drawing::{self, Rect, TextAlign},
    font_manager::FontManager,
    surface::RasterTarget,
    text::draw_text,
    GraphicsError,
};

use super::{
    theme::Theme,
    window::{AppId, WindowId, WindowInfo, WindowState, MAX_WINDOWS, TASKBAR_HEIGHT},
};

const PINNED_APPS: [AppId; 3] = [AppId::Welcome, AppId::Files, AppId::Settings];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskbarAction {
    Start,
    Pinned(AppId),
    Window(WindowId),
}

pub struct NotificationArea {
    pub network_connected: Option<bool>,
    pub battery_percent: Option<u8>,
    pub volume_percent: Option<u8>,
}

impl NotificationArea {
    pub const fn unavailable() -> Self {
        Self {
            network_connected: None,
            battery_percent: None,
            volume_percent: None,
        }
    }
}

pub struct Taskbar;

impl Taskbar {
    pub fn hit_test(
        x: i32,
        y: i32,
        screen_width: usize,
        screen_height: usize,
        windows: impl Iterator<Item = WindowInfo>,
    ) -> Option<TaskbarAction> {
        let top = screen_height as i32 - TASKBAR_HEIGHT as i32;
        if y < top || y >= screen_height as i32 {
            return None;
        }
        if (8..76).contains(&x) {
            return Some(TaskbarAction::Start);
        }
        for (index, app) in PINNED_APPS.iter().copied().enumerate() {
            let left = 84 + index as i32 * 38;
            if (left..left + 32).contains(&x) {
                return Some(TaskbarAction::Pinned(app));
            }
        }
        let mut left = 202;
        for window in windows {
            if left + 110 > screen_width as i32 - 210 {
                break;
            }
            if (left..left + 106).contains(&x) {
                return Some(TaskbarAction::Window(window.id));
            }
            left += 114;
        }
        None
    }

    pub fn render<T: RasterTarget>(
        target: &mut T,
        theme: &Theme,
        windows: impl Iterator<Item = WindowInfo>,
        notifications: &NotificationArea,
        clock: &str,
        date: &str,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        let mut window_list = [None; MAX_WINDOWS];
        for (index, window) in windows.take(MAX_WINDOWS).enumerate() {
            window_list[index] = Some(window);
        }
        let top = target.height().saturating_sub(TASKBAR_HEIGHT);
        let width = target.width() as u32;
        drawing::fill_rect(
            target,
            Rect::new(0, top as i32, width, TASKBAR_HEIGHT as u32),
            theme.taskbar,
        )?;
        drawing::fill_rect(
            target,
            Rect::new(0, top as i32, target.width() as u32, 1),
            theme.taskbar_edge,
        )?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(8, top as i32 + 5, 68, 25),
            10,
            Color::rgba(43, 136, 173, 235),
            true,
        )?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(9, top as i32 + 6, 66, 23),
            9,
            Color::rgba(68, 190, 208, 170),
            false,
        )?;
        drawing::draw_circle(
            target,
            23,
            top as i32 + 17,
            8,
            Color::rgb(138, 229, 228),
            true,
        )?;
        drawing::draw_circle(
            target,
            23,
            top as i32 + 17,
            4,
            Color::rgb(34, 101, 137),
            true,
        )?;
        draw_text(
            target,
            font,
            "START",
            51,
            top as i32 + 14,
            Color::WHITE,
            TextAlign::Center,
        )?;

        for (index, app) in PINNED_APPS.iter().copied().enumerate() {
            let left = 84 + index as i32 * 38;
            let running = window_list.iter().flatten().any(|window| window.app == app);
            drawing::draw_rounded_rect(
                target,
                Rect::new(left, top as i32 + 5, 32, 25),
                5,
                if running {
                    Color::rgba(99, 174, 202, 130)
                } else {
                    Color::rgba(185, 222, 237, 58)
                },
                true,
            )?;
            draw_text(
                target,
                font,
                match app {
                    AppId::Welcome => "W",
                    AppId::Files => "F",
                    AppId::Settings => "S",
                    AppId::SystemInfo => "I",
                    _ => "A",
                },
                left + 16,
                top as i32 + 14,
                Color::WHITE,
                TextAlign::Center,
            )?;
        }

        let mut left = 202;
        for window in window_list.iter().flatten().copied() {
            if left + 110 > target.width() as i32 - 210 {
                break;
            }
            let fill = if window.focused {
                Color::rgba(99, 174, 202, 130)
            } else if window.state == WindowState::Minimized {
                Color::rgba(21, 48, 64, 130)
            } else {
                Color::rgba(185, 222, 237, 58)
            };
            drawing::draw_rounded_rect(
                target,
                Rect::new(left, top as i32 + 5, 106, 25),
                5,
                fill,
                true,
            )?;
            if window.focused {
                drawing::fill_rect(
                    target,
                    Rect::new(left + 8, top as i32 + 29, 90, 2),
                    theme.accent,
                )?;
            }
            let title = window.app.title();
            let displayed = if title.len() > 12 {
                &title[..12]
            } else {
                title
            };
            draw_text(
                target,
                font,
                displayed,
                left + 8,
                top as i32 + 14,
                Color::WHITE,
                TextAlign::Left,
            )?;
            left += 114;
        }
        render_notifications(target, top as i32, notifications, clock, date, font)
    }
}

fn render_notifications<T: RasterTarget>(
    target: &mut T,
    top: i32,
    status: &NotificationArea,
    clock: &str,
    date: &str,
    font: &FontManager<'_>,
) -> Result<(), GraphicsError> {
    let right = target.width() as i32 - 12;
    let net = match status.network_connected {
        Some(true) => "NET",
        Some(false) => "NET OFF",
        None => "NET --",
    };
    let battery_bytes = format_status(*b"BAT", status.battery_percent);
    let volume_bytes = format_status(*b"VOL", status.volume_percent);
    let battery = core::str::from_utf8(&battery_bytes).unwrap_or("BAT--");
    let volume = core::str::from_utf8(&volume_bytes).unwrap_or("VOL--");
    draw_text(
        target,
        font,
        net,
        right - 203,
        top + 10,
        Color::rgb(204, 229, 239),
        TextAlign::Left,
    )?;
    draw_text(
        target,
        font,
        battery,
        right - 150,
        top + 10,
        Color::rgb(204, 229, 239),
        TextAlign::Left,
    )?;
    draw_text(
        target,
        font,
        volume,
        right - 102,
        top + 10,
        Color::rgb(204, 229, 239),
        TextAlign::Left,
    )?;
    draw_text(
        target,
        font,
        clock,
        right - 37,
        top + 7,
        Color::WHITE,
        TextAlign::Center,
    )?;
    draw_text(
        target,
        font,
        date,
        right - 37,
        top + 20,
        Color::rgb(198, 220, 231),
        TextAlign::Center,
    )?;
    Ok(())
}

fn format_status(prefix: [u8; 3], value: Option<u8>) -> [u8; 5] {
    let mut output = [0; 5];
    output[..3].copy_from_slice(&prefix);
    match value {
        Some(percent) => {
            let percent = percent.min(99);
            output[3] = b'0' + percent / 10;
            output[4] = b'0' + percent % 10;
        }
        None => output[3..].copy_from_slice(b"--"),
    }
    output
}
