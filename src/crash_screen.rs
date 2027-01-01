use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::{arch::x86_64::port, drivers::serial};
use nepos_kernel::{
    crash::{CrashKind, CrashReport},
    graphics::{
        color::{Color, PixelFormat},
        surface::RasterTarget,
        GraphicsError,
    },
    hardware::FramebufferInfo,
};

static CRASHING: AtomicBool = AtomicBool::new(false);
static NEXT_CRASH_ID: AtomicU64 = AtomicU64::new(1);
static FRAMEBUFFER_READY: AtomicBool = AtomicBool::new(false);
static FB_ADDRESS: AtomicU64 = AtomicU64::new(0);
static FB_WIDTH: AtomicU64 = AtomicU64::new(0);
static FB_HEIGHT: AtomicU64 = AtomicU64::new(0);
static FB_PITCH: AtomicU64 = AtomicU64::new(0);
static FB_BYTE_LEN: AtomicU64 = AtomicU64::new(0);
static FB_BPP: AtomicU64 = AtomicU64::new(0);
static FB_RED_SIZE: AtomicU64 = AtomicU64::new(0);
static FB_RED_SHIFT: AtomicU64 = AtomicU64::new(0);
static FB_GREEN_SIZE: AtomicU64 = AtomicU64::new(0);
static FB_GREEN_SHIFT: AtomicU64 = AtomicU64::new(0);
static FB_BLUE_SIZE: AtomicU64 = AtomicU64::new(0);
static FB_BLUE_SHIFT: AtomicU64 = AtomicU64::new(0);

pub fn register_framebuffer(info: FramebufferInfo) -> bool {
    let Ok(width) = usize::try_from(info.width) else {
        return false;
    };
    let Ok(height) = usize::try_from(info.height) else {
        return false;
    };
    let Ok(pitch) = usize::try_from(info.pitch) else {
        return false;
    };
    let Some(minimum_pitch) = width.checked_mul((info.bits_per_pixel / 8) as usize) else {
        return false;
    };
    let Some(required) = pitch.checked_mul(height) else {
        return false;
    };
    let Some(address_end) = info.address.checked_add(info.byte_len) else {
        return false;
    };
    if info.address == 0
        || width == 0
        || height == 0
        || width > i32::MAX as usize
        || height > i32::MAX as usize
        || pitch < minimum_pitch
        || required > info.byte_len
        || info.byte_len > isize::MAX as usize
        || !canonical(info.address as u64)
        || !canonical((address_end - 1) as u64)
        || PixelFormat::new(
            info.bits_per_pixel,
            info.red_mask_size,
            info.red_mask_shift,
            info.green_mask_size,
            info.green_mask_shift,
            info.blue_mask_size,
            info.blue_mask_shift,
        )
        .is_err()
    {
        return false;
    }

    FB_ADDRESS.store(info.address as u64, Ordering::Relaxed);
    FB_WIDTH.store(info.width, Ordering::Relaxed);
    FB_HEIGHT.store(info.height, Ordering::Relaxed);
    FB_PITCH.store(info.pitch, Ordering::Relaxed);
    FB_BYTE_LEN.store(info.byte_len as u64, Ordering::Relaxed);
    FB_BPP.store(info.bits_per_pixel as u64, Ordering::Relaxed);
    FB_RED_SIZE.store(info.red_mask_size as u64, Ordering::Relaxed);
    FB_RED_SHIFT.store(info.red_mask_shift as u64, Ordering::Relaxed);
    FB_GREEN_SIZE.store(info.green_mask_size as u64, Ordering::Relaxed);
    FB_GREEN_SHIFT.store(info.green_mask_shift as u64, Ordering::Relaxed);
    FB_BLUE_SIZE.store(info.blue_mask_size as u64, Ordering::Relaxed);
    FB_BLUE_SHIFT.store(info.blue_mask_shift as u64, Ordering::Relaxed);
    FRAMEBUFFER_READY.store(true, Ordering::Release);
    true
}

pub fn stop(kind: CrashKind, instruction_pointer: Option<u64>, error_code: Option<u64>) -> ! {
    // SAFETY: Fatal handling must not be interrupted by ordinary maskable IRQ handlers.
    unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
    if CRASHING.swap(true, Ordering::AcqRel) {
        port::halt();
    }

    let crash_id = NEXT_CRASH_ID.fetch_add(1, Ordering::Relaxed);
    let report = CrashReport::new(crash_id, kind, instruction_pointer, error_code);
    serial::init();
    let build = nepos_kernel::build_info::BuildMetadata::current();
    serial::emergency_write(format_args!(
        "NEPOS CRASH id={:016X} stop={} version={} build={}\r\n",
        report.crash_id,
        report.kind.stop_code(),
        build.version,
        build.build_number
    ));
    if let Some(rip) = report.instruction_pointer {
        serial::emergency_write(format_args!("NEPOS CRASH rip=0x{:016X}\r\n", rip));
    }
    if let Some(error) = report.error_code {
        serial::emergency_write(format_args!("NEPOS CRASH error=0x{:016X}\r\n", error));
    }

    if let Some(info) = framebuffer_info() {
        if let Some(mut target) = CrashFramebuffer::new(info) {
            if nepos_kernel::crash::render(&mut target, report).is_err() {
                serial::emergency_write(format_args!(
                    "NEPOS CRASH framebuffer rendering failed\r\n"
                ));
            }
        }
    }
    port::halt()
}

