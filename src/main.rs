#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
pub mod arch;
#[cfg(target_os = "none")]
pub mod boot;
#[cfg(target_os = "none")]
pub mod crash_screen;
#[cfg(target_os = "none")]
pub mod desktop_runtime;
#[cfg(target_os = "none")]
pub mod drivers;
#[cfg(target_os = "none")]
pub mod hardware_runtime;
#[cfg(target_os = "none")]
pub mod kernel;
#[cfg(target_os = "none")]
pub mod memory;
#[cfg(target_os = "none")]
pub mod task;

#[cfg(target_os = "none")]
core::arch::global_asm!(
    ".section .text.boot, \"ax\"",
    ".global _start",
    "_start:",
    "cli",
    "call kernel_main",
    "1:",
    "hlt",
    "jmp 1b",
);

#[cfg(target_os = "none")]
use core::panic::PanicInfo;

#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
pub extern "C" fn kernel_main() -> ! {
    kernel::init()
}

#[cfg(not(target_os = "none"))]
fn main() {
    println!(
        "NepOS kernel host test harness. Build the bare-metal target to produce the kernel ELF."
    );
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    kernel::panic(info)
}
