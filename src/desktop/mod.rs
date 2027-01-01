pub mod composition;
pub mod icons;
pub mod shell;
pub mod start_menu;
pub mod taskbar;
pub mod theme;
pub mod window;

pub mod input;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DesktopError {
    InvalidSurface,
    Graphics(crate::graphics::GraphicsError),
    Window(window::WindowError),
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
