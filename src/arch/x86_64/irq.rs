use core::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};

use crate::{
    arch::x86_64::port::{inb, outb},
    kprintln,
};

use super::idt::InterruptFrame;

const PIC1_COMMAND: u16 = 0x20;
const PIC1_DATA: u16 = 0x21;
const PIC2_COMMAND: u16 = 0xa0;
const PIC2_DATA: u16 = 0xa1;
const PIC_EOI: u8 = 0x20;

pub type IrqHandler = extern "C" fn(&mut InterruptFrame);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrqError {
    InvalidIrq,
    PicNotInitialized,
    AlreadyInitialized,
    HandlerAlreadyRegistered,
    HandlerNotRegistered,
}

static PIC_INITIALIZED: AtomicBool = AtomicBool::new(false);
static PIC_MASKS: AtomicU16 = AtomicU16::new(u16::MAX);
static HANDLERS: [AtomicUsize; 16] = [const { AtomicUsize::new(0) }; 16];
static MSI_HANDLER: AtomicUsize = AtomicUsize::new(0);

pub fn init_pic() -> Result<(), IrqError> {
    if PIC_INITIALIZED.load(Ordering::Acquire) {
        return Err(IrqError::AlreadyInitialized);
    }

    // SAFETY: PIC initialization runs at ring 0 with CPU interrupts disabled.
    unsafe {
        outb(PIC1_COMMAND, 0x11);
        io_wait();
        outb(PIC2_COMMAND, 0x11);
        io_wait();
        outb(PIC1_DATA, 0x20);
        io_wait();
        outb(PIC2_DATA, 0x28);
        io_wait();
        outb(PIC1_DATA, 0x04);
        io_wait();
        outb(PIC2_DATA, 0x02);
        io_wait();
        outb(PIC1_DATA, 0x01);
        io_wait();
        outb(PIC2_DATA, 0x01);
        io_wait();
        outb(PIC1_DATA, 0xff);
        outb(PIC2_DATA, 0xff);
    }
    PIC_MASKS.store(u16::MAX, Ordering::Release);
    PIC_INITIALIZED.store(true, Ordering::Release);
    Ok(())
}

pub fn register(irq: u8, handler: IrqHandler) -> Result<(), IrqError> {
    if irq >= 16 {
        return Err(IrqError::InvalidIrq);
    }
    if !PIC_INITIALIZED.load(Ordering::Acquire) {
        return Err(IrqError::PicNotInitialized);
    }
    let flags = disable_interrupts();
    let pointer = handler as *const () as usize;
    if HANDLERS[irq as usize]
        .compare_exchange(0, pointer, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        restore_interrupts(flags);
        return Err(IrqError::HandlerAlreadyRegistered);
    }
    unmask(irq);
    restore_interrupts(flags);
    Ok(())
}

pub fn unregister(irq: u8) -> Result<(), IrqError> {
    if irq >= 16 {
        return Err(IrqError::InvalidIrq);
    }
    if !PIC_INITIALIZED.load(Ordering::Acquire) {
        return Err(IrqError::PicNotInitialized);
    }
    let flags = disable_interrupts();
    let handler = HANDLERS[irq as usize].swap(0, Ordering::AcqRel);
    if handler == 0 {
        restore_interrupts(flags);
        return Err(IrqError::HandlerNotRegistered);
    }
    mask(irq);
    restore_interrupts(flags);
    Ok(())
}

pub fn enable_interrupts() -> Result<(), IrqError> {
    if !PIC_INITIALIZED.load(Ordering::Acquire) {
        return Err(IrqError::PicNotInitialized);
    }
    // SAFETY: This is called only after the IDT and masked PIC are initialized.
    unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
    Ok(())
}

