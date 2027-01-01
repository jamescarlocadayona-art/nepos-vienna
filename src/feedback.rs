use core::fmt::{self, Write};

use crate::{
    build_info::BuildMetadata, desktop::window::AppId, graphics::surface::RasterTarget,
    services::BoundedText,
};

pub const MAX_FEEDBACK_COMMENT_BYTES: usize = 512;
pub const MAX_FEEDBACK_WINDOW_TITLE_BYTES: usize = 64;
pub const MAX_FEEDBACK_SCREENSHOT_WIDTH: usize = 96;
pub const MAX_FEEDBACK_SCREENSHOT_HEIGHT: usize = 54;
pub const MAX_FEEDBACK_SCREENSHOT_BYTES: usize = 15_606;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedbackError {
    Disabled,
    ApplicationNotEligible,
    InvalidWindowTitle,
    EmptyComment,
    CommentTooLong,
    InvalidComment,
    ScreenshotPermissionRequired,
    InvalidScreenshot,
    ScreenshotTooLarge,
    CapacityReached,
    NotFound,
    BufferTooSmall,
    IdentifierExhausted,
    SubmissionFailed,
}

impl FeedbackError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::Disabled => "Feedback is disabled in Settings.",
            Self::ApplicationNotEligible => "This application is not registered by NepOS.",
            Self::InvalidWindowTitle => "The window title could not be recorded.",
            Self::EmptyComment => "Enter a comment before continuing.",
            Self::CommentTooLong => "The comment exceeds the 512-byte limit.",
            Self::InvalidComment => "The comment contains unsupported characters.",
            Self::ScreenshotPermissionRequired => "Screenshot permission was not granted.",
            Self::InvalidScreenshot => "The screenshot format is invalid.",
            Self::ScreenshotTooLarge => "The screenshot exceeds the size limit.",
            Self::CapacityReached => "Feedback storage is full.",
            Self::NotFound => "The requested feedback item was not found.",
            Self::BufferTooSmall => "The export buffer is too small.",
            Self::IdentifierExhausted => "No more feedback identifiers are available.",
            Self::SubmissionFailed => "Online submission failed; the report was retained locally.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedbackCategory {
    BugReport,
    FeatureSuggestion,
    UiDesignFeedback,
    PerformanceFeedback,
    GeneralComment,
}

