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
                Err(error) => kprintln!("desktop: invalid framebuffer metadata: {:?}", error),
            }
        }
    }
    kprintln!("desktop: no supported boot framebuffer; interactive shell unavailable");
    x86_64::port::halt()
}

pub fn panic(info: &PanicInfo<'_>) -> ! {
    serial::init();
    kprintln!("KERNEL PANIC: {}", info);
    x86_64::port::halt()
}

pub fn fatal(message: &str) -> ! {
    serial::init();
    kprintln!("KERNEL FATAL: {}", message);
    x86_64::port::halt()
}

pub fn fatal_exception(vector: u64, error_code: u64, instruction_pointer: u64) -> ! {
    kprintln!(
        "CPU exception/interrupt: vector={} error=0x{:x} rip=0x{:x}",
        vector,
        error_code,
        instruction_pointer
    );
    x86_64::port::halt()
}

#[unsafe(no_mangle)]
pub extern "C" fn kernel_unhandled_interrupt() -> ! {
    fatal("unhandled CPU exception or interrupt")
}

fn panic_message(message: &'static str) -> ! {
    kprintln!("KERNEL PANIC: {}", message);
    x86_64::port::halt()
}