pub fn dispatch(irq: u8, frame: &mut InterruptFrame) {
    if irq >= 16 {
        crate::kernel::fatal("invalid PIC IRQ vector");
    }
    if is_spurious(irq) {
        return;
    }
    let pointer = HANDLERS[irq as usize].load(Ordering::Acquire);
    if pointer == 0 {
        mask(irq);
        kprintln!("IRQ {} arrived without a registered handler; masked", irq);
        send_eoi(irq);
        return;
    }
    // SAFETY: `register` stores only a valid C-ABI function pointer and unregister uses an
    // atomic exchange. Interrupt entry serializes execution on the current CPU.
    let handler: IrqHandler = unsafe { core::mem::transmute(pointer) };
    handler(frame);
    if super::apic::initialized() {
        super::apic::send_eoi();
    } else {
        send_eoi(irq);
    }
}

pub fn register_msi(handler: IrqHandler) -> Result<(), IrqError> {
    let pointer = handler as *const () as usize;
    MSI_HANDLER
        .compare_exchange(0, pointer, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| IrqError::HandlerAlreadyRegistered)?;
    Ok(())
}

pub fn unregister_msi() -> Result<(), IrqError> {
    if MSI_HANDLER.swap(0, Ordering::AcqRel) == 0 {
        return Err(IrqError::HandlerNotRegistered);
    }
    Ok(())
}

pub fn dispatch_msi(frame: &mut InterruptFrame) {
    let pointer = MSI_HANDLER.load(Ordering::Acquire);
    if pointer == 0 {
        return;
    }
    // SAFETY: register_msi stores only a valid C-ABI function pointer.
    let handler: IrqHandler = unsafe { core::mem::transmute(pointer) };
    handler(frame);
}

#[unsafe(no_mangle)]
pub extern "C" fn pit_irq_handler(_frame: &mut InterruptFrame) {
    super::apic::pit_handler();
}

#[unsafe(no_mangle)]
pub extern "C" fn keyboard_irq_handler(_frame: &mut InterruptFrame) {}

#[unsafe(no_mangle)]
pub extern "C" fn mouse_irq_handler(_frame: &mut InterruptFrame) {}

fn unmask(irq: u8) {
    let mut mask_bits = PIC_MASKS.load(Ordering::Acquire);
    mask_bits &= !(1 << irq);
    if irq >= 8 {
        mask_bits &= !(1 << 2);
    }
    write_masks(mask_bits);
}

fn mask(irq: u8) {
    let mask_bits = PIC_MASKS.load(Ordering::Acquire) | (1 << irq);
    write_masks(mask_bits);
}

fn write_masks(mask_bits: u16) {
    PIC_MASKS.store(mask_bits, Ordering::Release);
    // SAFETY: The PIC has been initialized and these are its mask registers.
    unsafe {
        outb(PIC1_DATA, mask_bits as u8);
        outb(PIC2_DATA, (mask_bits >> 8) as u8);
    }
}

fn send_eoi(irq: u8) {
    // SAFETY: The PIC has been initialized and EOIs are required after handled IRQs.
    unsafe {
        if irq >= 8 {
            outb(PIC2_COMMAND, PIC_EOI);
        }
        outb(PIC1_COMMAND, PIC_EOI);
    }
}

fn is_spurious(irq: u8) -> bool {
    // SAFETY: PIC ISR reads follow the 8259 OCW3 selection protocol.
    unsafe {
        match irq {
            7 => {
                outb(PIC1_COMMAND, 0x0b);
                inb(PIC1_COMMAND) & 0x80 == 0
            }
            15 => {
                outb(PIC2_COMMAND, 0x0b);
                if inb(PIC2_COMMAND) & 0x80 == 0 {
                    outb(PIC1_COMMAND, PIC_EOI);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

unsafe fn io_wait() {
    // SAFETY: Port 0x80 is conventionally used as a harmless ISA delay port.
    unsafe { outb(0x80, 0) };
}

fn disable_interrupts() -> u64 {
    let flags: u64;
    // SAFETY: Saves the current flags and disables local IRQ delivery for the PIC state update.
    unsafe {
        core::arch::asm!(
            "pushfq",
            "pop {}",
            "cli",
            out(reg) flags,
            options(preserves_flags)
        )
    };
    flags
}

fn restore_interrupts(flags: u64) {
    if flags & (1 << 9) != 0 {
        // SAFETY: Restores the caller's prior interrupt-enable state after the state update.
        unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
    }
}