impl FeedbackCategory {
    pub const ALL: [Self; 5] = [
        Self::BugReport,
        Self::FeatureSuggestion,
        Self::UiDesignFeedback,
        Self::PerformanceFeedback,
        Self::GeneralComment,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::BugReport => "Bug Report",
            Self::FeatureSuggestion => "Feature Suggestion",
            Self::UiDesignFeedback => "UI/Design Feedback",
            Self::PerformanceFeedback => "Performance Feedback",
            Self::GeneralComment => "General Comment",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ApplicationPublisher {
    NepOs,
    ThirdParty,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedbackApplication {
    application_id: u32,
    application_name: &'static str,
    publisher: ApplicationPublisher,
}

impl FeedbackApplication {
    pub fn from_builtin(app: AppId) -> Self {
        Self {
            application_id: app.application_id(),
            application_name: app.application_name(),
            publisher: ApplicationPublisher::NepOs,
        }
    }

    pub fn from_third_party(application_id: u32, application_name: &'static str) -> Self {
        Self {
            application_id,
            application_name,
            publisher: ApplicationPublisher::ThirdParty,
        }
    }

    pub const fn is_eligible(self) -> bool {
        matches!(self.publisher, ApplicationPublisher::NepOs) && self.application_id != 0
    }

    pub const fn application_id(self) -> u32 {
        self.application_id
    }

    pub const fn application_name(self) -> &'static str {
        self.application_name
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedbackContext {
    application: FeedbackApplication,
    window_title: BoundedText<MAX_FEEDBACK_WINDOW_TITLE_BYTES>,
    nepos_version: &'static str,
    build_number: &'static str,
}

impl FeedbackContext {
    pub fn new(
        application: FeedbackApplication,
        window_title: &str,
        metadata: BuildMetadata,
    ) -> Result<Self, FeedbackError> {
        if !application.is_eligible() {
            return Err(FeedbackError::ApplicationNotEligible);
        }
        let window_title =
            BoundedText::new(window_title).map_err(|_| FeedbackError::InvalidWindowTitle)?;
        Ok(Self {
            application,
            window_title,
            nepos_version: metadata.version,
            build_number: metadata.build_number,
        })
    }

    pub const fn application(self) -> FeedbackApplication {
        self.application
    }

    pub fn window_title(&self) -> &str {
        self.window_title.as_str()
    }

    pub const fn nepos_version(self) -> &'static str {
        self.nepos_version
    }

    pub const fn build_number(self) -> &'static str {
        self.build_number
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedbackComment {
    bytes: [u8; MAX_FEEDBACK_COMMENT_BYTES],
    len: usize,
}

impl FeedbackComment {
    pub const fn new() -> Self {
        Self {
            bytes: [0; MAX_FEEDBACK_COMMENT_BYTES],
            len: 0,
        }
    }

    pub fn parse(value: &str) -> Result<Self, FeedbackError> {
        if value.len() > MAX_FEEDBACK_COMMENT_BYTES {
            return Err(FeedbackError::CommentTooLong);
        }
        if value
            .chars()
            .any(|character| character.is_control() && character != '\n' && character != '\t')
        {
            return Err(FeedbackError::InvalidComment);
        }
        let mut comment = Self::new();
        comment.bytes[..value.len()].copy_from_slice(value.as_bytes());
        comment.len = value.len();
        Ok(comment)
    }

    pub fn as_str(&self) -> &str {
        // SAFETY: `parse` copies valid UTF-8 and editing methods preserve character boundaries.
        unsafe { core::str::from_utf8_unchecked(&self.bytes[..self.len]) }
    }

    pub const fn is_empty(self) -> bool {
        self.len == 0
    }

    pub fn push_ascii(&mut self, character: u8) -> Result<(), FeedbackError> {
        if !(b' '..=b'~').contains(&character) {
            return Err(FeedbackError::InvalidComment);
        }
        if self.len == MAX_FEEDBACK_COMMENT_BYTES {
            return Err(FeedbackError::CommentTooLong);
        }
        self.bytes[self.len] = character;
        self.len += 1;
        Ok(())
    }

    pub fn push_newline(&mut self) -> Result<(), FeedbackError> {
        if self.len == MAX_FEEDBACK_COMMENT_BYTES {
            return Err(FeedbackError::CommentTooLong);
        }
        self.bytes[self.len] = b'\n';
        self.len += 1;
        Ok(())
    }

    pub fn backspace(&mut self) {
        if self.len == 0 {
            return;
        }
        self.len -= 1;
        while self.len > 0 && self.bytes[self.len] & 0b1100_0000 == 0b1000_0000 {
            self.len -= 1;
        }
        self.bytes[self.len..].fill(0);
    }
}

impl Default for FeedbackComment {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct ScreenshotPermission {
    granted: bool,
}

impl ScreenshotPermission {
    pub fn confirm(explicitly_confirmed: bool) -> Result<Self, FeedbackError> {
        if explicitly_confirmed {
            Ok(Self { granted: true })
        } else {
            Err(FeedbackError::ScreenshotPermissionRequired)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedbackScreenshot {
    bytes: [u8; MAX_FEEDBACK_SCREENSHOT_BYTES],
    len: usize,
}

impl FeedbackScreenshot {
    pub fn from_bmp(permission: ScreenshotPermission, bmp: &[u8]) -> Result<Self, FeedbackError> {
        if !permission.granted {
            return Err(FeedbackError::ScreenshotPermissionRequired);
        }
        validate_bmp(bmp)?;
        if bmp.len() > MAX_FEEDBACK_SCREENSHOT_BYTES {
            return Err(FeedbackError::ScreenshotTooLarge);
        }
        let mut bytes = [0; MAX_FEEDBACK_SCREENSHOT_BYTES];
        bytes[..bmp.len()].copy_from_slice(bmp);
        Ok(Self {
            bytes,
            len: bmp.len(),
        })
    }

    pub fn capture<T: RasterTarget>(
        permission: ScreenshotPermission,
        target: &T,
    ) -> Result<Self, FeedbackError> {
        if !permission.granted || target.width() == 0 || target.height() == 0 {
            return Err(FeedbackError::ScreenshotPermissionRequired);
        }
        let (width, height) = scaled_dimensions(target.width(), target.height());
        let stride = width
            .checked_mul(3)
            .and_then(|bytes| bytes.checked_add(3))
            .map(|bytes| bytes & !3)
            .ok_or(FeedbackError::InvalidScreenshot)?;
        let length = 54usize
            .checked_add(
                stride
                    .checked_mul(height)
                    .ok_or(FeedbackError::InvalidScreenshot)?,
            )
            .ok_or(FeedbackError::InvalidScreenshot)?;
        if length > MAX_FEEDBACK_SCREENSHOT_BYTES {
            return Err(FeedbackError::ScreenshotTooLarge);
        }
        let mut bmp = [0; MAX_FEEDBACK_SCREENSHOT_BYTES];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&(length as u32).to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(width as i32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(-(height as i32)).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        bmp[34..38].copy_from_slice(&((stride * height) as u32).to_le_bytes());
        for y in 0..height {
            let source_y = (y as u128 * target.height() as u128 / height as u128) as usize;
            for x in 0..width {
                let source_x = (x as u128 * target.width() as u128 / width as u128) as usize;
                let color = target
                    .read_pixel(source_x, source_y)
                    .map_err(|_| FeedbackError::InvalidScreenshot)?;
                let pixel = 54 + y * stride + x * 3;
                bmp[pixel..pixel + 3].copy_from_slice(&[color.blue, color.green, color.red]);
            }
        }
        Self::from_bmp(permission, &bmp[..length])
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

fn scaled_dimensions(width: usize, height: usize) -> (usize, usize) {
    if width <= MAX_FEEDBACK_SCREENSHOT_WIDTH && height <= MAX_FEEDBACK_SCREENSHOT_HEIGHT {
        return (width, height);
    }
    if width as u128 * MAX_FEEDBACK_SCREENSHOT_HEIGHT as u128
        > height as u128 * MAX_FEEDBACK_SCREENSHOT_WIDTH as u128
    {
        (
            MAX_FEEDBACK_SCREENSHOT_WIDTH,
            ((height as u128 * MAX_FEEDBACK_SCREENSHOT_WIDTH as u128) / width as u128).max(1)
                as usize,
        )
    } else {
        (
            ((width as u128 * MAX_FEEDBACK_SCREENSHOT_HEIGHT as u128) / height as u128).max(1)
                as usize,
            MAX_FEEDBACK_SCREENSHOT_HEIGHT,
        )
    }
}

fn validate_bmp(bytes: &[u8]) -> Result<(), FeedbackError> {
    if bytes.len() < 54
        || bytes.get(..2) != Some(b"BM")
        || u32::from_le_bytes(
            bytes[14..18]
                .try_into()
                .map_err(|_| FeedbackError::InvalidScreenshot)?,
        ) < 40
    {
        return Err(FeedbackError::InvalidScreenshot);
    }
    let file_size = u32::from_le_bytes(
        bytes[2..6]
            .try_into()
            .map_err(|_| FeedbackError::InvalidScreenshot)?,
    ) as usize;
    let pixel_offset = u32::from_le_bytes(
        bytes[10..14]
            .try_into()
            .map_err(|_| FeedbackError::InvalidScreenshot)?,
    ) as usize;
    let width = i32::from_le_bytes(
        bytes[18..22]
            .try_into()
            .map_err(|_| FeedbackError::InvalidScreenshot)?,
    );
    let height = i32::from_le_bytes(
        bytes[22..26]
            .try_into()
            .map_err(|_| FeedbackError::InvalidScreenshot)?,
    );
    let bits = u16::from_le_bytes(
        bytes[28..30]
            .try_into()
            .map_err(|_| FeedbackError::InvalidScreenshot)?,
    );
    let compression = u32::from_le_bytes(
        bytes[30..34]
            .try_into()
            .map_err(|_| FeedbackError::InvalidScreenshot)?,
    );
    let width = width.unsigned_abs() as usize;
    let height = height.unsigned_abs() as usize;
    if width == 0
        || height == 0
        || width > MAX_FEEDBACK_SCREENSHOT_WIDTH
        || height > MAX_FEEDBACK_SCREENSHOT_HEIGHT
        || bits != 24
        || compression != 0
    {
        return Err(FeedbackError::InvalidScreenshot);
    }
    let row = width
        .checked_mul(3)
        .and_then(|bytes| bytes.checked_add(3))
        .map(|bytes| bytes & !3)
        .ok_or(FeedbackError::InvalidScreenshot)?;
    let required = pixel_offset
        .checked_add(
            row.checked_mul(height)
                .ok_or(FeedbackError::InvalidScreenshot)?,
        )
        .ok_or(FeedbackError::InvalidScreenshot)?;
    if pixel_offset < 54 || file_size != bytes.len() || required > bytes.len() {
        return Err(FeedbackError::InvalidScreenshot);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedbackDraft {
    context: FeedbackContext,
    category: FeedbackCategory,
    comment: FeedbackComment,
    screenshot: Option<FeedbackScreenshot>,
}

impl FeedbackDraft {
    pub fn new(context: FeedbackContext, category: FeedbackCategory) -> Self {
        Self {
            context,
            category,
            comment: FeedbackComment::new(),
            screenshot: None,
        }
    }

    pub const fn context(self) -> FeedbackContext {
        self.context
    }

    pub const fn category(self) -> FeedbackCategory {
        self.category
    }

    pub const fn comment(self) -> FeedbackComment {
        self.comment
    }

    pub fn set_comment(&mut self, comment: FeedbackComment) {
        self.comment = comment;
    }

    pub fn comment_mut(&mut self) -> &mut FeedbackComment {
        &mut self.comment
    }

    pub fn set_category(&mut self, category: FeedbackCategory) {
        self.category = category;
    }

    pub fn attach_screenshot(
        &mut self,
        permission: ScreenshotPermission,
        bmp: &[u8],
    ) -> Result<(), FeedbackError> {
        self.screenshot = Some(FeedbackScreenshot::from_bmp(permission, bmp)?);
        Ok(())
    }

    pub fn capture_screenshot<T: RasterTarget>(
        &mut self,
        permission: ScreenshotPermission,
        target: &T,
    ) -> Result<(), FeedbackError> {
        self.screenshot = Some(FeedbackScreenshot::capture(permission, target)?);
        Ok(())
    }

    pub fn remove_screenshot(&mut self) {
        self.screenshot = None;
    }

    pub fn screenshot(&self) -> Option<&FeedbackScreenshot> {
        self.screenshot.as_ref()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedbackId(u64);

impl FeedbackId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedbackStatus {
    SavedLocally,
    Submitted,
    SubmissionFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedbackReport {
    id: FeedbackId,
    draft: FeedbackDraft,
    status: FeedbackStatus,
}

impl FeedbackReport {
    pub const fn id(self) -> FeedbackId {
        self.id
    }

    pub const fn draft(self) -> FeedbackDraft {
        self.draft
    }

    pub const fn status(self) -> FeedbackStatus {
        self.status
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedbackBackendError {
    NotConfigured,
    NetworkUnavailable,
    Rejected,
}

pub trait FeedbackBackend {
    fn submit(&mut self, report: &FeedbackReport) -> Result<(), FeedbackBackendError>;
}

pub struct FeedbackCenter<const REPORTS: usize, const DRAFTS: usize> {
    enabled: bool,
    reports: [Option<FeedbackReport>; REPORTS],
    report_count: usize,
    drafts: [Option<FeedbackDraft>; DRAFTS],
    draft_count: usize,
    next_id: u64,
}

impl<const REPORTS: usize, const DRAFTS: usize> FeedbackCenter<REPORTS, DRAFTS> {
    pub const fn new(enabled: bool) -> Self {
        Self {
            enabled,
            reports: [None; REPORTS],
            report_count: 0,
            drafts: [None; DRAFTS],
            draft_count: 0,
            next_id: 1,
        }
    }

    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn save_draft(&mut self, draft: FeedbackDraft) -> Result<(), FeedbackError> {
        self.require_enabled()?;
        if draft.comment.is_empty() {
            return Err(FeedbackError::EmptyComment);
        }
        if let Some(slot) = self.drafts[..self.draft_count]
            .iter_mut()
            .find(|slot| slot.is_some_and(|existing| existing.context == draft.context))
        {
            *slot = Some(draft);
            return Ok(());
        }
        if self.draft_count == DRAFTS {
            return Err(FeedbackError::CapacityReached);
        }
        self.drafts[self.draft_count] = Some(draft);
        self.draft_count += 1;
        Ok(())
    }

    pub fn remove_draft(&mut self, index: usize) -> Result<FeedbackDraft, FeedbackError> {
        if index >= self.draft_count {
            return Err(FeedbackError::NotFound);
        }
        let draft = self.drafts[index].take().ok_or(FeedbackError::NotFound)?;
        for position in index..self.draft_count - 1 {
            self.drafts[position] = self.drafts[position + 1];
        }
        self.draft_count -= 1;
        self.drafts[self.draft_count] = None;
        Ok(draft)
    }

    pub fn drafts(&self) -> impl Iterator<Item = FeedbackDraft> + '_ {
        self.drafts[..self.draft_count].iter().flatten().copied()
    }

    pub fn reports(&self) -> impl Iterator<Item = FeedbackReport> + '_ {
        self.reports[..self.report_count].iter().flatten().copied()
    }

    pub fn submit(
        &mut self,
        draft: FeedbackDraft,
        backend: Option<&mut dyn FeedbackBackend>,
    ) -> Result<FeedbackId, FeedbackError> {
        self.require_enabled()?;
        if draft.comment.is_empty() {
            return Err(FeedbackError::EmptyComment);
        }
        if self.report_count == REPORTS {
            return Err(FeedbackError::CapacityReached);
        }
        let id = FeedbackId(self.next_id);
        self.next_id =
            id.0.checked_add(1)
                .ok_or(FeedbackError::IdentifierExhausted)?;
        let mut report = FeedbackReport {
            id,
            draft,
            status: FeedbackStatus::SavedLocally,
        };
        let result = if let Some(backend) = backend {
            match backend.submit(&report) {
                Ok(()) => {
                    report.status = FeedbackStatus::Submitted;
                    Ok(())
                }
                Err(_) => {
                    report.status = FeedbackStatus::SubmissionFailed;
                    Err(FeedbackError::SubmissionFailed)
                }
            }
        } else {
            Ok(())
        };
        self.reports[self.report_count] = Some(report);
        self.report_count += 1;
        result.map(|()| id)
    }

    pub fn submit_offline(&mut self, draft: FeedbackDraft) -> Result<FeedbackId, FeedbackError> {
        self.submit(draft, None)
    }

    pub fn export_text(&self, id: FeedbackId, output: &mut [u8]) -> Result<usize, FeedbackError> {
        let report = self
            .reports()
            .find(|report| report.id == id)
            .ok_or(FeedbackError::NotFound)?;
        let mut writer = SliceWriter {
            output,
            position: 0,
            overflowed: false,
        };
        let context = report.draft.context;
        let _ = writeln!(
            writer,
            "NepOS Feedback {}\nApplication: {} ({})\nWindow: {}\nVersion: {}\nBuild: {}\nCategory: {}\nStatus: {:?}\nAnonymous: yes\nComment:\n{}",
            id.get(),
            context.application.application_name,
            context.application.application_id,
            context.window_title(),
            context.nepos_version,
            context.build_number,
            report.draft.category.label(),
            report.status,
            report.draft.comment.as_str()
        );
        if writer.overflowed {
            Err(FeedbackError::BufferTooSmall)
        } else {
            Ok(writer.position)
        }
    }

    fn require_enabled(&self) -> Result<(), FeedbackError> {
        if self.enabled {
            Ok(())
        } else {
            Err(FeedbackError::Disabled)
        }
    }
}

struct SliceWriter<'a> {
    output: &'a mut [u8],
    position: usize,
    overflowed: bool,
}

impl Write for SliceWriter<'_> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let Some(end) = self.position.checked_add(value.len()) else {
            self.overflowed = true;
            return Err(fmt::Error);
        };
        if end > self.output.len() {
            self.overflowed = true;
            return Err(fmt::Error);
        }
        self.output[self.position..end].copy_from_slice(value.as_bytes());
        self.position = end;
        Ok(())
    }
}

impl<const REPORTS: usize, const DRAFTS: usize> Default for FeedbackCenter<REPORTS, DRAFTS> {
    fn default() -> Self {
        Self::new(BuildMetadata::current().channel == crate::build_info::BuildChannel::Beta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> FeedbackContext {
        FeedbackContext::new(
            FeedbackApplication::from_builtin(AppId::Files),
            AppId::Files.title(),
            BuildMetadata {
                version: "0.1.0",
                channel: crate::build_info::BuildChannel::Beta,
                build_number: "test-12",
            },
        )
        .unwrap()
    }

    fn draft(text: &str) -> FeedbackDraft {
        let mut draft = FeedbackDraft::new(context(), FeedbackCategory::BugReport);
        draft.set_comment(FeedbackComment::parse(text).unwrap());
        draft
    }

    #[test]
    fn only_trusted_builtin_registration_is_eligible() {
        assert!(FeedbackApplication::from_builtin(AppId::Settings).is_eligible());
        let external = FeedbackApplication::from_third_party(77, "Microsoft Office");
        assert!(!external.is_eligible());
        assert_eq!(
            FeedbackContext::new(external, "Document", BuildMetadata::current()),
            Err(FeedbackError::ApplicationNotEligible)
        );
    }

    #[test]
    fn offline_reports_are_anonymous_bounded_and_exportable() {
        let mut center = FeedbackCenter::<2, 2>::new(true);
        let draft = draft("Explorer failed.\nPlease investigate.");
        let id = center.submit_offline(draft).unwrap();
        let report = center.reports().next().unwrap();
        assert_eq!(report.id(), id);
        assert_eq!(report.status(), FeedbackStatus::SavedLocally);
        let mut output = [0; 1024];
        let length = center.export_text(id, &mut output).unwrap();
        let text = core::str::from_utf8(&output[..length]).unwrap();
        assert!(text.contains("Anonymous: yes"));
        assert!(text.contains("Version: 0.1.0"));
        assert!(text.contains("Build: test-12"));
        assert!(text.contains("Explorer failed."));
    }

    #[test]
    fn screenshot_requires_explicit_permission_and_valid_bmp() {
        let mut draft = draft("Layout issue");
        assert_eq!(
            ScreenshotPermission::confirm(false),
            Err(FeedbackError::ScreenshotPermissionRequired)
        );
        let permission = ScreenshotPermission::confirm(true).unwrap();
        assert_eq!(
            draft.attach_screenshot(permission, b"not an image"),
            Err(FeedbackError::InvalidScreenshot)
        );
        let bmp = tiny_bmp();
        draft
            .attach_screenshot(ScreenshotPermission::confirm(true).unwrap(), &bmp)
            .unwrap();
        assert_eq!(draft.screenshot().unwrap().bytes(), bmp);
        draft.remove_screenshot();
        assert!(draft.screenshot().is_none());
    }

    #[test]
    fn disabled_center_and_submission_errors_are_reported_and_retained() {
        let mut center = FeedbackCenter::<2, 1>::new(false);
        assert_eq!(
            center.submit(draft("offline"), None),
            Err(FeedbackError::Disabled)
        );
        center.set_enabled(true);
        let mut backend = StubBackend { fail: true };
        assert_eq!(
            center.submit(draft("server error"), Some(&mut backend)),
            Err(FeedbackError::SubmissionFailed)
        );
        assert_eq!(
            center.reports().next().unwrap().status(),
            FeedbackStatus::SubmissionFailed
        );
    }

    #[test]
    fn feedback_categories_include_the_requested_options() {
        assert_eq!(FeedbackCategory::ALL.len(), 5);
        assert_eq!(
            FeedbackCategory::UiDesignFeedback.label(),
            "UI/Design Feedback"
        );
        assert_eq!(
            FeedbackCategory::PerformanceFeedback.label(),
            "Performance Feedback"
        );
    }

    #[test]
    fn default_enablement_tracks_beta_build_channel() {
        let center = FeedbackCenter::<1, 1>::default();
        assert_eq!(
            center.enabled(),
            BuildMetadata::current().channel == crate::build_info::BuildChannel::Beta
        );
    }

    struct StubBackend {
        fail: bool,
    }

    impl FeedbackBackend for StubBackend {
        fn submit(&mut self, _: &FeedbackReport) -> Result<(), FeedbackBackendError> {
            if self.fail {
                Err(FeedbackBackendError::NetworkUnavailable)
            } else {
                Ok(())
            }
        }
    }

    fn tiny_bmp() -> [u8; 58] {
        let mut bmp = [0; 58];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&58u32.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&1i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&1i32.to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        bmp[34..38].copy_from_slice(&4u32.to_le_bytes());
        bmp
    }
}
