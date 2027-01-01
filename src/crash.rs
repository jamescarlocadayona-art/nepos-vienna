use core::fmt::{self, Write};

use crate::{
    build_info::{BuildChannel, BuildMetadata},
    graphics::{
        color::Color,
        drawing::{self, Rect, TextAlign},
        font::BasicFont,
        surface::RasterTarget,
        text::draw_text,
        GraphicsError,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrashKind {
    KernelPanic,
    KernelFailure,
    BootFailure,
    InvalidMemoryAccess,
    DoubleFault,
    CpuException,
    CriticalDriverFailure,
    MemoryCorruption,
    OutOfMemory,
    FilesystemCorruption,
    CriticalServiceFailure,
    WatchdogTimeout,
}

impl CrashKind {
    pub const fn stop_code(self) -> &'static str {
        match self {
            Self::KernelPanic => "KERNEL_PANIC",
            Self::KernelFailure => "KERNEL_FAILURE",
            Self::BootFailure => "BOOT_FAILURE",
            Self::InvalidMemoryAccess => "PAGE_FAULT",
            Self::DoubleFault => "DOUBLE_FAULT",
            Self::CpuException => "CPU_EXCEPTION",
            Self::CriticalDriverFailure => "DRIVER_FAILURE",
            Self::MemoryCorruption => "MEMORY_CORRUPTION",
            Self::OutOfMemory => "OUT_OF_MEMORY",
            Self::FilesystemCorruption => "FILESYSTEM_CORRUPTION",
            Self::CriticalServiceFailure => "SERVICE_FAILURE",
            Self::WatchdogTimeout => "WATCHDOG_TIMEOUT",
        }
    }

    pub const fn from_exception(vector: u64) -> Self {
        match vector {
            8 => Self::DoubleFault,
            14 => Self::InvalidMemoryAccess,
            _ => Self::CpuException,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CrashReport {
    pub crash_id: u64,
    pub kind: CrashKind,
    pub instruction_pointer: Option<u64>,
    pub error_code: Option<u64>,
}

impl CrashReport {
    pub const fn new(
        crash_id: u64,
        kind: CrashKind,
        instruction_pointer: Option<u64>,
        error_code: Option<u64>,
    ) -> Self {
        Self {
            crash_id,
            kind,
            instruction_pointer,
            error_code,
        }
    }
}

pub fn render<T: RasterTarget>(target: &mut T, report: CrashReport) -> Result<(), GraphicsError> {
    if target.width() == 0 || target.height() == 0 {
        return Err(GraphicsError::InvalidDimensions);
    }
    drawing::clear(target, Color::rgb(7, 34, 78))?;

    let width = target.width();
    let height = target.height();
    let scale = (width / 640).min(height / 400).clamp(1, 3);
    let mut scaled = ScaledTarget {
        target,
        scale,
        width: width / scale,
        height: height / scale,
    };
    render_scaled(&mut scaled, report, BuildMetadata::current())
}

fn render_scaled<T: RasterTarget>(
    target: &mut T,
    report: CrashReport,
    build: BuildMetadata,
) -> Result<(), GraphicsError> {
    let bands = 24usize.min(target.height().max(1));
    for band in 0..bands {
        let y0 = target.height() * band / bands;
        let y1 = target.height() * (band + 1) / bands;
        let blend = band as u32 * 255 / bands as u32;
        let channel = |top: u8, bottom: u8| {
            ((top as u32 * (255 - blend) + bottom as u32 * blend) / 255) as u8
        };
        drawing::fill_rect(
            target,
            Rect::new(0, y0 as i32, target.width() as u32, (y1 - y0) as u32),
            Color::rgb(channel(5, 20), channel(26, 83), channel(63, 151)),
        )?;
    }

    let center_x = (target.width() / 2) as i32;
    let compact = target.height() < 320;
    let icon_y = if compact {
        (target.height() / 7).max(26) as i32
    } else {
        (target.height() / 5).max(38) as i32
    };
    draw_crash_icon(target, center_x, icon_y)?;

    let title_y = if compact { icon_y + 28 } else { icon_y + 42 };
    let line = if compact { 15 } else { 20 };
    draw_centered(target, "NEPOS VIENNA", center_x, title_y, Color::WHITE)?;
    draw_centered(
        target,
        "SYSTEM FAILURE",
        center_x,
        title_y + line,
        Color::WHITE,
    )?;
    draw_centered(
        target,
        "An unrecoverable kernel error stopped NepOS.",
        center_x,
        title_y + line * 2 + 8,
        Color::rgb(224, 239, 255),
    )?;

    let details_y = title_y + line * 2 + 34;
    draw_centered(
        target,
        "STOP CODE:",
        center_x,
        details_y,
        Color::rgb(205, 230, 255),
    )?;
    draw_centered(
        target,
        report.kind.stop_code(),
        center_x,
        details_y + line,
        Color::WHITE,
    )?;
    draw_number(
        target,
        "CRASH ID",
        report.crash_id,
        center_x,
        details_y + line * 2,
    )?;

    let mut next_y = details_y + line * 3;
    if let Some(instruction_pointer) = report.instruction_pointer {
        draw_number(target, "RIP", instruction_pointer, center_x, next_y)?;
        next_y += line;
    }
    if let Some(error_code) = report.error_code {
        draw_number(target, "ERROR", error_code, center_x, next_y)?;
        next_y += line;
    }
    let channel = match build.channel {
        BuildChannel::Development => "DEVELOPMENT",
        BuildChannel::Beta => "BETA",
        BuildChannel::ReleaseCandidate => "RC",
        BuildChannel::Stable => "STABLE",
    };
    let mut version_line = FixedText::<80>::new();
    let _ = write!(
        &mut version_line,
        "NEPOS {} {} BUILD {}",
        build.version, channel, build.build_number
    );
    if let Some(text) = version_line.as_str() {
        draw_centered(
            target,
            text,
            center_x,
            next_y + 3,
            Color::rgb(205, 230, 255),
        )?;
    }

    let footer_y = (target.height() as i32 - if compact { 18 } else { 38 }).max(next_y + line);
    draw_centered(
        target,
        "NO DUMP OR RECOVERY SERVICE IS AVAILABLE.",
        center_x,
        footer_y,
        Color::rgb(224, 239, 255),
    )?;
    draw_centered(
        target,
        "RESTART THE COMPUTER MANUALLY.",
        center_x,
        footer_y + line,
        Color::WHITE,
    )
}

fn draw_crash_icon<T: RasterTarget>(
    target: &mut T,
    center_x: i32,
    center_y: i32,
) -> Result<(), GraphicsError> {
    drawing::draw_rounded_rect(
        target,
        Rect::new(center_x - 25, center_y - 21, 50, 42),
        3,
        Color::WHITE,
        false,
    )?;
    drawing::draw_line(
        target,
        center_x - 13,
        center_y - 8,
        center_x - 7,
        center_y - 2,
        Color::WHITE,
    )?;
    drawing::draw_line(
        target,
        center_x - 13,
        center_y - 2,
        center_x - 7,
        center_y - 8,
        Color::WHITE,
    )?;
    drawing::draw_line(
        target,
        center_x + 7,
        center_y - 8,
        center_x + 13,
        center_y - 2,
        Color::WHITE,
    )?;
    drawing::draw_line(
        target,
        center_x + 7,
        center_y - 2,
        center_x + 13,
        center_y - 8,
        Color::WHITE,
    )?;
    drawing::draw_line(
        target,
        center_x - 10,
        center_y + 10,
        center_x,
        center_y + 5,
        Color::WHITE,
    )?;
    drawing::draw_line(
        target,
        center_x,
        center_y + 5,
        center_x + 10,
        center_y + 10,
        Color::WHITE,
    )?;
    drawing::draw_line(
        target,
        center_x - 21,
        center_y + 27,
        center_x + 21,
        center_y + 27,
        Color::WHITE,
    )
}

fn draw_centered<T: RasterTarget>(
    target: &mut T,
    text: &str,
    center_x: i32,
    y: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    draw_text(
        target,
        &BasicFont,
        text,
        center_x,
        y,
        color,
        TextAlign::Center,
    )
}

fn draw_number<T: RasterTarget>(
    target: &mut T,
    label: &str,
    value: u64,
    center_x: i32,
    y: i32,
) -> Result<(), GraphicsError> {
    let mut line = FixedText::<64>::new();
    let _ = write!(&mut line, "{}: 0x{:016X}", label, value);
    if let Some(text) = line.as_str() {
        draw_centered(target, text, center_x, y, Color::WHITE)?;
    }
    Ok(())
}

struct FixedText<const N: usize> {
    bytes: [u8; N],
    length: usize,
}

impl<const N: usize> FixedText<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            length: 0,
        }
    }

    fn as_str(&self) -> Option<&str> {
        core::str::from_utf8(&self.bytes[..self.length]).ok()
    }
}

impl<const N: usize> Write for FixedText<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let Some(end) = self.length.checked_add(value.len()) else {
            return Err(fmt::Error);
        };
        if end > N {
            return Err(fmt::Error);
        }
        self.bytes[self.length..end].copy_from_slice(value.as_bytes());
        self.length = end;
        Ok(())
    }
}

