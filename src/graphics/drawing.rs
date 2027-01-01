use super::{color::Color, image::ImageView, surface::RasterTarget, GraphicsError};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right_exclusive(self) -> i64 {
        self.x as i64 + self.width as i64
    }

    fn bottom_exclusive(self) -> i64 {
        self.y as i64 + self.height as i64
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DirtyRegion {
    rect: Option<Rect>,
}

impl DirtyRegion {
    pub const fn new() -> Self {
        Self { rect: None }
    }

    pub fn mark(&mut self, rect: Rect) {
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let Some(current) = self.rect else {
            self.rect = Some(rect);
            return;
        };
        let left = (current.x as i64).min(rect.x as i64);
        let top = (current.y as i64).min(rect.y as i64);
        let right = current.right_exclusive().max(rect.right_exclusive());
        let bottom = current.bottom_exclusive().max(rect.bottom_exclusive());
        self.rect = Some(Rect::new(
            clamp_i32(left),
            clamp_i32(top),
            (right - left).clamp(0, u32::MAX as i64) as u32,
            (bottom - top).clamp(0, u32::MAX as i64) as u32,
        ));
    }

    pub const fn take(&mut self) -> Option<Rect> {
        let rect = self.rect;
        self.rect = None;
        rect
    }

    pub const fn peek(&self) -> Option<Rect> {
        self.rect
    }
}

pub fn clear<T: RasterTarget>(target: &mut T, color: Color) -> Result<(), GraphicsError> {
    let opaque = Color::rgb(color.red, color.green, color.blue);
    for y in 0..target.height() {
        for x in 0..target.width() {
            target.write_pixel(x, y, opaque)?;
        }
    }
    Ok(())
}

pub fn draw_pixel<T: RasterTarget>(
    target: &mut T,
    x: i32,
    y: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    if let Some((x, y)) = clipped_point(target, x as i64, y as i64) {
        blend_pixel(target, x, y, color)?;
    }
    Ok(())
}

pub fn draw_line<T: RasterTarget>(
    target: &mut T,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    let Some((x0, y0, x1, y1)) = clip_line(target, x0, y0, x1, y1) else {
        return Ok(());
    };
    let (mut x0, mut y0, x1, y1) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        blend_pixel(target, x0 as usize, y0 as usize, color)?;
        if x0 == x1 && y0 == y1 {
            break;
        }
        let twice_error = 2 * error;
        if twice_error >= dy {
            error += dy;
            x0 += sx;
        }
        if twice_error <= dx {
            error += dx;
            y0 += sy;
        }
    }
    Ok(())
}

pub fn draw_rect<T: RasterTarget>(
    target: &mut T,
    rect: Rect,
    color: Color,
) -> Result<(), GraphicsError> {
    if rect.width == 0 || rect.height == 0 {
        return Ok(());
    }
    let left = rect.x;
    let top = rect.y;
    let right = clamp_i32(rect.right_exclusive() - 1);
    let bottom = clamp_i32(rect.bottom_exclusive() - 1);
    draw_line(target, left, top, right, top, color)?;
    if bottom != top {
        draw_line(target, left, bottom, right, bottom, color)?;
    }
    if bottom as i64 - top as i64 > 1 {
        draw_line(target, left, top + 1, left, bottom - 1, color)?;
        if right != left {
            draw_line(target, right, top + 1, right, bottom - 1, color)?;
        }
    }
    Ok(())
}

pub fn fill_rect<T: RasterTarget>(
    target: &mut T,
    rect: Rect,
    color: Color,
) -> Result<(), GraphicsError> {
    let Some((left, top, right, bottom)) = clip_rect(target, rect) else {
        return Ok(());
    };
    for y in top..bottom {
        for x in left..right {
            blend_pixel(target, x, y, color)?;
        }
    }
    Ok(())
}

pub fn draw_image<T: RasterTarget + ?Sized>(
    target: &mut T,
    image: ImageView<'_>,
    x: i32,
    y: i32,
) -> Result<(), GraphicsError> {
    for source_y in 0..image.height {
        let target_y = y as i64 + source_y as i64;
        if target_y < 0 || target_y >= target.height() as i64 {
            continue;
        }
        for source_x in 0..image.width {
            let target_x = x as i64 + source_x as i64;
            if target_x < 0 || target_x >= target.width() as i64 {
                continue;
            }
            blend_pixel(
                target,
                target_x as usize,
                target_y as usize,
                image.pixels[source_y * image.width + source_x],
            )?;
        }
    }
    Ok(())
}

