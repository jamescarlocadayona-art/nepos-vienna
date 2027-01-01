use crate::{
    build_info::{BuildChannel, BuildMetadata},
    graphics::{
        color::Color, drawing, font::BasicFont, surface::RasterTarget, text::Font, GraphicsError,
    },
};

const WHITE: Color = Color::rgba(245, 249, 255, 190);
const WHITE_SECONDARY: Color = Color::rgba(235, 243, 252, 170);
const SHADOW: Color = Color::rgba(10, 22, 38, 150);
const NAME: &str = "NepOS Vienna";
const EVALUATION_PREFIX: &str = "Version ";
const EVALUATION_SUFFIX: &str = "Evaluation Copy";

pub struct BetaWatermark;

impl BetaWatermark {
    pub fn render<T: RasterTarget>(
        target: &mut T,
        metadata: BuildMetadata,
        reserved_bottom: usize,
    ) -> Result<(), GraphicsError> {
        if metadata.channel == BuildChannel::Stable || target.width() == 0 || target.height() == 0 {
            return Ok(());
        }
        let Some(channel) = metadata.channel.display_name() else {
            return Ok(());
        };
        let font = BasicFont;
        let scale = (target.height().min(target.width()) / 360).clamp(1, 3) as i32;
        let margin = 12i32.saturating_mul(scale);
        let available_width = target.width().min(i32::MAX as usize) as i32;
        let available_height = target.height().min(i32::MAX as usize) as i32;
        let bottom = reserved_bottom.min(i32::MAX as usize) as i32;
        let line_height = (font.line_height() as i32).saturating_mul(scale);
        let gap = 2i32.saturating_mul(scale);
        let total_height = line_height
            .saturating_mul(3)
            .saturating_add(gap.saturating_mul(2));
        let top = available_height
            .saturating_sub(bottom)
            .saturating_sub(margin)
            .saturating_sub(total_height);
        let y_name = top;
        let y_channel = y_name.saturating_add(line_height).saturating_add(gap);
        let y_version = y_channel.saturating_add(line_height).saturating_add(gap);

        draw_right_aligned(
            target,
            &font,
            NAME,
            available_width - margin,
            y_name,
            scale,
            WHITE,
        )?;
        draw_right_aligned(
            target,
            &font,
            channel,
            available_width - margin,
            y_channel,
            scale,
            WHITE_SECONDARY,
        )?;
        draw_evaluation_line(
            target,
            &font,
            metadata.version,
            available_width - margin,
            y_version,
            scale,
        )
    }
}

fn draw_right_aligned<T: RasterTarget, F: Font>(
    target: &mut T,
    font: &F,
    text: &str,
    right: i32,
    y: i32,
    scale: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    let width = measure(font, text, scale)?;
    let x = right.saturating_sub(width);
    draw_text_shadowed(target, font, text, x, y, scale, color)
}

fn draw_evaluation_line<T: RasterTarget, F: Font>(
    target: &mut T,
    font: &F,
    version: &str,
    right: i32,
    y: i32,
    scale: i32,
) -> Result<(), GraphicsError> {
    let prefix_width = measure(font, EVALUATION_PREFIX, scale)?;
    let version_width = measure(font, version, scale)?;
    let suffix_width = measure(font, EVALUATION_SUFFIX, scale)?;
    let dot_gap = 3i32.saturating_mul(scale);
    let dot_diameter = 2i32.saturating_mul(scale);
    let total_width = prefix_width
        .saturating_add(version_width)
        .saturating_add(dot_gap.saturating_mul(2))
        .saturating_add(dot_diameter)
        .saturating_add(suffix_width);
    let left = right.saturating_sub(total_width);
    let color = WHITE_SECONDARY;
    let mut x = left;
    for text in [EVALUATION_PREFIX, version] {
        draw_text_shadowed(target, font, text, x, y, scale, color)?;
        x = x.saturating_add(measure(font, text, scale)?);
    }
    x = x.saturating_add(dot_gap);
    let dot_center_x = x.saturating_add(dot_diameter / 2);
    let dot_center_y = y.saturating_add(6i32.saturating_mul(scale));
    drawing::draw_circle(
        target,
        dot_center_x.saturating_add(scale),
        dot_center_y.saturating_add(scale),
        scale.max(1) as u32,
        SHADOW,
        true,
    )?;
    drawing::draw_circle(
        target,
        dot_center_x,
        dot_center_y,
        scale.max(1) as u32,
        color,
        true,
    )?;
    x = x.saturating_add(dot_diameter).saturating_add(dot_gap);
    draw_text_shadowed(target, font, EVALUATION_SUFFIX, x, y, scale, color)
}

