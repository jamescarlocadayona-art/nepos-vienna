use super::{
    color::Color,
    drawing::{draw_pixel, TextAlign},
    surface::RasterTarget,
    GraphicsError,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Glyph<'a> {
    pub width: u16,
    pub height: u16,
    pub bearing_x: i16,
    pub bearing_y: i16,
    pub advance: u16,
    pub bitmap: &'a [u8],
}

pub trait Font {
    fn line_height(&self) -> u16;
    fn glyph(&self, character: char) -> Option<Glyph<'_>>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BitmapGlyph<'a> {
    pub character: char,
    pub width: u16,
    pub height: u16,
    pub bearing_x: i16,
    pub bearing_y: i16,
    pub advance: u16,
    pub bitmap: &'a [u8],
}

pub struct BitmapFont<'a> {
    glyphs: &'a [BitmapGlyph<'a>],
    line_height: u16,
}

impl<'a> BitmapFont<'a> {
    pub const fn new(glyphs: &'a [BitmapGlyph<'a>], line_height: u16) -> Self {
        Self {
            glyphs,
            line_height,
        }
    }
}

impl Font for BitmapFont<'_> {
    fn line_height(&self) -> u16 {
        self.line_height
    }

    fn glyph(&self, character: char) -> Option<Glyph<'_>> {
        self.glyphs
            .iter()
            .find(|glyph| glyph.character == character)
            .map(|glyph| Glyph {
                width: glyph.width,
                height: glyph.height,
                bearing_x: glyph.bearing_x,
                bearing_y: glyph.bearing_y,
                advance: glyph.advance,
                bitmap: glyph.bitmap,
            })
    }
}

pub fn draw_text<T: RasterTarget, F: Font>(
    target: &mut T,
    font: &F,
    text: &str,
    x: i32,
    y: i32,
    color: Color,
    align: TextAlign,
) -> Result<(), GraphicsError> {
    let line_height = font.line_height() as i32;
    if line_height == 0 {
        return Err(GraphicsError::InvalidGeometry);
    }
    let mut line_y = y;
    for line in text.split('\n') {
        let line_width = measure_line(font, line)?;
        let line_width = i32::try_from(line_width).unwrap_or(i32::MAX);
        let line_x = match align {
            TextAlign::Left => x,
            TextAlign::Center => x.saturating_sub(line_width / 2),
            TextAlign::Right => x.saturating_sub(line_width),
        };
        let mut cursor_x = line_x;
        for character in line.chars() {
            let glyph = font
                .glyph(character)
                .ok_or(GraphicsError::MissingGlyph(character))?;
            validate_glyph(glyph)?;
            for gy in 0..glyph.height as usize {
                let top = line_y.saturating_add(glyph.bearing_y as i32);
                let pixel_y = top.saturating_add(gy as i32);
                for gx in 0..glyph.width as usize {
                    let byte_index = gy * glyph_row_bytes(glyph.width) + gx / 8;
                    if glyph.bitmap[byte_index] & (0x80 >> (gx % 8)) != 0 {
                        let pixel_x = cursor_x
                            .saturating_add(glyph.bearing_x as i32)
                            .saturating_add(gx as i32);
                        draw_pixel(target, pixel_x, pixel_y, color)?;
                    }
                }
            }
            cursor_x = cursor_x.saturating_add(glyph.advance as i32);
        }
        line_y = line_y.saturating_add(line_height);
    }
    Ok(())
}

fn measure_line<F: Font>(font: &F, line: &str) -> Result<u32, GraphicsError> {
    line.chars().try_fold(0u32, |width, character| {
        let glyph = font
            .glyph(character)
            .ok_or(GraphicsError::MissingGlyph(character))?;
        validate_glyph(glyph)?;
        width
            .checked_add(glyph.advance as u32)
            .ok_or(GraphicsError::InvalidGeometry)
    })
}

fn validate_glyph(glyph: Glyph<'_>) -> Result<(), GraphicsError> {
    let required = glyph_row_bytes(glyph.width)
        .checked_mul(glyph.height as usize)
        .ok_or(GraphicsError::InvalidGeometry)?;
    if glyph.width == 0 || glyph.height == 0 || glyph.bitmap.len() < required {
        return Err(GraphicsError::InvalidBuffer);
    }
    Ok(())
}

const fn glyph_row_bytes(width: u16) -> usize {
    (width as usize).div_ceil(8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{color::PixelFormat, drawing::TextAlign, surface::Surface};

    #[test]
    fn renders_a_bitmap_glyph_with_alignment() {
        let glyphs = [BitmapGlyph {
            character: 'A',
            width: 3,
            height: 2,
            bearing_x: 0,
            bearing_y: 0,
            advance: 4,
            bitmap: &[0b1010_0000, 0b0100_0000],
        }];
        let font = BitmapFont::new(&glyphs, 3);
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; 8 * 4 * 4];
        let mut surface = Surface::new(&mut bytes, 8, 4, 32, format).unwrap();
        draw_text(
            &mut surface,
            &font,
            "A",
            4,
            0,
            Color::WHITE,
            TextAlign::Center,
        )
        .unwrap();
        assert_eq!(surface.read_pixel(2, 0), Ok(Color::WHITE));
        assert_eq!(surface.read_pixel(3, 0), Ok(Color::BLACK));
        assert_eq!(surface.read_pixel(4, 0), Ok(Color::WHITE));
        assert_eq!(surface.read_pixel(3, 1), Ok(Color::WHITE));
    }

    #[test]
    fn reports_missing_glyphs_and_invalid_bitmap_data() {
        let empty = BitmapFont::new(&[], 8);
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; 4 * 4 * 4];
        let mut surface = Surface::new(&mut bytes, 4, 4, 16, format).unwrap();
        assert_eq!(
            draw_text(
                &mut surface,
                &empty,
                "?",
                0,
                0,
                Color::WHITE,
                TextAlign::Left
            ),
            Err(GraphicsError::MissingGlyph('?'))
        );

        let invalid_glyphs = [BitmapGlyph {
            character: 'A',
            width: 8,
            height: 2,
            bearing_x: 0,
            bearing_y: 0,
            advance: 8,
            bitmap: &[0],
        }];
        let invalid_font = BitmapFont::new(&invalid_glyphs, 8);
        assert_eq!(
            draw_text(
                &mut surface,
                &invalid_font,
                "A",
                0,
                0,
                Color::WHITE,
                TextAlign::Left
            ),
            Err(GraphicsError::InvalidBuffer)
        );
    }
}
