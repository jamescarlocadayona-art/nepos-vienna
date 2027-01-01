use super::{
    color::{Color, PixelFormat},
    drawing::{copy_region, DirtyRegion, Rect},
    framebuffer::FramebufferSurface,
    surface::{RasterTarget, Surface},
    GraphicsError,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayInfo {
    pub id: DisplayId,
    pub width: usize,
    pub height: usize,
    pub refresh_hz: Option<u32>,
    pub pixel_format: PixelFormat,
    pub memory_bytes: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resolution {
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisplayError {
    Unsupported,
    InvalidResolution,
}

pub trait DisplayOutput: RasterTarget {
    fn info(&self) -> DisplayInfo;

    fn set_resolution(&mut self, _resolution: Resolution) -> Result<(), DisplayError> {
        Err(DisplayError::Unsupported)
    }

    fn present(&mut self) {}
}

impl DisplayOutput for FramebufferSurface<'_> {
    fn info(&self) -> DisplayInfo {
        DisplayInfo {
            id: DisplayId(0),
            width: self.width(),
            height: self.height(),
            refresh_hz: None,
            pixel_format: self.pixel_format(),
            memory_bytes: self.byte_len(),
        }
    }
}

pub struct DisplayManager<O> {
    primary: O,
}

pub struct SoftwareBackBuffer<'a> {
    surface: Surface<'a>,
    dirty: DirtyRegion,
}

impl<'a> SoftwareBackBuffer<'a> {
    pub fn new(
        pixels: &'a mut [u8],
        width: usize,
        height: usize,
        pitch: usize,
        format: PixelFormat,
    ) -> Result<Self, GraphicsError> {
        let mut surface = Surface::new(pixels, width, height, pitch, format)?;
        super::drawing::clear(&mut surface, Color::BLACK)?;
        let mut dirty = DirtyRegion::new();
        dirty.mark(Rect::new(0, 0, width as u32, height as u32));
        Ok(Self { surface, dirty })
    }

    pub fn present_to<T: RasterTarget>(&mut self, output: &mut T) -> Result<(), GraphicsError> {
        if output.width() != self.surface.width() || output.height() != self.surface.height() {
            return Err(GraphicsError::InvalidDimensions);
        }
        if let Some(rect) = self.dirty.peek() {
            copy_region(&self.surface, output, rect)?;
            self.dirty.take();
        }
        Ok(())
    }

    pub fn dirty_region(&self) -> Option<Rect> {
        self.dirty.peek()
    }
}

impl RasterTarget for SoftwareBackBuffer<'_> {
    fn width(&self) -> usize {
        self.surface.width()
    }

    fn height(&self) -> usize {
        self.surface.height()
    }

    fn pixel_format(&self) -> PixelFormat {
        self.surface.pixel_format()
    }

    fn read_pixel(&self, x: usize, y: usize) -> Result<Color, GraphicsError> {
        self.surface.read_pixel(x, y)
    }

    fn write_pixel(&mut self, x: usize, y: usize, color: Color) -> Result<(), GraphicsError> {
        self.surface.write_pixel(x, y, color)?;
        self.dirty.mark(Rect::new(x as i32, y as i32, 1, 1));
        Ok(())
    }
}

impl<O: DisplayOutput> DisplayManager<O> {
    pub const fn new(primary: O) -> Self {
        Self { primary }
    }

    pub fn primary(&self) -> &O {
        &self.primary
    }

    pub fn primary_mut(&mut self) -> &mut O {
        &mut self.primary
    }

    pub fn primary_info(&self) -> DisplayInfo {
        self.primary.info()
    }

    pub fn set_primary_resolution(&mut self, resolution: Resolution) -> Result<(), DisplayError> {
        self.primary.set_resolution(resolution)
    }

    pub fn present(&mut self) {
        self.primary.present();
    }
}

pub trait GraphicsAccelerator: DisplayOutput {
    fn accelerated_fill(
        &mut self,
        color: Color,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) -> Result<(), DisplayError>;
}

pub trait AnimationClock {
    fn milliseconds(&self) -> u64;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockOutput {
        pixels: [u8; 16],
    }

    impl RasterTarget for MockOutput {
        fn width(&self) -> usize {
            2
        }
        fn height(&self) -> usize {
            2
        }
        fn pixel_format(&self) -> PixelFormat {
            PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap()
        }
        fn read_pixel(&self, _x: usize, _y: usize) -> Result<Color, super::super::GraphicsError> {
            Err(super::super::GraphicsError::OutOfBounds)
        }
        fn write_pixel(
            &mut self,
            _x: usize,
            _y: usize,
            _color: Color,
        ) -> Result<(), super::super::GraphicsError> {
            Ok(())
        }
    }

    impl DisplayOutput for MockOutput {
        fn info(&self) -> DisplayInfo {
            DisplayInfo {
                id: DisplayId(9),
                width: 2,
                height: 2,
                refresh_hz: None,
                pixel_format: self.pixel_format(),
                memory_bytes: self.pixels.len(),
            }
        }
    }

    #[test]
    fn display_manager_reports_information_without_claiming_mode_switching() {
        let output = MockOutput { pixels: [0; 16] };
        let mut manager = DisplayManager::new(output);
        assert_eq!(manager.primary_info().id, DisplayId(9));
        assert_eq!(
            manager.set_primary_resolution(Resolution {
                width: 800,
                height: 600
            }),
            Err(DisplayError::Unsupported)
        );
    }

    #[test]
    fn software_back_buffer_presents_only_its_dirty_bounds() {
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut back_bytes = [0; 16];
        let mut back = SoftwareBackBuffer::new(&mut back_bytes, 2, 2, 8, format).unwrap();
        let mut front_bytes = [0; 16];
        let mut front = Surface::new(&mut front_bytes, 2, 2, 8, format).unwrap();
        assert_eq!(back.dirty_region(), Some(Rect::new(0, 0, 2, 2)));
        back.present_to(&mut front).unwrap();
        assert_eq!(back.dirty_region(), None);

        back.write_pixel(1, 0, Color::rgb(10, 20, 30)).unwrap();
        assert_eq!(back.dirty_region(), Some(Rect::new(1, 0, 1, 1)));
        back.present_to(&mut front).unwrap();
        assert_eq!(back.dirty_region(), None);
        assert_eq!(front.read_pixel(1, 0), Ok(Color::rgb(10, 20, 30)));
        assert_eq!(front.read_pixel(0, 0), Ok(Color::BLACK));
    }

    #[test]
    fn refuses_to_present_a_back_buffer_to_a_different_resolution() {
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut back_bytes = [0; 16];
        let mut back = SoftwareBackBuffer::new(&mut back_bytes, 2, 2, 8, format).unwrap();
        let mut front_bytes = [0; 8];
        let mut front = Surface::new(&mut front_bytes, 2, 1, 8, format).unwrap();
        assert_eq!(
            back.present_to(&mut front),
            Err(GraphicsError::InvalidDimensions)
        );
        assert_eq!(back.dirty_region(), Some(Rect::new(0, 0, 2, 2)));
    }
}
