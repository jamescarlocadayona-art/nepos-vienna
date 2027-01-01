use core::arch::asm;

#[inline]
pub unsafe fn outb(port: u16, value: u8) {
    // SAFETY: The caller must ensure this I/O port is valid for the active platform.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags))
    };
}

#[inline]
pub unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    // SAFETY: The caller must ensure this I/O port is valid for the active platform.
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags))
    };
    value
}

#[inline]
pub unsafe fn outl(port: u16, value: u32) {
    // SAFETY: The caller must ensure this I/O port is valid for the active platform.
    unsafe {
        asm!(
            "out dx, eax",
            in("dx") port,
            in("eax") value,
            options(nomem, nostack, preserves_flags)
        )
    };
}

#[inline]
pub unsafe fn inl(port: u16) -> u32 {
    let value: u32;
    // SAFETY: The caller must ensure this I/O port is valid for the active platform.
    unsafe {
        asm!(
            "in eax, dx",
            in("dx") port,
            out("eax") value,
            options(nomem, nostack, preserves_flags)
        )
    };
    value
}

pub struct X86PortIo;

// SAFETY: This implementation issues x86 port instructions; callers remain responsible for
// passing ports owned by an initialized device.
unsafe impl nepos_kernel::hal::PortIo for X86PortIo {
    unsafe fn read_u8(&mut self, port: u16) -> u8 {
        // SAFETY: The trait caller ensures the port is authorized.
        unsafe { inb(port) }
    }

    unsafe fn write_u8(&mut self, port: u16, value: u8) {
        // SAFETY: The trait caller ensures the port is authorized.
        unsafe { outb(port, value) };
    }

    unsafe fn read_u32(&mut self, port: u16) -> u32 {
        // SAFETY: The trait caller ensures the port is authorized.
        unsafe { inl(port) }
    }

    unsafe fn write_u32(&mut self, port: u16, value: u32) {
        // SAFETY: The trait caller ensures the port is authorized.
        unsafe { outl(port, value) };
    }
}

#[inline]
pub fn halt() -> ! {
    loop {
        // SAFETY: Halting with interrupts disabled is the kernel's terminal failure path.
        unsafe { asm!("cli; hlt", options(nomem, nostack)) };
    }
}