pub fn copy_region<S: RasterTarget, D: RasterTarget>(
    source: &S,
    destination: &mut D,
    rect: Rect,
) -> Result<(), GraphicsError> {
    let Some((left, top, right, bottom)) = clip_rect(destination, rect) else {
        return Ok(());
    };
    for y in top..bottom {
        for x in left..right {
            if x < source.width() && y < source.height() {
                destination.write_pixel(x, y, source.read_pixel(x, y)?)?;
            }
        }
    }
    Ok(())
}

pub fn draw_circle<T: RasterTarget>(
    target: &mut T,
    center_x: i32,
    center_y: i32,
    radius: u32,
    color: Color,
    filled: bool,
) -> Result<(), GraphicsError> {
    let radius = radius as i64;
    let top = (center_y as i64 - radius).max(0);
    let bottom = (center_y as i64 + radius).min(target.height() as i64 - 1);
    if top > bottom {
        return Ok(());
    }
    let radius_squared = (radius as u64) * (radius as u64);
    for y in top..=bottom {
        let dy = (y - center_y as i64).unsigned_abs();
        let remaining = radius_squared - dy * dy;
        let extent = integer_sqrt(remaining) as i64;
        let left = center_x as i64 - extent;
        let right = center_x as i64 + extent;
        if filled {
            let left = left.max(0);
            let right = right.min(target.width() as i64 - 1);
            for x in left..=right {
                blend_pixel(target, x as usize, y as usize, color)?;
            }
        } else {
            if let Some((x, py)) = clipped_point(target, left, y) {
                blend_pixel(target, x, py, color)?;
            }
            if right != left {
                if let Some((x, py)) = clipped_point(target, right, y) {
                    blend_pixel(target, x, py, color)?;
                }
            }
        }
    }
    Ok(())
}

pub fn draw_rounded_rect<T: RasterTarget>(
    target: &mut T,
    rect: Rect,
    radius: u32,
    color: Color,
    filled: bool,
) -> Result<(), GraphicsError> {
    if rect.width == 0 || rect.height == 0 {
        return Ok(());
    }
    let radius = (radius as i64)
        .min(rect.width as i64 / 2)
        .min(rect.height as i64 / 2);
    if radius == 0 {
        return if filled {
            fill_rect(target, rect, color)
        } else {
            draw_rect(target, rect, color)
        };
    }
    let Some((left, top, right, bottom)) = clip_rect(target, rect) else {
        return Ok(());
    };
    for y in top..bottom {
        let local_y = y as i64 - rect.y as i64;
        let corner_y = if local_y < radius {
            local_y
        } else if local_y >= rect.height as i64 - radius {
            rect.height as i64 - 1 - local_y
        } else {
            radius
        };
        let inset = if corner_y < radius {
            let distance = radius - corner_y;
            radius - integer_sqrt((radius * radius - distance * distance) as u64) as i64
        } else {
            0
        };
        let shape_left = rect.x as i64 + inset;
        let shape_right = rect.right_exclusive() - inset - 1;
        let start = (shape_left.max(left as i64)) as usize;
        let end = (shape_right.min(right as i64 - 1)) as usize;
        if start > end {
            continue;
        }
        if filled {
            for x in start..=end {
                blend_pixel(target, x, y, color)?;
            }
        } else {
            blend_pixel(target, start, y, color)?;
            if end != start {
                blend_pixel(target, end, y, color)?;
            }
        }
    }
    Ok(())
}