fn draw_text_shadowed<T: RasterTarget, F: Font>(
    target: &mut T,
    font: &F,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    draw_scaled_text(
        target,
        font,
        text,
        x.saturating_add(scale),
        y.saturating_add(scale),
        scale,
        SHADOW,
    )?;
    draw_scaled_text(target, font, text, x, y, scale, color)
}

fn draw_scaled_text<T: RasterTarget, F: Font>(
    target: &mut T,
    font: &F,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    let mut cursor_x = x;
    for character in text.chars() {
        let glyph = font
            .glyph(character)
            .ok_or(GraphicsError::MissingGlyph(character))?;
        let row_bytes = (glyph.width as usize).div_ceil(8);
        for glyph_y in 0..glyph.height as usize {
            for glyph_x in 0..glyph.width as usize {
                let byte_index = glyph_y * row_bytes + glyph_x / 8;
                if glyph.bitmap[byte_index] & (0x80 >> (glyph_x % 8)) == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        drawing::draw_pixel(
                            target,
                            cursor_x
                                .saturating_add(
                                    (glyph.bearing_x as i32 + glyph_x as i32).saturating_mul(scale),
                                )
                                .saturating_add(dx),
                            y.saturating_add(
                                (glyph.bearing_y as i32 + glyph_y as i32).saturating_mul(scale),
                            )
                            .saturating_add(dy),
                            color,
                        )?;
                    }
                }
            }
        }
        cursor_x = cursor_x.saturating_add((glyph.advance as i32).saturating_mul(scale));
    }
    Ok(())
}

fn measure<F: Font>(font: &F, text: &str, scale: i32) -> Result<i32, GraphicsError> {
    text.chars().try_fold(0i32, |width, character| {
        let glyph = font
            .glyph(character)
            .ok_or(GraphicsError::MissingGlyph(character))?;
        Ok(width.saturating_add((glyph.advance as i32).saturating_mul(scale)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{color::PixelFormat, drawing, surface::Surface};

    fn render_channel(channel: BuildChannel) -> Vec<u8> {
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = vec![0; 320 * 240 * 4];
        let mut surface = Surface::new(&mut bytes, 320, 240, 320 * 4, format).unwrap();
        drawing::clear(&mut surface, Color::rgb(20, 80, 120)).unwrap();
        BetaWatermark::render(
            &mut surface,
            BuildMetadata {
                version: "0.1.0",
                channel,
                build_number: "test",
            },
            34,
        )
        .unwrap();
        drop(surface);
        bytes
    }

    #[test]
    fn watermark_is_translucent_bottom_right_and_stable_builds_are_hidden() {
        let development = render_channel(BuildChannel::Development);
        let baseline = Color::rgb(20, 80, 120);
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let visible_in_bottom_right =
            development
                .chunks_exact(320 * 4)
                .enumerate()
                .any(|(y, row)| {
                    row.chunks_exact(4).enumerate().any(|(x, pixel)| {
                        if x <= 100 || y <= 150 {
                            return false;
                        }
                        let color = format.decode(pixel).unwrap();
                        color.red > baseline.red && color.red < 245
                    })
                });
        assert!(visible_in_bottom_right);
        let stable = render_channel(BuildChannel::Stable);
        assert!(stable
            .chunks_exact(4)
            .all(|pixel| { format.decode(pixel.try_into().unwrap()).unwrap() == baseline }));
    }

    #[test]
    fn watermark_clips_to_small_displays_and_uses_build_channel_text() {
        assert_eq!(
            BuildChannel::Development.display_name(),
            Some("DEVELOPMENT")
        );
        assert_eq!(BuildChannel::Beta.display_name(), Some("BETA"));
        assert_eq!(BuildChannel::ReleaseCandidate.display_name(), Some("RC"));
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; 80 * 60 * 4];
        let mut surface = Surface::new(&mut bytes, 80, 60, 80 * 4, format).unwrap();
        drawing::clear(&mut surface, Color::BLACK).unwrap();
        BetaWatermark::render(
            &mut surface,
            BuildMetadata {
                version: "0.1.0",
                channel: BuildChannel::Beta,
                build_number: "test",
            },
            0,
        )
        .unwrap();
    }
}