fn framebuffer_info() -> Option<FramebufferInfo> {
    if !FRAMEBUFFER_READY.load(Ordering::Acquire) {
        return None;
    }
    Some(FramebufferInfo {
        address: usize::try_from(FB_ADDRESS.load(Ordering::Relaxed)).ok()?,
        width: FB_WIDTH.load(Ordering::Relaxed),
        height: FB_HEIGHT.load(Ordering::Relaxed),
        pitch: FB_PITCH.load(Ordering::Relaxed),
        byte_len: usize::try_from(FB_BYTE_LEN.load(Ordering::Relaxed)).ok()?,
        bits_per_pixel: u16::try_from(FB_BPP.load(Ordering::Relaxed)).ok()?,
        red_mask_size: u8::try_from(FB_RED_SIZE.load(Ordering::Relaxed)).ok()?,
        red_mask_shift: u8::try_from(FB_RED_SHIFT.load(Ordering::Relaxed)).ok()?,
        green_mask_size: u8::try_from(FB_GREEN_SIZE.load(Ordering::Relaxed)).ok()?,
        green_mask_shift: u8::try_from(FB_GREEN_SHIFT.load(Ordering::Relaxed)).ok()?,
        blue_mask_size: u8::try_from(FB_BLUE_SIZE.load(Ordering::Relaxed)).ok()?,
        blue_mask_shift: u8::try_from(FB_BLUE_SHIFT.load(Ordering::Relaxed)).ok()?,
    })
}

const fn canonical(address: u64) -> bool {
    let upper = address >> 48;
    let sign = (address >> 47) & 1;
    (sign == 0 && upper == 0) || (sign == 1 && upper == 0xffff)
}

struct CrashFramebuffer {
    info: FramebufferInfo,
    format: PixelFormat,
    width: usize,
    height: usize,
    pitch: usize,
}

impl CrashFramebuffer {
    fn new(info: FramebufferInfo) -> Option<Self> {
        let format = PixelFormat::new(
            info.bits_per_pixel,
            info.red_mask_size,
            info.red_mask_shift,
            info.green_mask_size,
            info.green_mask_shift,
            info.blue_mask_size,
            info.blue_mask_shift,
        )
        .ok()?;
        Some(Self {
            info,
            format,
            width: usize::try_from(info.width).ok()?,
            height: usize::try_from(info.height).ok()?,
            pitch: usize::try_from(info.pitch).ok()?,
        })
    }

    fn offset(&self, x: usize, y: usize) -> Result<usize, GraphicsError> {
        if x >= self.width || y >= self.height {
            return Err(GraphicsError::OutOfBounds);
        }
        let offset = y
            .checked_mul(self.pitch)
            .and_then(|row| row.checked_add(x.checked_mul(self.format.bytes_per_pixel())?))
            .ok_or(GraphicsError::AddressOverflow)?;
        let end = offset
            .checked_add(self.format.bytes_per_pixel())
            .ok_or(GraphicsError::AddressOverflow)?;
        if end > self.info.byte_len {
            return Err(GraphicsError::OutOfBounds);
        }
        Ok(offset)
    }
}

impl RasterTarget for CrashFramebuffer {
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
        let offset = self.offset(x, y)?;
        let mut bytes = [0; 4];
        for (index, byte) in bytes
            .iter_mut()
            .take(self.format.bytes_per_pixel())
            .enumerate()
        {
            // SAFETY: `offset` was checked against the registered framebuffer mapping.
            *byte = unsafe {
                core::ptr::read_volatile((self.info.address as *const u8).add(offset + index))
            };
        }
        self.format.decode(&bytes)
    }

    fn write_pixel(&mut self, x: usize, y: usize, color: Color) -> Result<(), GraphicsError> {
        let offset = self.offset(x, y)?;
        let mut bytes = [0; 4];
        self.format.encode(color, &mut bytes);
        for (index, byte) in bytes.iter().take(self.format.bytes_per_pixel()).enumerate() {
            // SAFETY: `offset` was checked against the registered writable framebuffer mapping.
            unsafe {
                core::ptr::write_volatile((self.info.address as *mut u8).add(offset + index), *byte)
            };
        }
        Ok(())
    }
}
