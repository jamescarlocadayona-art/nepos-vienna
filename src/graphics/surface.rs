use super::{
    color::{Color, PixelFormat},
    GraphicsError,
};

pub trait RasterTarget {
    fn width(&self) -> usize;
    fn height(&self) -> usize;
    fn pixel_format(&self) -> PixelFormat;
    fn read_pixel(&self, x: usize, y: usize) -> Result<Color, GraphicsError>;
    fn write_pixel(&mut self, x: usize, y: usize, color: Color) -> Result<(), GraphicsError>;
}

pub struct Surface<'a> {
    pixels: &'a mut [u8],
    width: usize,
    height: usize,
    pitch: usize,
    format: PixelFormat,
}

impl<'a> Surface<'a> {
    pub fn new(
        pixels: &'a mut [u8],
        width: usize,
        height: usize,
        pitch: usize,
        format: PixelFormat,
    ) -> Result<Self, GraphicsError> {
        if width == 0 || height == 0 || width > i32::MAX as usize || height > i32::MAX as usize {
            return Err(GraphicsError::InvalidDimensions);
        }
        let minimum_pitch = width
            .checked_mul(format.bytes_per_pixel())
            .ok_or(GraphicsError::InvalidPitch)?;
        let required = pitch
            .checked_mul(height)
            .ok_or(GraphicsError::InvalidBuffer)?;
        if pitch < minimum_pitch {
            return Err(GraphicsError::InvalidPitch);
        }
        if required > pixels.len() {
            return Err(GraphicsError::InvalidBuffer);
        }
        Ok(Self {
            pixels,
            width,
            height,
            pitch,
            format,
        })
    }

    pub const fn pitch(&self) -> usize {
        self.pitch
    }
}

impl RasterTarget for Surface<'_> {
    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn pixel_format(&self) -> PixelFormat {
        self.format
    }

    fn read_pixel(&self, x: usize, y: usize) -> Result<Color, GraphicsError> {
        let offset = pixel_offset(self.width, self.height, self.pitch, self.format, x, y)?;
        self.format
            .decode(&self.pixels[offset..offset + self.format.bytes_per_pixel()])
    }

    fn write_pixel(&mut self, x: usize, y: usize, color: Color) -> Result<(), GraphicsError> {
        let offset = pixel_offset(self.width, self.height, self.pitch, self.format, x, y)?;
        let mut encoded = [0; 4];
        self.format.encode(color, &mut encoded);
        let bytes = self.format.bytes_per_pixel();
        self.pixels[offset..offset + bytes].copy_from_slice(&encoded[..bytes]);
        Ok(())
    }
}

pub(super) fn pixel_offset(
    width: usize,
    height: usize,
    pitch: usize,
    format: PixelFormat,
    x: usize,
    y: usize,
) -> Result<usize, GraphicsError> {
    if x >= width || y >= height {
        return Err(GraphicsError::OutOfBounds);
    }
    y.checked_mul(pitch)
        .and_then(|row| row.checked_add(x.checked_mul(format.bytes_per_pixel())?))
        .ok_or(GraphicsError::AddressOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_pitch_and_rejects_out_of_bounds_pixels() {
        let format = PixelFormat::new(24, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0xaa; 20];
        let mut surface = Surface::new(&mut bytes, 2, 2, 10, format).unwrap();
        surface.write_pixel(1, 1, Color::rgb(1, 2, 3)).unwrap();
        assert_eq!(surface.read_pixel(1, 1), Ok(Color::rgb(1, 2, 3)));
        assert_eq!(
            surface.write_pixel(2, 1, Color::WHITE),
            Err(GraphicsError::OutOfBounds)
        );
        assert_eq!(surface.read_pixel(0, 2), Err(GraphicsError::OutOfBounds));
        assert_eq!(surface.pixels[6..10], [0xaa; 4]);
    }

    #[test]
    fn validates_pitch_and_backing_buffer_size() {
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        assert!(matches!(
            Surface::new(&mut [0; 15], 2, 2, 8, format),
            Err(GraphicsError::InvalidBuffer)
        ));
        assert!(matches!(
            Surface::new(&mut [0; 32], 2, 2, 4, format),
            Err(GraphicsError::InvalidPitch)
        ));
    }
}
