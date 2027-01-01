use crate::{
    drivers::{ps2::Ps2Input, rtc},
    kprintln,
};
use nepos_kernel::{
    desktop::{
        shell::DesktopShell,
        window::{MAX_WINDOWS, SURFACE_HEIGHT, SURFACE_WIDTH},
    },
    devices::{InputDevice, Ps2Controller},
    graphics::{display::DisplayOutput, framebuffer::FramebufferSurface, surface::RasterTarget},
    hardware::FramebufferInfo,
    memory::heap,
    services::LogLevel,
};

const FALLBACK_CLOCK: &str = "--:--";
const FALLBACK_DATE: &str = "-- -- --";

pub fn run(info: FramebufferInfo) -> ! {
    // SAFETY: Kernel startup has exclusive ownership of the bootloader framebuffer mapping.
    let mut framebuffer = match unsafe { FramebufferSurface::from_boot_info(info) } {
        Ok(framebuffer) => framebuffer,
        Err(error) => {
            kprintln!("desktop: framebuffer initialization failed: {:?}", error);
            crate::kernel::fatal("desktop framebuffer initialization failed");
        }
    };
    let display = framebuffer.info();
    let format = framebuffer.pixel_format();
    let bytes_per_pixel = format.bytes_per_pixel();
    let Some(surface_bytes) = MAX_WINDOWS
        .checked_mul(SURFACE_WIDTH)
        .and_then(|value| value.checked_mul(SURFACE_HEIGHT))
        .and_then(|value| value.checked_mul(bytes_per_pixel))
    else {
        kprintln!("desktop: window surface pool size overflow");
        crate::kernel::fatal("desktop window surface pool size overflow");
    };
    let surfaces = heap::kmalloc(surface_bytes, 16);
    if surfaces.is_null() {
        kprintln!(
            "desktop: cannot allocate {} bytes for independent window surfaces",
            surface_bytes
        );
        crate::kernel::fatal("desktop window surface allocation failed");
    }
    // SAFETY: kmalloc returned a unique allocation of `surface_bytes`, retained for the shell's
    // entire lifetime. It is not freed while the window manager borrows the pool.
    let surfaces = unsafe { core::slice::from_raw_parts_mut(surfaces, surface_bytes) };
    let mut shell = match DesktopShell::new(surfaces, format, display.width, display.height) {
        Ok(shell) => shell,
        Err(error) => {
            kprintln!("desktop: shell initialization failed: {:?}", error);
            crate::kernel::fatal("desktop shell initialization failed");
        }
    };

    let mut input = Ps2Input::new();
    match Ps2Controller::initialize(&mut input) {
        Ok(()) => kprintln!(
            "input: PS/2 keyboard polling active; mouse={}",
            input.mouse_available()
        ),
        Err(error) => {
            kprintln!("input: PS/2 controller unavailable: {:?}", error);
            let (clock_bytes, date_bytes) = clock_buffers();
            let clock = core::str::from_utf8(&clock_bytes).unwrap_or(FALLBACK_CLOCK);
            let date = core::str::from_utf8(&date_bytes).unwrap_or(FALLBACK_DATE);
            if let Err(error) = shell.render(&mut framebuffer, clock, date) {
                kprintln!("desktop: initial render failed: {:?}", error);
                crate::kernel::fatal("desktop initial render failed");
            }
            crate::kernel::fatal("desktop input initialization failed");
        }
    }
    kprintln!(
        "desktop: NepOS Vienna Aero started at {}x{}; software composition",
        display.width,
        display.height
    );
    redraw(&mut shell, &mut framebuffer);
    let mut last_second = rtc::read_time().map(|time| time.second);
    let mut poll_counter = 0usize;
    loop {
        match input.poll_event() {
            Ok(Some(event)) => {
                let mut next_event = Some(event);
                for _ in 0..32 {
                    let Some(event) = next_event else {
                        break;
                    };
                    if let Err(error) = shell.process_event(event) {
                        kprintln!("desktop: input event rejected: {:?}", error);
                        if let Err(log_error) = shell.record_system_event(
                            LogLevel::Error,
                            "desktop",
                            "input event was rejected",
                        ) {
                            kprintln!("desktop: failed to record event: {:?}", log_error);
                        }
                    }
                    next_event = match input.poll_event() {
                        Ok(event) => event,
                        Err(error) => {
                            kprintln!("input: PS/2 polling failed: {:?}", error);
                            crate::kernel::fatal("desktop input polling failed");
                        }
                    };
                }
                redraw(&mut shell, &mut framebuffer);
            }
            Ok(None) => {
                poll_counter = poll_counter.wrapping_add(1);
                if poll_counter % 100_000 == 0 {
                    if let Some(time) = rtc::read_time() {
                        if last_second != Some(time.second) {
                            last_second = Some(time.second);
                            redraw(&mut shell, &mut framebuffer);
                        }
                    }
                }
                core::hint::spin_loop();
            }
            Err(error) => {
                kprintln!("input: PS/2 polling failed: {:?}", error);
                crate::kernel::fatal("desktop input polling failed");
            }
        }
    }
}

fn redraw(shell: &mut DesktopShell<'_>, framebuffer: &mut FramebufferSurface<'_>) {
    let (clock_bytes, date_bytes) = clock_buffers();
    let clock = core::str::from_utf8(&clock_bytes).unwrap_or(FALLBACK_CLOCK);
    let date = core::str::from_utf8(&date_bytes).unwrap_or(FALLBACK_DATE);
    if let Err(error) = shell.render(framebuffer, clock, date) {
        kprintln!("desktop: render failed: {:?}", error);
        crate::kernel::fatal("desktop rendering failed");
    }
}

fn clock_buffers() -> ([u8; 5], [u8; 8]) {
    let mut clock = *b"--:--";
    let mut date = *b"-- -- --";
    if let Some(time) = rtc::read_time() {
        let _ = time.format_clock(&mut clock);
        let _ = time.format_date(&mut date);
    }
    (clock, date)
}
