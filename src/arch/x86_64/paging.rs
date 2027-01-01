use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::memory::physical;

const PAGE_SIZE: u64 = 4096;
const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;
const PRESENT: u64 = 1;
const WRITABLE: u64 = 1 << 1;
const USER: u64 = 1 << 2;
const NO_EXECUTE: u64 = 1 << 63;

static mut HHDM_OFFSET: u64 = 0;
static HHDM_SET: AtomicBool = AtomicBool::new(false);
static NX_ENABLED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapError {
    UnalignedAddress,
    PhysicalAddressTooHigh,
    NonCanonicalAddress,
    InvalidFlags,
    AlreadyMapped,
    NotMapped,
    HugePageUnsupported,
    NxUnsupported,
    OutOfFrames,
    InvalidHhdm,
}

pub fn set_hhdm(offset: u64) -> Result<(), MapError> {
    // The HHDM address must remain canonical in four-level paging.
    if !is_canonical(offset) {
        return Err(MapError::InvalidHhdm);
    }
    // SAFETY: Called once during single-core early initialization.
    unsafe { HHDM_OFFSET = offset };
    HHDM_SET.store(true, Ordering::Release);
    Ok(())
}

pub fn hhdm_address(physical_address: u64, length: usize) -> Result<u64, MapError> {
    if length == 0 || !HHDM_SET.load(Ordering::Acquire) {
        return Err(MapError::InvalidHhdm);
    }
    let physical_end = physical_address
        .checked_add(u64::try_from(length - 1).map_err(|_| MapError::InvalidHhdm)?)
        .ok_or(MapError::InvalidHhdm)?;
    if physical_end >> 52 != 0 {
        return Err(MapError::PhysicalAddressTooHigh);
    }
    let offset = unsafe { HHDM_OFFSET };
    let virtual_address = offset
        .checked_add(physical_address)
        .ok_or(MapError::InvalidHhdm)?;
    let virtual_end = offset
        .checked_add(physical_end)
        .ok_or(MapError::InvalidHhdm)?;
    if !is_canonical(virtual_address) || !is_canonical(virtual_end) {
        return Err(MapError::InvalidHhdm);
    }
    Ok(virtual_address)
}

pub fn set_nx_enabled(enabled: bool) {
    NX_ENABLED.store(enabled, Ordering::Release);
}

pub fn map_page(virtual_address: u64, physical_address: u64, flags: u64) -> Result<(), MapError> {
    if virtual_address % PAGE_SIZE != 0 || physical_address % PAGE_SIZE != 0 {
        return Err(MapError::UnalignedAddress);
    }
    if physical_address & !ADDRESS_MASK != 0 {
        return Err(MapError::PhysicalAddressTooHigh);
    }
    if !is_canonical(virtual_address) {
        return Err(MapError::NonCanonicalAddress);
    }
    if flags & !(WRITABLE | USER | NO_EXECUTE) != 0 {
        return Err(MapError::InvalidFlags);
    }
    if flags & NO_EXECUTE != 0 && !NX_ENABLED.load(Ordering::Acquire) {
        return Err(MapError::NxUnsupported);
    }

    // SAFETY: Paging structures are reached through the bootloader's HHDM. This routine runs
    // during single-core initialization and validates every table entry before descending.
    unsafe {
        let root = read_cr3() & ADDRESS_MASK;
        let indices = [
            ((virtual_address >> 39) & 0x1ff) as usize,
            ((virtual_address >> 30) & 0x1ff) as usize,
            ((virtual_address >> 21) & 0x1ff) as usize,
            ((virtual_address >> 12) & 0x1ff) as usize,
        ];
        let mut table = table_ptr(root)?;
        for index in &indices[..3] {
            let entry = table.add(*index);
            let value = core::ptr::read_volatile(entry);
            if value & PRESENT == 0 {
                let frame = physical::allocate_frame().ok_or(MapError::OutOfFrames)?;
                core::ptr::write_bytes(table_ptr(frame)?, 0, 512);
                core::ptr::write_volatile(entry, frame | PRESENT | WRITABLE | (flags & USER));
            } else if value & (1 << 7) != 0 {
                return Err(MapError::HugePageUnsupported);
            } else {
                core::ptr::write_volatile(entry, value | (flags & (WRITABLE | USER)));
            }
            table = table_ptr(core::ptr::read_volatile(entry) & ADDRESS_MASK)?;
        }

        let leaf = table.add(indices[3]);
        if core::ptr::read_volatile(leaf) & PRESENT != 0 {
            return Err(MapError::AlreadyMapped);
        }
        let leaf_flags = PRESENT | (flags & (WRITABLE | USER | NO_EXECUTE));
        core::ptr::write_volatile(leaf, physical_address | leaf_flags);
        asm!("invlpg [{}]", in(reg) virtual_address, options(nostack, preserves_flags));
    }
    Ok(())
}

pub fn unmap_page(virtual_address: u64) -> Result<u64, MapError> {
    if virtual_address % PAGE_SIZE != 0 {
        return Err(MapError::UnalignedAddress);
    }
    if !is_canonical(virtual_address) {
        return Err(MapError::NonCanonicalAddress);
    }
    // SAFETY: Same HHDM-backed, single-core early paging access as map_page.
    unsafe {
        let root = read_cr3() & ADDRESS_MASK;
        let indices = [
            ((virtual_address >> 39) & 0x1ff) as usize,
            ((virtual_address >> 30) & 0x1ff) as usize,
            ((virtual_address >> 21) & 0x1ff) as usize,
            ((virtual_address >> 12) & 0x1ff) as usize,
        ];
        let mut table = table_ptr(root)?;
        for index in &indices[..3] {
            let value = core::ptr::read_volatile(table.add(*index));
            if value & PRESENT == 0 {
                return Err(MapError::NotMapped);
            }
            if value & (1 << 7) != 0 {
                return Err(MapError::HugePageUnsupported);
            }
            table = table_ptr(value & ADDRESS_MASK)?;
        }
        let leaf = table.add(indices[3]);
        let value = core::ptr::read_volatile(leaf);
        if value & PRESENT == 0 {
            return Err(MapError::NotMapped);
        }
        core::ptr::write_volatile(leaf, 0);
        asm!("invlpg [{}]", in(reg) virtual_address, options(nostack, preserves_flags));
        Ok(value & ADDRESS_MASK)
    }
}

unsafe fn table_ptr(physical: u64) -> Result<*mut u64, MapError> {
    // SAFETY: The caller has validated the physical table address; HHDM must cover it.
    let offset = unsafe { HHDM_OFFSET };
    let address = offset.checked_add(physical).ok_or(MapError::InvalidHhdm)?;
    if !is_canonical(address) {
        return Err(MapError::InvalidHhdm);
    }
    Ok(address as *mut u64)
}

unsafe fn read_cr3() -> u64 {
    let value: u64;
    // SAFETY: Reading CR3 is available at ring 0.
    unsafe { asm!("mov {}, cr3", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value
}

const fn is_canonical(address: u64) -> bool {
    let upper = address >> 48;
    let sign = (address >> 47) & 1;
    (sign == 0 && upper == 0) || (sign == 1 && upper == 0xffff)
}
