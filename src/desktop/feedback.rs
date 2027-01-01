use crate::{
    desktop::input,
    feedback::{
        FeedbackCenter, FeedbackContext, FeedbackDraft, FeedbackError, FeedbackReport,
        FeedbackStatus, ScreenshotPermission,
    },
    graphics::{
        color::Color,
        drawing::{self, Rect, TextAlign},
        font_manager::FontManager,
        surface::RasterTarget,
        text::draw_text as render_text,
        GraphicsError,
    },
};

use super::theme::Theme;

fn draw_text<T: RasterTarget>(
    target: &mut T,
    font: &FontManager<'_>,
    text: &str,
    x: i32,
    y: i32,
    color: Color,
    align: TextAlign,
) -> Result<(), GraphicsError> {
    let mut buffer = [0; 512];
    let mut length = 0;
    for character in text.chars() {
        if length == buffer.len() {
            break;
        }
        let visible = if character.is_ascii() && font.supports_character(character) {
            character.to_ascii_uppercase()
        } else {
            '?'
        };
        buffer[length] = visible as u8;
        length += 1;
    }
    let sanitized = core::str::from_utf8(&buffer[..length]).unwrap_or("?");
    render_text(target, font, sanitized, x, y, color, align)
}

const REPORT_CAPACITY: usize = 4;
const DRAFT_CAPACITY: usize = 2;
const FEEDBACK_WIDTH: usize = 440;
const FEEDBACK_HEIGHT: usize = 360;

