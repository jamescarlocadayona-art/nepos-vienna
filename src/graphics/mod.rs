pub mod color;
pub mod compositor;
pub mod display;
pub mod drawing;
pub mod font;
pub mod font_manager;
pub mod framebuffer;
pub mod gpu;
pub mod image;
pub mod surface;
pub mod text;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsError {
    InvalidDimensions,
    InvalidPitch,
    InvalidPixelFormat,
    InvalidBuffer,
    AddressOverflow,
    OutOfBounds,
    InvalidGeometry,
    MissingGlyph(char),
}
