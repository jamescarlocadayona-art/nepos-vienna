use crate::graphics::{
    color::PixelFormat,
    drawing::{self, Rect},
    surface::RasterTarget,
    GraphicsError,
};

pub(crate) struct WindowSurfaceView<'a> {
    pub pixels: &'a [u8],
    pub pitch: usize,
    pub width: usize,
    pub height: usize,
    pub format: PixelFormat,
}

pub(crate) fn composite_window_surface<T: RasterTarget>(
    target: &mut T,
    client: Rect,
    surface: WindowSurfaceView<'_>,
) -> Result<(), GraphicsError> {
    if client.width == 0 || client.height == 0 {
        return Ok(());
    }
    for y in 0..client.height as usize {
        let source_y = y * surface.height / client.height as usize;
        for x in 0..client.width as usize {
            let source_x = x * surface.width / client.width as usize;
            let offset = source_y * surface.pitch + source_x * surface.format.bytes_per_pixel();
            let color = surface
                .format
                .decode(&surface.pixels[offset..offset + surface.format.bytes_per_pixel()])?;
            drawing::draw_pixel(target, client.x + x as i32, client.y + y as i32, color)?;
        }
    }
    Ok(())
}