pub type DesktopFeedbackCenter = FeedbackCenter<REPORT_CAPACITY, DRAFT_CAPACITY>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DialogView {
    Compose,
    ScreenshotConsent,
    Center,
    Report(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedbackAction {
    None,
    Close,
    SaveDraft(FeedbackDraft),
    Submit(FeedbackDraft),
    LoadDraft(usize),
    RemoveDraft(usize),
}

pub struct FeedbackDialog {
    draft: Option<FeedbackDraft>,
    view: DialogView,
    comment_focused: bool,
    pending_capture: Option<ScreenshotPermission>,
    status: &'static str,
    export_buffer: [u8; 1024],
    export_length: usize,
}

impl FeedbackDialog {
    pub const fn new() -> Self {
        Self {
            draft: None,
            view: DialogView::Compose,
            comment_focused: false,
            pending_capture: None,
            status: "",
            export_buffer: [0; 1024],
            export_length: 0,
        }
    }

    pub fn open(&mut self, context: FeedbackContext) {
        self.draft = Some(FeedbackDraft::new(
            context,
            crate::feedback::FeedbackCategory::BugReport,
        ));
        self.view = DialogView::Compose;
        self.comment_focused = false;
        self.pending_capture = None;
        self.status = "";
        self.export_length = 0;
    }

    pub fn close(&mut self) {
        self.draft = None;
        self.view = DialogView::Compose;
        self.pending_capture = None;
        self.comment_focused = false;
    }

    pub fn load_draft(&mut self, draft: FeedbackDraft) {
        self.draft = Some(draft);
        self.view = DialogView::Compose;
        self.comment_focused = false;
        self.status = "";
    }

    pub const fn is_open(&self) -> bool {
        self.draft.is_some()
    }

    pub fn exported_text(&self) -> Option<&str> {
        (self.export_length != 0)
            .then(|| core::str::from_utf8(&self.export_buffer[..self.export_length]).ok())
            .flatten()
    }

    pub fn handle_key(&mut self, code: u16) -> FeedbackAction {
        if !self.is_open() {
            return FeedbackAction::None;
        }
        if code == input::KEY_ESCAPE {
            match self.view {
                DialogView::Compose => return FeedbackAction::Close,
                DialogView::ScreenshotConsent => self.view = DialogView::Compose,
                DialogView::Center | DialogView::Report(_) => self.view = DialogView::Compose,
            }
            return FeedbackAction::None;
        }
        if self.view != DialogView::Compose || !self.comment_focused {
            return FeedbackAction::None;
        }
        let Some(draft) = self.draft.as_mut() else {
            return FeedbackAction::None;
        };
        let result = if code == input::KEY_BACKSPACE {
            draft.comment_mut().backspace();
            return FeedbackAction::None;
        } else if code == input::KEY_ENTER {
            draft.comment_mut().push_newline()
        } else if (0x20..=0x7e).contains(&code) {
            draft.comment_mut().push_ascii(code as u8)
        } else {
            return FeedbackAction::None;
        };
        self.status = result.err().map_or("", FeedbackError::message);
        FeedbackAction::None
    }

    pub fn pointer_down(
        &mut self,
        x: i32,
        y: i32,
        screen_width: usize,
        screen_height: usize,
        center: &DesktopFeedbackCenter,
    ) -> FeedbackAction {
        let rect = dialog_rect(screen_width, screen_height);
        if x < rect.x
            || y < rect.y
            || x >= rect.x + rect.width as i32
            || y >= rect.y + rect.height as i32
        {
            return FeedbackAction::Close;
        }
        let local_x = x - rect.x;
        let local_y = y - rect.y;
        match self.view {
            DialogView::Compose => {
                let category_step = category_spacing(rect);
                if (70..70 + category_step * 5).contains(&local_y) {
                    if let Some(draft) = self.draft.as_mut() {
                        let index = ((local_y - 70) / category_step) as usize;
                        if let Some(category) =
                            crate::feedback::FeedbackCategory::ALL.get(index).copied()
                        {
                            draft.set_category(category);
                        }
                    }
                    return FeedbackAction::None;
                }
                let (comment_top, comment_bottom, screenshot_top, screenshot_bottom) =
                    compose_vertical_bounds(rect);
                self.comment_focused = (comment_top..comment_bottom).contains(&local_y);
                if (screenshot_top..screenshot_bottom).contains(&local_y) {
                    self.view = DialogView::ScreenshotConsent;
                    return FeedbackAction::None;
                }
                if local_y >= rect.height as i32 - 34 {
                    let button_width = (rect.width as i32).saturating_sub(24) / 4;
                    let button = ((local_x - 12) / button_width.max(1)).clamp(0, 3);
                    return match button {
                        0 => self
                            .draft
                            .map_or(FeedbackAction::None, FeedbackAction::Submit),
                        1 => self
                            .draft
                            .map_or(FeedbackAction::None, FeedbackAction::SaveDraft),
                        2 => {
                            self.view = DialogView::Center;
                            FeedbackAction::None
                        }
                        _ => FeedbackAction::Close,
                    };
                }
            }
            DialogView::ScreenshotConsent => {
                if local_y >= rect.height as i32 - 38 {
                    let button_width = (rect.width as i32 - 24) / 4;
                    let allow = local_x < 12 + button_width;
                    self.view = DialogView::Compose;
                    if allow {
                        match ScreenshotPermission::confirm(true) {
                            Ok(permission) => self.pending_capture = Some(permission),
                            Err(error) => self.status = error.message(),
                        }
                    }
                }
            }
            DialogView::Center => {
                if local_y >= rect.height as i32 - 34 {
                    self.view = DialogView::Compose;
                    return FeedbackAction::None;
                }
                let mut row = 0usize;
                for (index, _) in center.reports().enumerate() {
                    if (54 + row as i32 * 20..74 + row as i32 * 20).contains(&local_y) {
                        self.view = DialogView::Report(index);
                        return FeedbackAction::None;
                    }
                    row += 1;
                }
                for index in 0..center.drafts().count() {
                    if (54 + row as i32 * 20..74 + row as i32 * 20).contains(&local_y) {
                        if local_x >= rect.width as i32 - 56 {
                            return FeedbackAction::RemoveDraft(index);
                        }
                        return FeedbackAction::LoadDraft(index);
                    }
                    row += 1;
                }
            }
            DialogView::Report(_) => {
                if local_y >= rect.height as i32 - 34 {
                    if local_x < 12 + (rect.width as i32 - 24) / 4 {
                        self.export_length = 0;
                        if let DialogView::Report(index) = self.view {
                            if let Some(report) = center.reports().nth(index) {
                                match center.export_text(report.id(), &mut self.export_buffer) {
                                    Ok(length) => {
                                        self.export_length = length;
                                        self.status = "Report text prepared for local export.";
                                    }
                                    Err(error) => self.status = error.message(),
                                }
                            }
                        }
                    } else {
                        self.view = DialogView::Center;
                    }
                }
            }
        }
        FeedbackAction::None
    }

    pub fn set_status(&mut self, status: &'static str) {
        self.status = status;
    }

    pub fn render<T: RasterTarget>(
        &mut self,
        target: &mut T,
        theme: &Theme,
        center: &DesktopFeedbackCenter,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        if let Some(permission) = self.pending_capture.take() {
            if let Some(draft) = self.draft.as_mut() {
                match draft.capture_screenshot(permission, target) {
                    Ok(()) => self.status = "Screenshot attached. Review it before submission.",
                    Err(error) => self.status = error.message(),
                }
            }
        }
        let rect = dialog_rect(target.width(), target.height());
        drawing::draw_shadow(target, rect, 9, theme.shadow)?;
        drawing::draw_rounded_rect(target, rect, 8, Color::rgb(227, 239, 246), true)?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(rect.x + 2, rect.y + 2, rect.width.saturating_sub(4), 31),
            6,
            theme.active_title,
            true,
        )?;
        let title = match self.view {
            DialogView::Compose => "SEND FEEDBACK",
            DialogView::ScreenshotConsent => "SCREENSHOT PERMISSION",
            DialogView::Center => "FEEDBACK CENTER",
            DialogView::Report(_) => "FEEDBACK REPORT",
        };
        draw_text(
            target,
            font,
            title,
            rect.x + 14,
            rect.y + 14,
            Color::WHITE,
            TextAlign::Left,
        )?;
        match self.view {
            DialogView::Compose => self.render_compose(target, rect, theme, font)?,
            DialogView::ScreenshotConsent => self.render_consent(target, rect, theme, font)?,
            DialogView::Center => self.render_center(target, rect, theme, center, font)?,
            DialogView::Report(index) => {
                self.render_report(target, rect, theme, center, index, font)?
            }
        }
        if !self.status.is_empty() {
            draw_text(
                target,
                font,
                self.status,
                rect.x + 12,
                rect.y + rect.height as i32 - 48,
                theme.text,
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    fn render_compose<T: RasterTarget>(
        &self,
        target: &mut T,
        rect: Rect,
        theme: &Theme,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        let Some(draft) = self.draft else {
            return Ok(());
        };
        let context = draft.context();
        draw_text(
            target,
            font,
            context.application().application_name(),
            rect.x + 12,
            rect.y + 43,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            context.window_title(),
            rect.x + 12,
            rect.y + 53,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "VERSION",
            rect.x + 12,
            rect.y + 63,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            context.nepos_version(),
            rect.x + 58,
            rect.y + 63,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "BUILD",
            rect.x + 136,
            rect.y + 63,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            context.build_number(),
            rect.x + 166,
            rect.y + 63,
            theme.text,
            TextAlign::Left,
        )?;
        let spacing = category_spacing(rect);
        for (index, category) in crate::feedback::FeedbackCategory::ALL.iter().enumerate() {
            let y = rect.y + 70 + index as i32 * spacing;
            drawing::draw_rounded_rect(
                target,
                Rect::new(rect.x + 12, y, 10, 10),
                5,
                if draft.category() == *category {
                    theme.accent
                } else {
                    Color::rgb(250, 252, 253)
                },
                true,
            )?;
            draw_text(
                target,
                font,
                category_display_label(*category),
                rect.x + 30,
                y + 7,
                theme.text,
                TextAlign::Left,
            )?;
        }
        let compact = rect.height < 300;
        let (comment_label_y, comment_top, comment_height, comment_line_step, screenshot_y) =
            if compact {
                (130, 136, 46, 9, 194)
            } else {
                (154, 160, 68, 10, 243)
            };
        draw_text(
            target,
            font,
            "COMMENT (ANONYMOUS; DO NOT INCLUDE PASSWORDS)",
            rect.x + 12,
            rect.y + comment_label_y,
            theme.text,
            TextAlign::Left,
        )?;
        drawing::draw_rounded_rect(
            target,
            Rect::new(
                rect.x + 10,
                rect.y + comment_top,
                rect.width.saturating_sub(20),
                comment_height,
            ),
            4,
            if self.comment_focused {
                Color::WHITE
            } else {
                Color::rgb(245, 249, 251)
            },
            true,
        )?;
        let comment_value = draft.comment();
        let comment = comment_value.as_str();
        for (line, text) in comment.lines().take(5).enumerate() {
            draw_text(
                target,
                font,
                text,
                rect.x + 16,
                rect.y + comment_top + 12 + line as i32 * comment_line_step,
                theme.text,
                TextAlign::Left,
            )?;
        }
        let screenshot_status = if draft.screenshot().is_some() {
            "SCREENSHOT ATTACHED"
        } else {
            "ATTACH SCREENSHOT (OPTIONAL)"
        };
        draw_text(
            target,
            font,
            screenshot_status,
            rect.x + 12,
            rect.y + screenshot_y,
            theme.text,
            TextAlign::Left,
        )?;
        self.render_buttons(
            target,
            rect,
            theme,
            &["SUBMIT", "SAVE DRAFT", "REPORTS", "CANCEL"],
            font,
        )
    }

    fn render_consent<T: RasterTarget>(
        &self,
        target: &mut T,
        rect: Rect,
        theme: &Theme,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        draw_text(
            target,
            font,
            "Screenshots can contain private information.",
            rect.x + 12,
            rect.y + 72,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "NepOS will capture only after you choose Attach.",
            rect.x + 12,
            rect.y + 90,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "The image stays local unless you submit it.",
            rect.x + 12,
            rect.y + 108,
            theme.text,
            TextAlign::Left,
        )?;
        self.render_buttons(target, rect, theme, &["ATTACH", "CANCEL", "", ""], font)
    }

    fn render_center<T: RasterTarget>(
        &self,
        target: &mut T,
        rect: Rect,
        theme: &Theme,
        center: &DesktopFeedbackCenter,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        let mut row = 0;
        for report in center.reports() {
            let y = rect.y + 54 + row * 20;
            drawing::draw_rounded_rect(
                target,
                Rect::new(rect.x + 8, y, rect.width.saturating_sub(16), 18),
                3,
                Color::rgb(246, 250, 252),
                true,
            )?;
            let draft = report.draft();
            draw_text(
                target,
                font,
                report_label(report),
                rect.x + 14,
                y + 11,
                theme.text,
                TextAlign::Left,
            )?;
            draw_text(
                target,
                font,
                category_display_label(draft.category()),
                rect.x + 132,
                y + 11,
                theme.text,
                TextAlign::Left,
            )?;
            draw_text(
                target,
                font,
                draft.context().application().application_name(),
                rect.x + 270,
                y + 11,
                theme.text,
                TextAlign::Left,
            )?;
            row += 1;
        }
        for (index, draft) in center.drafts().enumerate() {
            self.render_center_row(
                target,
                rect,
                theme,
                54 + row * 20,
                draft_label(index, draft),
                font,
            )?;
            draw_text(
                target,
                font,
                "X",
                rect.x + rect.width as i32 - 29,
                rect.y + 61 + row as i32 * 20,
                theme.text,
                TextAlign::Left,
            )?;
            row += 1;
        }
        if row == 0 {
            draw_text(
                target,
                font,
                "No reports or drafts saved on this boot.",
                rect.x + 12,
                rect.y + 64,
                theme.text,
                TextAlign::Left,
            )?;
        }
        self.render_buttons(target, rect, theme, &["BACK", "", "", ""], font)
    }

    fn render_report<T: RasterTarget>(
        &self,
        target: &mut T,
        rect: Rect,
        theme: &Theme,
        center: &DesktopFeedbackCenter,
        index: usize,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        let Some(report) = center.reports().nth(index) else {
            return Ok(());
        };
        let draft = report.draft();
        let context = draft.context();
        let comment = draft.comment();
        let lines = [
            report_label(report),
            context.application().application_name(),
            context.window_title(),
            category_display_label(draft.category()),
            "VERSION",
        ];
        for (index, line) in lines.iter().enumerate() {
            draw_text(
                target,
                font,
                line,
                rect.x + 12,
                rect.y + 52 + index as i32 * 18,
                theme.text,
                TextAlign::Left,
            )?;
        }
        draw_text(
            target,
            font,
            context.nepos_version(),
            rect.x + 62,
            rect.y + 52 + 4 * 18,
            theme.text,
            TextAlign::Left,
        )?;
        draw_text(
            target,
            font,
            "COMMENT",
            rect.x + 12,
            rect.y + 52 + 5 * 18,
            theme.text,
            TextAlign::Left,
        )?;
        for (index, line) in comment.as_str().lines().take(3).enumerate() {
            draw_text(
                target,
                font,
                line,
                rect.x + 12,
                rect.y + 52 + 6 * 18 + index as i32 * 12,
                theme.text,
                TextAlign::Left,
            )?;
        }
        let screenshot = if draft.screenshot().is_some() {
            "SCREENSHOT ATTACHED"
        } else {
            "NO SCREENSHOT"
        };
        draw_text(
            target,
            font,
            screenshot,
            rect.x + 12,
            rect.y + 153,
            theme.text,
            TextAlign::Left,
        )?;
        self.render_buttons(target, rect, theme, &["EXPORT TEXT", "BACK", "", ""], font)
    }

    fn render_center_row<T: RasterTarget>(
        &self,
        target: &mut T,
        rect: Rect,
        theme: &Theme,
        y: i32,
        text: &str,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        drawing::draw_rounded_rect(
            target,
            Rect::new(rect.x + 8, rect.y + y, rect.width.saturating_sub(16), 18),
            3,
            Color::rgb(246, 250, 252),
            true,
        )?;
        draw_text(
            target,
            font,
            text,
            rect.x + 14,
            rect.y + y + 11,
            theme.text,
            TextAlign::Left,
        )
    }

    fn render_buttons<T: RasterTarget>(
        &self,
        target: &mut T,
        rect: Rect,
        theme: &Theme,
        labels: &[&str; 4],
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        let top = rect.y + rect.height as i32 - 34;
        let total_width = rect.width as i32 - 24;
        let button_width = total_width / 4;
        for (index, label) in labels.iter().enumerate() {
            if label.is_empty() {
                continue;
            }
            let button = Rect::new(
                rect.x + 12 + index as i32 * button_width,
                top,
                button_width.saturating_sub(5) as u32,
                23,
            );
            drawing::draw_rounded_rect(target, button, 4, Color::rgb(213, 230, 239), true)?;
            draw_text(
                target,
                font,
                label,
                button.x + button.width as i32 / 2,
                button.y + 15,
                theme.text,
                TextAlign::Center,
            )?;
        }
        Ok(())
    }
}

impl Default for FeedbackDialog {
    fn default() -> Self {
        Self::new()
    }
}

fn dialog_rect(screen_width: usize, screen_height: usize) -> Rect {
    let width = screen_width.min(FEEDBACK_WIDTH).max(1);
    let height = screen_height.min(FEEDBACK_HEIGHT).max(1);
    Rect::new(
        (screen_width.saturating_sub(width) / 2) as i32,
        (screen_height.saturating_sub(height) / 2) as i32,
        width as u32,
        height as u32,
    )
}

fn category_spacing(rect: Rect) -> i32 {
    if rect.height < 300 {
        12
    } else {
        16
    }
}

fn compose_vertical_bounds(rect: Rect) -> (i32, i32, i32, i32) {
    if rect.height < 300 {
        (136, 182, 184, 204)
    } else {
        (160, 228, 232, 254)
    }
}

fn report_label(report: FeedbackReport) -> &'static str {
    match report.status() {
        FeedbackStatus::SavedLocally => "SAVED LOCALLY",
        FeedbackStatus::Submitted => "SUBMITTED",
        FeedbackStatus::SubmissionFailed => "SUBMISSION FAILED (SAVED LOCALLY)",
    }
}

fn category_display_label(category: crate::feedback::FeedbackCategory) -> &'static str {
    match category {
        crate::feedback::FeedbackCategory::UiDesignFeedback => "UI DESIGN FEEDBACK",
        _ => category.label(),
    }
}

fn draft_label(_: usize, draft: FeedbackDraft) -> &'static str {
    match draft.category() {
        crate::feedback::FeedbackCategory::BugReport => "DRAFT - BUG REPORT",
        crate::feedback::FeedbackCategory::FeatureSuggestion => "DRAFT - FEATURE SUGGESTION",
        crate::feedback::FeedbackCategory::UiDesignFeedback => "DRAFT - UI/DESIGN FEEDBACK",
        crate::feedback::FeedbackCategory::PerformanceFeedback => "DRAFT - PERFORMANCE FEEDBACK",
        crate::feedback::FeedbackCategory::GeneralComment => "DRAFT - GENERAL COMMENT",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        build_info::{BuildChannel, BuildMetadata},
        desktop::{theme::Theme, window::AppId},
        feedback::{FeedbackApplication, FeedbackCategory},
        graphics::{color::PixelFormat, surface::Surface},
    };

    fn context() -> FeedbackContext {
        FeedbackContext::new(
            FeedbackApplication::from_builtin(AppId::Files),
            AppId::Files.title(),
            BuildMetadata {
                version: "0.1.0",
                channel: BuildChannel::Beta,
                build_number: "test",
            },
        )
        .unwrap()
    }

    #[test]
    fn category_comment_and_cancel_controls_work() {
        let mut dialog = FeedbackDialog::new();
        dialog.open(context());
        let center = DesktopFeedbackCenter::new(true);
        let rect = dialog_rect(640, 480);
        dialog.pointer_down(rect.x + 20, rect.y + 70 + 16 + 1, 640, 480, &center);
        assert_eq!(
            dialog.draft.unwrap().category(),
            FeedbackCategory::FeatureSuggestion
        );
        dialog.pointer_down(rect.x + 30, rect.y + 180, 640, 480, &center);
        dialog.handle_key(b'x' as u16);
        dialog.handle_key(crate::desktop::input::KEY_ENTER);
        dialog.handle_key(b'y' as u16);
        let comment = dialog.draft.unwrap().comment();
        assert_eq!(comment.as_str(), "x\ny");
        match dialog.pointer_down(
            rect.x + 20,
            rect.y + rect.height as i32 - 20,
            640,
            480,
            &center,
        ) {
            FeedbackAction::Submit(draft) => assert_eq!(draft.comment().as_str(), "x\ny"),
            other => panic!("expected submit action, got {other:?}"),
        }
        assert_eq!(
            dialog.pointer_down(-1, -1, 640, 480, &center),
            FeedbackAction::Close
        );
    }

    #[test]
    fn screenshot_capture_waits_for_explicit_consent_and_creates_bounded_bmp() {
        let mut dialog = FeedbackDialog::new();
        dialog.open(context());
        let center = DesktopFeedbackCenter::new(true);
        let rect = dialog_rect(320, 240);
        dialog.pointer_down(rect.x + 20, rect.y + 194, 320, 240, &center);
        assert!(dialog.draft.unwrap().screenshot().is_none());
        dialog.pointer_down(
            rect.x + 20,
            rect.y + rect.height as i32 - 20,
            320,
            240,
            &center,
        );
        assert!(dialog.draft.unwrap().screenshot().is_none());

        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut pixels = vec![0; 320 * 240 * 4];
        let mut target = Surface::new(&mut pixels, 320, 240, 320 * 4, format).unwrap();
        let font = FontManager::new(crate::desktop::theme::ThemeKind::Aero);
        dialog
            .render(&mut target, &Theme::nepos_vienna_aero(), &center, &font)
            .unwrap();
        let draft = dialog.draft.unwrap();
        let screenshot = draft.screenshot().unwrap();
        assert_eq!(screenshot.bytes().get(..2), Some(b"BM".as_slice()));
        assert!(screenshot.bytes().len() <= crate::feedback::MAX_FEEDBACK_SCREENSHOT_BYTES);
        assert_eq!(
            i32::from_le_bytes(screenshot.bytes()[18..22].try_into().unwrap()),
            72
        );
    }
}
