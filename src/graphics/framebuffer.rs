use core::{marker::PhantomData, ptr::NonNull};

use crate::hardware::FramebufferInfo;

use super::{
    color::{Color, PixelFormat},
    surface::{pixel_offset, RasterTarget},
    GraphicsError,
};

pub struct FramebufferSurface<'a> {
    base: NonNull<u8>,
    width: usize,
    height: usize,
    pitch: usize,
    byte_len: usize,
    format: PixelFormat,
    _exclusive_mapping: PhantomData<&'a mut [u8]>,
}

impl<'a> FramebufferSurface<'a> {
    /// # Safety
    /// The bootloader-provided address must be mapped and writable for `byte_len` bytes.
    /// The caller must guarantee exclusive framebuffer access for the returned lifetime.
    pub unsafe fn from_boot_info(info: FramebufferInfo) -> Result<Self, GraphicsError> {
        let base = NonNull::new(info.address as *mut u8).ok_or(GraphicsError::InvalidBuffer)?;
        let width = usize::try_from(info.width).map_err(|_| GraphicsError::InvalidDimensions)?;
        let height = usize::try_from(info.height).map_err(|_| GraphicsError::InvalidDimensions)?;
        let pitch = usize::try_from(info.pitch).map_err(|_| GraphicsError::InvalidPitch)?;
        let byte_len = info.byte_len;
        if width == 0 || height == 0 || width > i32::MAX as usize || height > i32::MAX as usize {
            return Err(GraphicsError::InvalidDimensions);
        }
        let format = PixelFormat::new(
            info.bits_per_pixel,
            info.red_mask_size,
            info.red_mask_shift,
            info.green_mask_size,
            info.green_mask_shift,
            info.blue_mask_size,
            info.blue_mask_shift,
        )?;
        let minimum_pitch = width
            .checked_mul(format.bytes_per_pixel())
            .ok_or(GraphicsError::InvalidPitch)?;
        let required = pitch
            .checked_mul(height)
            .ok_or(GraphicsError::InvalidBuffer)?;
        if pitch < minimum_pitch || required > byte_len {
            return Err(GraphicsError::InvalidBuffer);
        }
        if byte_len > isize::MAX as usize {
            return Err(GraphicsError::InvalidBuffer);
        }
        let address_end = (base.as_ptr() as usize)
            .checked_add(byte_len)
            .ok_or(GraphicsError::AddressOverflow)?;
        if !is_canonical(base.as_ptr() as usize as u64) || !is_canonical((address_end - 1) as u64) {
            return Err(GraphicsError::InvalidBuffer);
        }

        let surface = Self {
            base,
            width,
            height,
            pitch,
            byte_len,
            format,
            _exclusive_mapping: PhantomData,
        };
        // Limine permits the framebuffer to contain uninitialized bytes. Initialize its whole
        // described range with volatile writes before any later operation may read a pixel.
        for offset in 0..byte_len {
            // SAFETY: The caller guarantees this full mapping is writable and exclusive.
            unsafe { core::ptr::write_volatile(surface.base.as_ptr().add(offset), 0) };
        }

        Ok(surface)
    }

    pub const fn pitch(&self) -> usize {
        self.pitch
    }

    pub const fn byte_len(&self) -> usize {
        self.byte_len
    }
}

const fn is_canonical(address: u64) -> bool {
    let upper = address >> 48;
    let sign = (address >> 47) & 1;
    (sign == 0 && upper == 0) || (sign == 1 && upper == 0xffff)
}

impl RasterTarget for FramebufferSurface<'_> {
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
        let mut bytes = [0; 4];
        for (index, byte) in bytes
            .iter_mut()
            .take(self.format.bytes_per_pixel())
            .enumerate()
        {
            // SAFETY: offset is checked against dimensions and the mapping was validated at init.
            *byte = unsafe { core::ptr::read_volatile(self.base.as_ptr().add(offset + index)) };
        }
        self.format.decode(&bytes)
    }

    fn write_pixel(&mut self, x: usize, y: usize, color: Color) -> Result<(), GraphicsError> {
        let offset = pixel_offset(self.width, self.height, self.pitch, self.format, x, y)?;
        let mut bytes = [0; 4];
        self.format.encode(color, &mut bytes);
        for (index, byte) in bytes.iter().take(self.format.bytes_per_pixel()).enumerate() {
            // SAFETY: offset is checked against dimensions and the mapping was validated at init.
            unsafe { core::ptr::write_volatile(self.base.as_ptr().add(offset + index), *byte) };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_and_bounds_checks_a_mapped_framebuffer() {
        let mut memory = std::boxed::Box::new([0xa5; 32]);
        let info = FramebufferInfo {
            address: memory.as_mut_ptr() as usize,
            width: 2,
            height: 2,
            pitch: 16,
            bits_per_pixel: 32,
            red_mask_size: 8,
            red_mask_shift: 16,
            green_mask_size: 8,
            green_mask_shift: 8,
            blue_mask_size: 8,
            blue_mask_shift: 0,
            byte_len: memory.len(),
        };
        // SAFETY: `memory` is live, writable, and exclusively borrowed for the test lifetime.
        let mut framebuffer = unsafe { FramebufferSurface::from_boot_info(info) }.unwrap();
        assert_eq!(framebuffer.byte_len(), 32);
        assert_eq!(framebuffer.base.as_ptr(), memory.as_mut_ptr());
        assert_eq!(*memory, [0; 32]);
        framebuffer
            .write_pixel(1, 1, Color::rgb(10, 20, 30))
            .unwrap();
        assert_eq!(framebuffer.read_pixel(1, 1), Ok(Color::rgb(10, 20, 30)));
        assert_eq!(
            framebuffer.write_pixel(2, 0, Color::WHITE),
            Err(GraphicsError::OutOfBounds)
        );
    }

    #[test]
    fn rejects_framebuffer_dimensions_exceeding_the_mapping() {
        let mut memory = std::boxed::Box::new([0; 4]);
        let info = FramebufferInfo {
            address: memory.as_mut_ptr() as usize,
            width: 2,
            height: 2,
            pitch: 8,
            bits_per_pixel: 32,
            red_mask_size: 8,
            red_mask_shift: 16,
            green_mask_size: 8,
            green_mask_shift: 8,
            blue_mask_size: 8,
            blue_mask_shift: 0,
            byte_len: memory.len(),
        };
        // SAFETY: The pointer is valid for four bytes; the constructor must reject the larger
        // framebuffer range before touching it.
        assert!(unsafe { FramebufferSurface::from_boot_info(info) }.is_err());
    }
}
