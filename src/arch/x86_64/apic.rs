use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::kprintln;

use super::port::{inb, outb};

const IA32_APIC_BASE: u32 = 0x1b;
const LAPIC_EOI: u32 = 0xb0;
const LAPIC_SVR: u32 = 0xf0;
const IOAPIC_IOWIN: u32 = 0x10;
const IOREDTBL_BASE: u32 = 0x10;

static INITIALIZED: AtomicBool = AtomicBool::new(false);
static LAPIC_ADDRESS: AtomicU64 = AtomicU64::new(0);
static IOAPIC_ADDRESS: AtomicU64 = AtomicU64::new(0);
static PIT_COUNTS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApicError {
    NoLocalApic,
    NoIoApic,
    InvalidAddress,
    CpuApicUnsupported,
}

pub fn init(
    _hhdm_offset: u64,
    local_apic_address: u64,
    io_apic_address: u64,
    irq0_gsi: u32,
) -> Result<(), ApicError> {
    if INITIALIZED.load(Ordering::Acquire) {
        return Ok(());
    }
    if local_apic_address == 0 {
        return Err(ApicError::NoLocalApic);
    }
    if io_apic_address == 0 {
        return Err(ApicError::NoIoApic);
    }
    let lapic = crate::arch::x86_64::paging::map_mmio(local_apic_address, 0x1000)
        .map_err(|_| ApicError::InvalidAddress)? as u64;
    let ioapic = crate::arch::x86_64::paging::map_mmio(io_apic_address, 0x100)
        .map_err(|_| ApicError::InvalidAddress)? as u64;

    unsafe {
        let apic_base = read_msr(IA32_APIC_BASE);
        write_msr(IA32_APIC_BASE, apic_base | (1 << 11));
    }
    LAPIC_ADDRESS.store(lapic, Ordering::Release);
    IOAPIC_ADDRESS.store(ioapic, Ordering::Release);

    // Disable and remap the legacy PIC so it cannot issue in-kernel interrupt floods.
    unsafe {
        super::port::outb(0x21, 0xff);
        super::port::outb(0xa1, 0xff);
    }

    unsafe {
        lapic_write(
            lapic,
            LAPIC_SVR,
            lapic_read(lapic, LAPIC_SVR) | 0x100 | 0xff,
        );
    }

    // IRQ0 (PIT) is routed through the MADT override GSI, normally GSI 2.
    unsafe {
        ioapic_write(ioapic, (IOREDTBL_BASE + (irq0_gsi * 2)) as u32, 32);
        ioapic_write(ioapic, (IOREDTBL_BASE + (irq0_gsi * 2) + 1) as u32, 0);
    }

    // Route common ISA keyboard and mouse sources to vectors 33 and 44.
    // IRQ delivery remains software-polled by the desktop; these routes prove
    // interrupt routing and prevent PIC compatibility IRQ delivery.
    unsafe {
        ioapic_write(ioapic, IOREDTBL_BASE + 1 * 2, 33);
        ioapic_write(ioapic, IOREDTBL_BASE + 1 * 2 + 1, 0);
        ioapic_write(ioapic, IOREDTBL_BASE + 12 * 2, 44);
        ioapic_write(ioapic, IOREDTBL_BASE + 12 * 2 + 1, 0);
    }

    program_pit(100);
    INITIALIZED.store(true, Ordering::Release);
    kprintln!(
        "APIC: xAPIC LAPIC=0x{:x} IOAPIC=0x{:x} PIT GSI={} vector=32",
        lapic,
        ioapic,
        irq0_gsi
    );
    Ok(())
}

pub fn initialized() -> bool {
    INITIALIZED.load(Ordering::Acquire)
}

pub fn send_eoi() {
    let lapic = LAPIC_ADDRESS.load(Ordering::Acquire);
    if lapic != 0 {
        unsafe { lapic_write(lapic, LAPIC_EOI, 0) };
    }
}

pub fn pit_count() -> u64 {
    PIT_COUNTS.load(Ordering::Relaxed)
}

pub fn pit_handler() {
    PIT_COUNTS.fetch_add(1, Ordering::Relaxed);
}

fn program_pit(hz: u32) {
    let hz = hz.max(1);
    let divisor = (1_193182u32 / hz).clamp(1, 0xffff) as u16;
    // SAFETY: Channel 0 square-wave mode, low/high divisor, no rate conversion.
    unsafe {
        outb(0x43, 0x34);
        outb(0x40, (divisor & 0xff) as u8);
        outb(0x40, (divisor >> 8) as u8);
    }
    let _ = inb;
}

unsafe fn lapic_read(address: u64, offset: u32) -> u32 {
    // SAFETY: address is derived from the Limine HHDM and a validated MADT LAPIC address.
    unsafe { core::ptr::read_volatile((address + offset as u64) as *const u32) }
}

unsafe fn lapic_write(address: u64, offset: u32, value: u32) {
    // SAFETY: address is derived from the Limine HHDM and a validated MADT LAPIC address.
    unsafe { core::ptr::write_volatile((address + offset as u64) as *mut u32, value) }
}

unsafe fn ioapic_write(address: u64, register: u32, value: u32) {
    unsafe {
        core::ptr::write_volatile(address as *mut u32, register);
        core::ptr::write_volatile((address + IOAPIC_IOWIN as u64) as *mut u32, value);
    }
}

unsafe fn read_msr(msr: u32) -> u64 {
    let low: u32;
    let high: u32;
    unsafe {
        core::arch::asm!(
            "rdmsr",
            in("ecx") msr,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack)
        )
    }
    ((high as u64) << 32) | low as u64
}

unsafe fn write_msr(msr: u32, value: u64) {
    unsafe {
        core::arch::asm!(
            "wrmsr",
            in("ecx") msr,
            in("eax") value as u32,
            in("edx") (value >> 32) as u32,
            options(nomem, nostack)
        )
    }
}
