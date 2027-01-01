use super::GraphicsError;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

impl Color {
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);

    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha: 255,
        }
    }

    pub const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    pub fn blend_over(self, destination: Self) -> Self {
        let source_alpha = self.alpha as u32;
        let destination_alpha = destination.alpha as u32;
        let inverse_alpha = 255 - source_alpha;
        let output_alpha = source_alpha + (destination_alpha * inverse_alpha + 127) / 255;
        if output_alpha == 0 {
            return Self::TRANSPARENT;
        }
        let blend = |source: u8, destination: u8| {
            let premultiplied = source as u32 * source_alpha
                + (destination as u32 * destination_alpha * inverse_alpha + 127) / 255;
            ((premultiplied + output_alpha / 2) / output_alpha) as u8
        };
        Self::rgba(
            blend(self.red, destination.red),
            blend(self.green, destination.green),
            blend(self.blue, destination.blue),
            output_alpha as u8,
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PixelFormat {
    bits_per_pixel: u16,
    red_size: u8,
    red_shift: u8,
    green_size: u8,
    green_shift: u8,
    blue_size: u8,
    blue_shift: u8,
}

impl PixelFormat {
    pub fn new(
        bits_per_pixel: u16,
        red_size: u8,
        red_shift: u8,
        green_size: u8,
        green_shift: u8,
        blue_size: u8,
        blue_shift: u8,
    ) -> Result<Self, GraphicsError> {
        if !matches!(bits_per_pixel, 16 | 24 | 32)
            || !channel_fits(red_size, red_shift, bits_per_pixel)
            || !channel_fits(green_size, green_shift, bits_per_pixel)
            || !channel_fits(blue_size, blue_shift, bits_per_pixel)
        {
            return Err(GraphicsError::InvalidPixelFormat);
        }
        let red = channel_mask(red_size, red_shift);
        let green = channel_mask(green_size, green_shift);
        let blue = channel_mask(blue_size, blue_shift);
        if red & green != 0 || red & blue != 0 || green & blue != 0 {
            return Err(GraphicsError::InvalidPixelFormat);
        }
        Ok(Self {
            bits_per_pixel,
            red_size,
            red_shift,
            green_size,
            green_shift,
            blue_size,
            blue_shift,
        })
    }

    pub const fn bits_per_pixel(self) -> u16 {
        self.bits_per_pixel
    }

    pub const fn bytes_per_pixel(self) -> usize {
        (self.bits_per_pixel / 8) as usize
    }

    pub const fn red_mask(self) -> (u8, u8) {
        (self.red_size, self.red_shift)
    }

    pub const fn green_mask(self) -> (u8, u8) {
        (self.green_size, self.green_shift)
    }

    pub const fn blue_mask(self) -> (u8, u8) {
        (self.blue_size, self.blue_shift)
    }

    pub fn encode(self, color: Color, output: &mut [u8; 4]) {
        let packed = (scale_to_mask(color.red, self.red_size) << self.red_shift)
            | (scale_to_mask(color.green, self.green_size) << self.green_shift)
            | (scale_to_mask(color.blue, self.blue_size) << self.blue_shift);
        output[..4].fill(0);
        for (index, byte) in output.iter_mut().take(self.bytes_per_pixel()).enumerate() {
            *byte = (packed >> (index * 8)) as u8;
        }
    }

    pub fn decode(self, bytes: &[u8]) -> Result<Color, GraphicsError> {
        if bytes.len() < self.bytes_per_pixel() {
            return Err(GraphicsError::InvalidBuffer);
        }
        let mut packed = 0u32;
        for (index, byte) in bytes.iter().take(self.bytes_per_pixel()).enumerate() {
            packed |= (*byte as u32) << (index * 8);
        }
        Ok(Color::rgb(
            scale_from_mask(
                (packed >> self.red_shift) & channel_mask(self.red_size, 0),
                self.red_size,
            ),
            scale_from_mask(
                (packed >> self.green_shift) & channel_mask(self.green_size, 0),
                self.green_size,
            ),
            scale_from_mask(
                (packed >> self.blue_shift) & channel_mask(self.blue_size, 0),
                self.blue_size,
            ),
        ))
    }
}

fn channel_fits(size: u8, shift: u8, bits_per_pixel: u16) -> bool {
    size != 0 && size <= 8 && (size as u16) + (shift as u16) <= bits_per_pixel
}

fn channel_mask(size: u8, shift: u8) -> u32 {
    ((1u32 << size) - 1) << shift
}

fn scale_to_mask(component: u8, size: u8) -> u32 {
    let maximum = (1u32 << size) - 1;
    (component as u32 * maximum + 127) / 255
}

fn scale_from_mask(component: u32, size: u8) -> u8 {
    let maximum = (1u32 << size) - 1;
    ((component * 255 + maximum / 2) / maximum) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_rgb_masks_for_16_24_and_32_bit_pixels() {
        let rgb565 = PixelFormat::new(16, 5, 11, 6, 5, 5, 0).unwrap();
        let bgr888 = PixelFormat::new(24, 8, 0, 8, 8, 8, 16).unwrap();
        let rgbx8888 = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        for format in [rgb565, bgr888, rgbx8888] {
            let color = Color::rgb(210, 100, 25);
            let mut encoded = [0; 4];
            format.encode(color, &mut encoded);
            let decoded = format.decode(&encoded).unwrap();
            assert!(decoded.red.abs_diff(color.red) <= 5);
            assert!(decoded.green.abs_diff(color.green) <= 3);
            assert!(decoded.blue.abs_diff(color.blue) <= 5);
        }
    }

    #[test]
    fn rejects_overlapping_or_out_of_range_channel_masks() {
        assert_eq!(
            PixelFormat::new(32, 8, 0, 8, 4, 8, 16),
            Err(GraphicsError::InvalidPixelFormat)
        );
        assert_eq!(
            PixelFormat::new(24, 8, 20, 8, 8, 8, 0),
            Err(GraphicsError::InvalidPixelFormat)
        );
    }

    #[test]
    fn blends_alpha_over_opaque_destination() {
        let blended = Color::rgba(255, 0, 0, 128).blend_over(Color::rgb(0, 0, 255));
        assert_eq!(blended, Color::rgb(128, 0, 127));
    }
}
