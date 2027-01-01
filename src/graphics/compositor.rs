use super::{drawing::draw_image, image::ImageView, surface::RasterTarget, GraphicsError};

#[derive(Clone, Copy)]
pub struct CompositionLayer<'a> {
    pub image: ImageView<'a>,
    pub x: i32,
    pub y: i32,
}

pub trait Compositor {
    fn composite(
        &mut self,
        layers: &[CompositionLayer<'_>],
        target: &mut dyn RasterTarget,
    ) -> Result<(), GraphicsError>;
}

pub struct SoftwareCompositor;

impl Compositor for SoftwareCompositor {
    fn composite(
        &mut self,
        layers: &[CompositionLayer<'_>],
        target: &mut dyn RasterTarget,
    ) -> Result<(), GraphicsError> {
        for layer in layers {
            draw_image(target, layer.image, layer.x, layer.y)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{
        color::{Color, PixelFormat},
        surface::{RasterTarget, Surface},
    };

    #[test]
    fn software_compositor_blends_rgba_layers_in_order() {
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; 4];
        let mut target = Surface::new(&mut bytes, 1, 1, 4, format).unwrap();
        target.write_pixel(0, 0, Color::rgb(0, 0, 255)).unwrap();
        let lower_pixels = [Color::rgba(255, 0, 0, 128)];
        let upper_pixels = [Color::rgba(0, 255, 0, 128)];
        let layers = [
            CompositionLayer {
                image: ImageView::new(1, 1, &lower_pixels).unwrap(),
                x: 0,
                y: 0,
            },
            CompositionLayer {
                image: ImageView::new(1, 1, &upper_pixels).unwrap(),
                x: 0,
                y: 0,
            },
        ];
        SoftwareCompositor.composite(&layers, &mut target).unwrap();
        assert_eq!(target.read_pixel(0, 0), Ok(Color::rgb(64, 128, 63)));
    }
}
