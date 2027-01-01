use core::fmt::{self, Write};

use crate::arch::x86_64::port::{inb, outb};

const COM1: u16 = 0x3f8;

pub fn init() {
    // SAFETY: COM1 is the conventional PC serial port; the kernel targets x86_64 PC-compatible
    // firmware. Output is used only for diagnostics, with polling and no IRQ dependency.
    unsafe {
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x80);
        outb(COM1, 0x03);
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03);
        outb(COM1 + 2, 0xc7);
        outb(COM1 + 4, 0x0b);
    }
}

pub fn write(args: fmt::Arguments<'_>) {
    let _ = Serial.write_fmt(args);
}

struct Serial;

impl Write for Serial {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        for byte in value.bytes() {
            // SAFETY: COM1 was initialized and the data register is polled until ready.
            unsafe {
                while inb(COM1 + 5) & 0x20 == 0 {
                    core::hint::spin_loop();
                }
                outb(COM1, byte);
            }
        }
        Ok(())
    }
}

#[macro_export]
macro_rules! kprintln {
    ($($arg:tt)*) => {{
        $crate::drivers::serial::write(format_args!($($arg)*));
        $crate::drivers::serial::write(format_args!("\r\n"));
    }};
}
