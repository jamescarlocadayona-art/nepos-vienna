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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlyphMetrics {
    pub width: u16,
    pub height: u16,
    pub bearing_x: i16,
    pub bearing_y: i16,
    pub advance: u16,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FontLineMetrics {
    pub ascent: i16,
    pub descent: i16,
    pub line_gap: u16,
}

impl FontLineMetrics {
    pub const fn line_height(self) -> u16 {
        let height = self.ascent as i32 - self.descent as i32 + self.line_gap as i32;
        if height < 0 {
            0
        } else if height > u16::MAX as i32 {
            u16::MAX
        } else {
            height as u16
        }
    }
}

pub trait Font {
    fn line_height(&self) -> u16;
    fn glyph(&self, character: char) -> Option<Glyph<'_>>;

    fn default_size(&self) -> u16 {
        self.line_height()
    }

    fn line_metrics(&self, _size: u16) -> FontLineMetrics {
        FontLineMetrics {
            descent: -(self.line_height() as i16),
            ..FontLineMetrics::default()
        }
    }

    fn glyph_metrics(&self, character: char, _size: u16) -> Option<GlyphMetrics> {
        self.glyph(character).map(|glyph| GlyphMetrics {
            width: glyph.width,
            height: glyph.height,
            bearing_x: glyph.bearing_x,
            bearing_y: glyph.bearing_y,
            advance: glyph.advance,
        })
    }

    fn kerning(&self, _left: char, _right: char, _size: u16) -> i16 {
        0
    }

    fn draw_glyph<T: RasterTarget>(
        &self,
        target: &mut T,
        character: char,
        x: i32,
        baseline: i32,
        color: Color,
        _size: u16,
    ) -> Result<GlyphMetrics, GraphicsError> {
        let glyph = self
            .glyph(character)
            .ok_or(GraphicsError::MissingGlyph(character))?;
        validate_glyph(glyph)?;
        let metrics = GlyphMetrics {
            width: glyph.width,
            height: glyph.height,
            bearing_x: glyph.bearing_x,
            bearing_y: glyph.bearing_y,
            advance: glyph.advance,
        };
        for gy in 0..glyph.height as usize {
            let pixel_y = baseline
                .saturating_sub(glyph.bearing_y as i32)
                .saturating_add(gy as i32);
            for gx in 0..glyph.width as usize {
                let byte_index = gy * glyph_row_bytes(glyph.width) + gx / 8;
                if glyph.bitmap[byte_index] & (0x80 >> (gx % 8)) != 0 {
                    let pixel_x = x
                        .saturating_add(glyph.bearing_x as i32)
                        .saturating_add(gx as i32);
                    draw_pixel(target, pixel_x, pixel_y, color)?;
                }
            }
        }
        Ok(metrics)
    }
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
    draw_text_at_size(target, font, text, x, y, color, align, font.default_size())
}

pub fn draw_text_at_size<T: RasterTarget, F: Font>(
    target: &mut T,
    font: &F,
    text: &str,
    x: i32,
    y: i32,
    color: Color,
    align: TextAlign,
    size: u16,
) -> Result<(), GraphicsError> {
    let line_metrics = font.line_metrics(size);
    let line_height = line_metrics.line_height() as i32;
    if line_height == 0 {
        return Err(GraphicsError::InvalidGeometry);
    }
    let mut line_y = y;
    for line in text.split('\n') {
        let line_width = measure_line_at_size(font, line, size)?;
        let line_width = i32::try_from(line_width).unwrap_or(i32::MAX);
        let line_x = match align {
            TextAlign::Left => x,
            TextAlign::Center => x.saturating_sub(line_width / 2),
            TextAlign::Right => x.saturating_sub(line_width),
        };
        let baseline = line_y.saturating_add(line_metrics.ascent as i32);
        let mut cursor_x = line_x;
        let mut previous = None;
        let mut chars = line.chars().peekable();
        while let Some(character) = chars.next() {
            if let Some(left) = previous {
                cursor_x = cursor_x.saturating_add(font.kerning(left, character, size) as i32);
            }
            let metrics = font.draw_glyph(target, character, cursor_x, baseline, color, size)?;
            cursor_x = cursor_x.saturating_add(metrics.advance as i32);
            previous = Some(character);
        }
        line_y = line_y.saturating_add(line_height);
    }
    Ok(())
}

pub fn measure_text<F: Font>(font: &F, text: &str) -> Result<u32, GraphicsError> {
    measure_text_at_size(font, text, font.default_size())
}

pub fn measure_text_at_size<F: Font>(
    font: &F,
    text: &str,
    size: u16,
) -> Result<u32, GraphicsError> {
    text.split('\n').try_fold(0u32, |widest, line| {
        Ok(widest.max(measure_line_at_size(font, line, size)?))
    })
}

fn measure_line_at_size<F: Font>(font: &F, line: &str, size: u16) -> Result<u32, GraphicsError> {
    let mut width = 0i64;
    let mut previous = None;
    for character in line.chars() {
        let metrics = font
            .glyph_metrics(character, size)
            .ok_or(GraphicsError::MissingGlyph(character))?;
        if metrics.width > 0 && metrics.height > 0 {
            validate_dimensions(metrics.width, metrics.height)?;
        }
        if let Some(left) = previous {
            width = width.saturating_add(font.kerning(left, character, size) as i64);
        }
        width = width.saturating_add(metrics.advance as i64).max(0);
        previous = Some(character);
    }
    Ok(width.min(u32::MAX as i64) as u32)
}

fn validate_glyph(glyph: Glyph<'_>) -> Result<(), GraphicsError> {
    validate_dimensions(glyph.width, glyph.height)?;
    let required = glyph_row_bytes(glyph.width)
        .checked_mul(glyph.height as usize)
        .ok_or(GraphicsError::InvalidGeometry)?;
    if glyph.width > 0 && glyph.height > 0 && glyph.bitmap.len() < required {
        return Err(GraphicsError::InvalidBuffer);
    }
    Ok(())
}

fn validate_dimensions(width: u16, height: u16) -> Result<(), GraphicsError> {
    let _ = glyph_row_bytes(width)
        .checked_mul(height as usize)
        .ok_or(GraphicsError::InvalidGeometry)?;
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