pub fn draw_shadow<T: RasterTarget>(
    target: &mut T,
    rect: Rect,
    spread: u32,
    color: Color,
) -> Result<(), GraphicsError> {
    let maximum_spread = target.width().max(target.height()).min(i32::MAX as usize) as u32;
    let spread = spread.min(maximum_spread);
    for layer in (1..=spread).rev() {
        let offset = layer as i32;
        let expanded = Rect::new(
            rect.x.saturating_sub(offset),
            rect.y.saturating_sub(offset),
            rect.width.saturating_add(layer.saturating_mul(2)),
            rect.height.saturating_add(layer.saturating_mul(2)),
        );
        let alpha = (color.alpha as u32 * (spread - layer + 1) / spread.saturating_add(1)) as u8;
        draw_rounded_rect(
            target,
            expanded,
            layer,
            Color::rgba(color.red, color.green, color.blue, alpha),
            true,
        )?;
    }
    Ok(())
}

fn blend_pixel<T: RasterTarget + ?Sized>(
    target: &mut T,
    x: usize,
    y: usize,
    color: Color,
) -> Result<(), GraphicsError> {
    if color.alpha == 255 {
        target.write_pixel(x, y, color)
    } else {
        let destination = target.read_pixel(x, y)?;
        target.write_pixel(x, y, color.blend_over(destination))
    }
}

fn clipped_point<T: RasterTarget>(target: &T, x: i64, y: i64) -> Option<(usize, usize)> {
    (x >= 0 && y >= 0 && x < target.width() as i64 && y < target.height() as i64)
        .then_some((x as usize, y as usize))
}

fn clip_rect<T: RasterTarget>(target: &T, rect: Rect) -> Option<(usize, usize, usize, usize)> {
    if rect.width == 0 || rect.height == 0 {
        return None;
    }
    let left = (rect.x as i64).max(0);
    let top = (rect.y as i64).max(0);
    let right = rect.right_exclusive().min(target.width() as i64);
    let bottom = rect.bottom_exclusive().min(target.height() as i64);
    (left < right && top < bottom).then_some((
        left as usize,
        top as usize,
        right as usize,
        bottom as usize,
    ))
}

fn clip_line<T: RasterTarget>(
    target: &T,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
) -> Option<(i32, i32, i32, i32)> {
    if target.width() == 0 || target.height() == 0 {
        return None;
    }
    let max_x = (target.width() as i128 - 1).min(i32::MAX as i128);
    let max_y = (target.height() as i128 - 1).min(i32::MAX as i128);
    let (mut x0, mut y0, mut x1, mut y1) = (x0 as i128, y0 as i128, x1 as i128, y1 as i128);
    loop {
        let first = out_code(x0, y0, max_x, max_y);
        let second = out_code(x1, y1, max_x, max_y);
        if first | second == 0 {
            return Some((x0 as i32, y0 as i32, x1 as i32, y1 as i32));
        }
        if first & second != 0 {
            return None;
        }
        let outside = if first != 0 { first } else { second };
        let dx = x1 - x0;
        let dy = y1 - y0;
        let (x, y) = if outside & 8 != 0 {
            if dy == 0 {
                return None;
            }
            (x0 + dx * (max_y - y0) / dy, max_y)
        } else if outside & 4 != 0 {
            if dy == 0 {
                return None;
            }
            (x0 + dx * -y0 / dy, 0)
        } else if outside & 2 != 0 {
            if dx == 0 {
                return None;
            }
            (max_x, y0 + dy * (max_x - x0) / dx)
        } else {
            if dx == 0 {
                return None;
            }
            (0, y0 + dy * -x0 / dx)
        };
        if outside == first {
            x0 = x;
            y0 = y;
        } else {
            x1 = x;
            y1 = y;
        }
    }
}

fn out_code(x: i128, y: i128, max_x: i128, max_y: i128) -> u8 {
    (if x < 0 { 1 } else { 0 })
        | (if x > max_x { 2 } else { 0 })
        | (if y < 0 { 4 } else { 0 })
        | (if y > max_y { 8 } else { 0 })
}

fn integer_sqrt(value: u64) -> u32 {
    let mut low = 0u64;
    let mut high = (u32::MAX as u64).min(value).saturating_add(1);
    while low + 1 < high {
        let middle = (low + high) / 2;
        if middle <= value / middle {
            low = middle;
        } else {
            high = middle;
        }
    }
    low as u32
}

