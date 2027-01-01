use limine::{
    framebuffer::{Framebuffer, MemoryModel},
    memory_map::EntryType,
    response::MemoryMapResponse,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MemorySummary {
    pub total_bytes: u64,
    pub usable_bytes: u64,
    pub acpi_reclaimable_bytes: u64,
    pub acpi_nvs_bytes: u64,
    pub bootloader_reclaimable_bytes: u64,
    pub framebuffer_bytes: u64,
    pub bad_bytes: u64,
    pub entry_count: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HardwareInfoError {
    MemorySizeOverflow,
    InvalidFramebufferDimensions,
    InvalidFramebufferPitch,
    UnsupportedFramebufferFormat,
    InvalidFramebufferMasks,
    FramebufferAddressMissing,
    InvalidFramebufferAddress,
}

impl MemorySummary {
    pub fn from_limine(map: &MemoryMapResponse) -> Result<Self, HardwareInfoError> {
        let mut summary = Self::default();
        for entry in map.entries() {
            summary.total_bytes = summary
                .total_bytes
                .checked_add(entry.length)
                .ok_or(HardwareInfoError::MemorySizeOverflow)?;
            summary.entry_count += 1;
            match entry.entry_type {
                EntryType::USABLE => {
                    summary.usable_bytes = summary
                        .usable_bytes
                        .checked_add(entry.length)
                        .ok_or(HardwareInfoError::MemorySizeOverflow)?;
                }
                EntryType::ACPI_RECLAIMABLE => {
                    summary.acpi_reclaimable_bytes = summary
                        .acpi_reclaimable_bytes
                        .checked_add(entry.length)
                        .ok_or(HardwareInfoError::MemorySizeOverflow)?;
                }
                EntryType::ACPI_NVS => {
                    summary.acpi_nvs_bytes = summary
                        .acpi_nvs_bytes
                        .checked_add(entry.length)
                        .ok_or(HardwareInfoError::MemorySizeOverflow)?;
                }
                EntryType::BOOTLOADER_RECLAIMABLE => {
                    summary.bootloader_reclaimable_bytes = summary
                        .bootloader_reclaimable_bytes
                        .checked_add(entry.length)
                        .ok_or(HardwareInfoError::MemorySizeOverflow)?;
                }
                EntryType::FRAMEBUFFER => {
                    summary.framebuffer_bytes = summary
                        .framebuffer_bytes
                        .checked_add(entry.length)
                        .ok_or(HardwareInfoError::MemorySizeOverflow)?;
                }
                _ => {}
            }
        }
        summary.bad_bytes = map
            .entries()
            .iter()
            .filter(|entry| entry.entry_type == EntryType::BAD_MEMORY)
            .try_fold(0u64, |total, entry| total.checked_add(entry.length))
            .ok_or(HardwareInfoError::MemorySizeOverflow)?;
        Ok(summary)
    }

    pub const fn reserved_bytes(&self) -> Option<u64> {
        self.total_bytes.checked_sub(self.usable_bytes)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FramebufferInfo {
    pub address: usize,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bits_per_pixel: u16,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
    pub byte_len: usize,
}

impl FramebufferInfo {
    pub fn from_limine(framebuffer: &Framebuffer<'_>) -> Result<Self, HardwareInfoError> {
        let address = framebuffer.addr() as usize;
        if address == 0 {
            return Err(HardwareInfoError::FramebufferAddressMissing);
        }
        let width = framebuffer.width();
        let height = framebuffer.height();
        let pitch = framebuffer.pitch();
        let bits_per_pixel = framebuffer.bpp();
        if width == 0 || height == 0 || bits_per_pixel == 0 || bits_per_pixel % 8 != 0 {
            return Err(HardwareInfoError::InvalidFramebufferDimensions);
        }
        if framebuffer.memory_model() != MemoryModel::RGB {
            return Err(HardwareInfoError::UnsupportedFramebufferFormat);
        }
        let minimum_pitch = width
            .checked_mul((bits_per_pixel / 8) as u64)
            .ok_or(HardwareInfoError::InvalidFramebufferPitch)?;
        if pitch < minimum_pitch {
            return Err(HardwareInfoError::InvalidFramebufferPitch);
        }
        let byte_len = pitch
            .checked_mul(height)
            .and_then(|length| usize::try_from(length).ok())
            .ok_or(HardwareInfoError::InvalidFramebufferPitch)?;
        let address_end = address
            .checked_add(byte_len)
            .ok_or(HardwareInfoError::InvalidFramebufferAddress)?;
        if !is_canonical(address as u64) || !is_canonical((address_end - 1) as u64) {
            return Err(HardwareInfoError::InvalidFramebufferAddress);
        }
        let red_mask_size = framebuffer.red_mask_size();
        let red_mask_shift = framebuffer.red_mask_shift();
        let green_mask_size = framebuffer.green_mask_size();
        let green_mask_shift = framebuffer.green_mask_shift();
        let blue_mask_size = framebuffer.blue_mask_size();
        let blue_mask_shift = framebuffer.blue_mask_shift();
        if !mask_fits(red_mask_size, red_mask_shift, bits_per_pixel)
            || !mask_fits(green_mask_size, green_mask_shift, bits_per_pixel)
            || !mask_fits(blue_mask_size, blue_mask_shift, bits_per_pixel)
        {
            return Err(HardwareInfoError::InvalidFramebufferMasks);
        }
        Ok(Self {
            address,
            width,
            height,
            pitch,
            bits_per_pixel,
            red_mask_size,
            red_mask_shift,
            green_mask_size,
            green_mask_shift,
            blue_mask_size,
            blue_mask_shift,
            byte_len,
        })
    }
}

const fn is_canonical(address: u64) -> bool {
    let upper = address >> 48;
    let sign = (address >> 47) & 1;
    (sign == 0 && upper == 0) || (sign == 1 && upper == 0xffff)
}

fn mask_fits(size: u8, shift: u8, bits_per_pixel: u16) -> bool {
    size != 0 && (size as u16) + (shift as u16) <= bits_per_pixel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framebuffer_mask_validation_rejects_out_of_range_fields() {
        assert!(mask_fits(8, 16, 24));
        assert!(!mask_fits(9, 16, 24));
        assert!(!mask_fits(0, 0, 32));
    }
}
