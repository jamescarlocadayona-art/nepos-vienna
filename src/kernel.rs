use core::panic::PanicInfo;

use crate::{arch::x86_64, boot, drivers::serial, hardware_runtime, kprintln, memory};
use nepos_kernel::hardware::FramebufferInfo;

pub fn init() -> ! {
    serial::init();
    kprintln!("NepOS Vienna kernel: booting");

    let boot_info = match boot::get() {
        Ok(info) => info,
        Err(error) => panic_message(error),
    };
    kprintln!(
        "initramfs: validated {} entries; read-only",
        boot_info.initramfs.entry_count()
    );
    kprintln!("boot environment: {:?}", boot_info.environment);
    if let Some(response) = boot_info.framebuffer {
        if let Some(framebuffer) = response.framebuffers().next() {
            if let Ok(info) = FramebufferInfo::from_limine(&framebuffer) {
                crate::crash_screen::register_framebuffer(info);
            }
        }
    }
    if x86_64::paging::set_hhdm(boot_info.hhdm.offset()).is_err() {
        panic_message("Limine returned a non-canonical HHDM offset");
    }
    let frames = match memory::physical::init(boot_info.memory_map) {
        Ok(frames) => frames,
        Err(error) => panic_message(error),
    };
    if frames == 0 {
        panic_message("physical allocator found no usable frames");
    }
    nepos_kernel::memory::heap::init();
    x86_64::gdt::init();
    x86_64::idt::init();
    if x86_64::irq::init_pic().is_err() {
        panic_message("legacy PIC initialization failed");
    }
    let cpu = x86_64::cpu::init();
    kprintln!(
        "CPU: {} family {} model {} stepping {}",
        cpu.vendor.as_str(),
        cpu.family,
        cpu.model,
        cpu.stepping
    );
    if let Some(brand) = cpu.brand_name() {
        kprintln!("CPU brand: {}", brand);
    }
    match cpu.physical_cores {
        Some(cores) => kprintln!(
            "CPU topology: {} logical processors, {} physical cores",
            cpu.logical_processors,
            cores
        ),
        None => kprintln!(
            "CPU topology: {} logical processors",
            cpu.logical_processors
        ),
    }
    kprintln!(
        "CPU features: APIC={} x2APIC={} MSR={} SSE2={} NX={} long-mode={}",
        cpu.features.apic,
        cpu.features.x2apic,
        cpu.features.msr,
        cpu.features.sse2,
        cpu.features.nx,
        cpu.features.long_mode
    );
    kprintln!("memory: {} usable frames", frames);
    kprintln!("GDT and IDT initialized; kernel startup complete");
    hardware_runtime::report(&boot_info);
    if let Some(response) = boot_info.framebuffer {
        if let Some(framebuffer) = response.framebuffers().next() {
            match FramebufferInfo::from_limine(&framebuffer) {
                Ok(info) => crate::desktop_runtime::run(info),
                Err(error) => {
                    kprintln!("desktop: invalid framebuffer metadata: {:?}", error);
                    fatal("invalid boot framebuffer metadata");
                }
            }
        }
    }
    kprintln!("desktop: no supported boot framebuffer; interactive shell unavailable");
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::BootFailure, None, None)
}

pub fn panic(_info: &PanicInfo<'_>) -> ! {
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::KernelPanic, None, None)
}

pub fn fatal(_message: &str) -> ! {
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::KernelFailure, None, None)
}

pub fn fatal_exception(vector: u64, error_code: u64, instruction_pointer: u64) -> ! {
    crate::crash_screen::stop(
        nepos_kernel::crash::CrashKind::from_exception(vector),
        Some(instruction_pointer),
        Some(error_code),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn kernel_unhandled_interrupt() -> ! {
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::CpuException, None, None)
}

fn panic_message(message: &'static str) -> ! {
    kprintln!("boot failure: {}", message);
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::BootFailure, None, None)
}