fn clamp_i32(value: i64) -> i32 {
    value.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{color::PixelFormat, surface::Surface};

    fn test_surface(bytes: &mut [u8]) -> Surface<'_> {
        Surface::new(
            bytes,
            8,
            8,
            32,
            PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn clips_primitives_and_draws_pixels_lines_and_rectangles() {
        let mut bytes = [0; 8 * 8 * 4];
        let mut surface = test_surface(&mut bytes);
        draw_pixel(&mut surface, -1, 0, Color::WHITE).unwrap();
        draw_line(&mut surface, -10, 0, 10, 0, Color::WHITE).unwrap();
        fill_rect(&mut surface, Rect::new(6, 6, 8, 8), Color::rgb(20, 30, 40)).unwrap();
        draw_rect(&mut surface, Rect::new(2, 2, 3, 3), Color::rgb(255, 0, 0)).unwrap();
        assert_eq!(surface.read_pixel(0, 0), Ok(Color::WHITE));
        assert_eq!(surface.read_pixel(7, 7), Ok(Color::rgb(20, 30, 40)));
        assert_eq!(surface.read_pixel(2, 2), Ok(Color::rgb(255, 0, 0)));
        assert_eq!(surface.read_pixel(3, 3), Ok(Color::rgb(0, 0, 0)));
    }

    #[test]
    fn draws_circles_rounded_rectangles_and_alpha() {
        let mut bytes = [0; 8 * 8 * 4];
        let mut surface = test_surface(&mut bytes);
        draw_circle(&mut surface, 3, 3, 2, Color::rgb(0, 255, 0), true).unwrap();
        draw_rounded_rect(
            &mut surface,
            Rect::new(0, 0, 8, 8),
            3,
            Color::rgba(255, 0, 0, 128),
            true,
        )
        .unwrap();
        assert_eq!(surface.read_pixel(0, 0), Ok(Color::rgb(0, 0, 0)));
        assert_eq!(surface.read_pixel(3, 3), Ok(Color::rgb(128, 127, 0)));
    }

    #[test]
    fn tracks_dirty_region_union_and_reset() {
        let mut dirty = DirtyRegion::new();
        dirty.mark(Rect::new(4, 5, 2, 3));
        dirty.mark(Rect::new(1, 2, 3, 4));
        assert_eq!(dirty.take(), Some(Rect::new(1, 2, 5, 6)));
        assert_eq!(dirty.take(), None);
    }

    #[test]
    fn alpha_blends_clipped_images_and_copies_offscreen_regions() {
        let mut source_bytes = [0; 8 * 8 * 4];
        let mut source = test_surface(&mut source_bytes);
        clear(&mut source, Color::rgb(0, 0, 255)).unwrap();
        let image_pixels = [Color::rgb(255, 0, 0), Color::rgba(0, 255, 0, 128)];
        let image = ImageView::new(2, 1, &image_pixels).unwrap();
        draw_image(&mut source, image, -1, 0).unwrap();
        assert_eq!(source.read_pixel(0, 0), Ok(Color::rgb(0, 128, 127)));

        let mut destination_bytes = [0; 8 * 8 * 4];
        let mut destination = test_surface(&mut destination_bytes);
        copy_region(&source, &mut destination, Rect::new(0, 0, 1, 1)).unwrap();
        assert_eq!(destination.read_pixel(0, 0), Ok(Color::rgb(0, 128, 127)));
        assert_eq!(destination.read_pixel(1, 0), Ok(Color::BLACK));
    }

    #[test]
    fn clipping_rejects_lines_outside_target() {
        let mut bytes = [0; 8 * 8 * 4];
        let mut surface = test_surface(&mut bytes);
        draw_line(&mut surface, -10, -5, -2, -1, Color::WHITE).unwrap();
        assert_eq!(surface.read_pixel(0, 0), Ok(Color::BLACK));
    }

    #[test]
    fn clips_extreme_line_coordinates_without_integer_overflow() {
        let mut bytes = [0; 8 * 8 * 4];
        let mut surface = test_surface(&mut bytes);
        draw_line(
            &mut surface,
            i32::MIN,
            i32::MIN,
            i32::MAX,
            i32::MAX,
            Color::WHITE,
        )
        .unwrap();
        assert_eq!(surface.read_pixel(0, 0), Ok(Color::WHITE));
        assert_eq!(surface.read_pixel(7, 7), Ok(Color::WHITE));
    }
}
