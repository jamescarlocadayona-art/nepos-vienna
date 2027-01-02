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
    if let Err(error) = shell.restore_persistent_settings(
        &crate::kernel::load_desktop_settings(),
        crate::hardware_runtime::persistent_volume_available(),
    ) {
        kprintln!("desktop: persistent settings rejected: {:?}", error);
    }
    shell.set_service_statuses(crate::kernel::service_statuses());
    let (persistence_available, persistence_writable, partition_lba, recovery_status, devices) =
        crate::kernel::persistent_storage_snapshot();
    shell.set_persistent_diagnostics(
        crate::kernel::persistent_log_records(),
        devices,
        persistence_available,
        persistence_writable,
        partition_lba,
        recovery_status,
    );
    let mut settings_sequence = shell.settings().change_sequence();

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
    crate::kernel::mark_desktop_started();
    let (persistence_available, persistence_writable, partition_lba, recovery_status, devices) =
        crate::kernel::persistent_storage_snapshot();
    shell.set_persistent_diagnostics(
        crate::kernel::persistent_log_records(),
        devices,
        persistence_available,
        persistence_writable,
        partition_lba,
        recovery_status,
    );
    let mut last_second = rtc::read_time().map(|time| time.second);
    let mut poll_counter = 0usize;
    loop {
        match input.poll_event() {
            Ok(Some(event)) => {
                match event {
                    nepos_kernel::devices::InputEvent::Key { code, pressed } => {
                        kprintln!("input: keyboard event code={} pressed={}", code, pressed)
                    }
                    nepos_kernel::devices::InputEvent::Pointer {
                        delta_x,
                        delta_y,
                        buttons,
                    } => kprintln!(
                        "input: mouse event dx={} dy={} buttons={}",
                        delta_x,
                        delta_y,
                        buttons
                    ),
                }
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
                    let next_sequence = shell.settings().change_sequence();
                    if next_sequence != settings_sequence {
                        let persisted = crate::kernel::persist_desktop_settings(
                            &shell.persistent_desktop_settings(),
                        );
                        match persisted {
                            Ok(_) => kprintln!("settings: persistent desktop preferences saved"),
                            Err(error) => {
                                kprintln!("settings: persistent save failed: {:?}", error)
                            }
                        }
                        if let Err(error) = shell.set_settings_save_result(persisted.is_ok()) {
                            kprintln!("settings: status display failed: {:?}", error);
                        }
                        settings_sequence = next_sequence;
                    }
                    if let Some((id, action)) = shell.take_service_action() {
                        let result = crate::kernel::service_action(id, action);
                        match result {
                            Ok(()) => kprintln!("desktop: service action {} completed", action),
                            Err(error) => {
                                kprintln!("desktop: service action {} failed: {:?}", action, error)
                            }
                        }
                        if let Err(error) = shell.set_service_action_result(action, result) {
                            kprintln!(
                                "desktop: service operation status render failed: {:?}",
                                error
                            );
                        }
                        shell.set_service_statuses(crate::kernel::service_statuses());
                        let (available, writable, partition_lba, recovery_status, devices) =
                            crate::kernel::persistent_storage_snapshot();
                        shell.set_persistent_diagnostics(
                            crate::kernel::persistent_log_records(),
                            devices,
                            available,
                            writable,
                            partition_lba,
                            recovery_status,
                        );
                        let (clock_bytes, date_bytes) = clock_buffers();
                        let clock = core::str::from_utf8(&clock_bytes).unwrap_or(FALLBACK_CLOCK);
                        let date = core::str::from_utf8(&date_bytes).unwrap_or(FALLBACK_DATE);
                        let _ = shell.render(&mut framebuffer, clock, date);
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
                    kprintln!(
                        "interrupts: PIT ticks={} desktop loop active",
                        crate::arch::x86_64::apic::pit_count()
                    );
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