struct ScaledTarget<'a, T> {
    target: &'a mut T,
    scale: usize,
    width: usize,
    height: usize,
}

impl<T: RasterTarget> RasterTarget for ScaledTarget<'_, T> {
    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn pixel_format(&self) -> crate::graphics::color::PixelFormat {
        self.target.pixel_format()
    }

    fn read_pixel(&self, x: usize, y: usize) -> Result<Color, GraphicsError> {
        if x >= self.width || y >= self.height {
            return Err(GraphicsError::OutOfBounds);
        }
        self.target.read_pixel(x * self.scale, y * self.scale)
    }

    fn write_pixel(&mut self, x: usize, y: usize, color: Color) -> Result<(), GraphicsError> {
        if x >= self.width || y >= self.height {
            return Err(GraphicsError::OutOfBounds);
        }
        let origin_x = x * self.scale;
        let origin_y = y * self.scale;
        for offset_y in 0..self.scale {
            for offset_x in 0..self.scale {
                self.target
                    .write_pixel(origin_x + offset_x, origin_y + offset_y, color)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{color::PixelFormat, surface::Surface};

    #[test]
    fn exception_vectors_map_only_known_kernel_faults() {
        assert_eq!(CrashKind::from_exception(8), CrashKind::DoubleFault);
        assert_eq!(
            CrashKind::from_exception(14),
            CrashKind::InvalidMemoryAccess
        );
        assert_eq!(CrashKind::from_exception(2), CrashKind::CpuException);
    }

    #[test]
    fn crash_renderer_draws_safe_blue_screen_on_small_display() {
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut pixels = vec![0; 320 * 200 * 4];
        let mut surface = Surface::new(&mut pixels, 320, 200, 320 * 4, format).unwrap();
        render(
            &mut surface,
            CrashReport::new(1, CrashKind::KernelPanic, None, None),
        )
        .unwrap();
        assert_eq!(surface.read_pixel(0, 0), Ok(Color::rgb(5, 26, 63)));
        let white_pixels = (0..surface.height())
            .flat_map(|y| (0..surface.width()).map(move |x| (x, y)))
            .filter(|(x, y)| surface.read_pixel(*x, *y) == Ok(Color::WHITE))
            .count();
        assert!(white_pixels > 50);
    }
}
