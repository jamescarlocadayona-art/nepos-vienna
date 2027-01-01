pub mod composition;
pub mod explorer;
pub mod feedback;
pub mod icons;
pub mod shell;
pub mod start_menu;
pub mod taskbar;
pub mod terminal;
pub mod theme;
pub mod wallpaper;
pub mod watermark;
pub mod window;

pub mod input;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DesktopError {
    InvalidSurface,
    Graphics(crate::graphics::GraphicsError),
    Explorer(explorer::ExplorerError),
    Window(window::WindowError),
    Feedback(crate::feedback::FeedbackError),
    Settings(crate::settings::SettingsError),
    Log(crate::services::LogError),
}

impl From<crate::graphics::GraphicsError> for DesktopError {
    fn from(error: crate::graphics::GraphicsError) -> Self {
        Self::Graphics(error)
    }
}

impl From<window::WindowError> for DesktopError {
    fn from(error: window::WindowError) -> Self {
        Self::Window(error)
    }
}

impl From<explorer::ExplorerError> for DesktopError {
    fn from(error: explorer::ExplorerError) -> Self {
        Self::Explorer(error)
    }
}

impl From<crate::feedback::FeedbackError> for DesktopError {
    fn from(error: crate::feedback::FeedbackError) -> Self {
        Self::Feedback(error)
    }
}

impl From<crate::settings::SettingsError> for DesktopError {
    fn from(error: crate::settings::SettingsError) -> Self {
        Self::Settings(error)
    }
}

impl From<crate::services::LogError> for DesktopError {
    fn from(error: crate::services::LogError) -> Self {
        Self::Log(error)
    }
}
