use core::sync::atomic::{AtomicBool, Ordering};

use nepos_kernel::{
    acpi::McfgRegion,
    hal::{HalError, MmioWindow, PortIo},
    pci::{ConfigAccess, PciAddress, PciError},
};

use super::port::X86PortIo;

const CONFIG_ADDRESS: u16 = 0x0cf8;
const CONFIG_DATA: u16 = 0x0cfc;
static CONFIG_LOCKED: AtomicBool = AtomicBool::new(false);

struct LockGuard;

impl LockGuard {
    fn acquire() -> Self {
        while CONFIG_LOCKED
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        Self
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        CONFIG_LOCKED.store(false, Ordering::Release);
    }
}

pub struct LegacyConfigAccess {
    io: X86PortIo,
}

impl LegacyConfigAccess {
    pub const fn new() -> Self {
        Self { io: X86PortIo }
    }
}

impl Default for LegacyConfigAccess {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigAccess for LegacyConfigAccess {
    fn read_u32(&mut self, address: PciAddress, offset: u16) -> Result<u32, PciError> {
        if address.segment != 0 {
            return Err(PciError::UnsupportedSegment);
        }
        if address.device >= 32 {
            return Err(PciError::InvalidDeviceNumber);
        }
        if address.function >= 8 {
            return Err(PciError::InvalidFunctionNumber);
        }
        if offset > 0xfc || offset % 4 != 0 {
            return Err(PciError::InvalidRegisterOffset);
        }

        let _guard = LockGuard::acquire();
        let selector = 0x8000_0000
            | ((address.bus as u32) << 16)
            | ((address.device as u32) << 11)
            | ((address.function as u32) << 8)
            | offset as u32;
        // SAFETY: This targets PCI configuration mechanism 1, and its selector/data port pair is
        // serialized by CONFIG_LOCKED. The x86 kernel executes at ring 0 with I/O access.
        unsafe {
            self.io.write_u32(CONFIG_ADDRESS, selector);
            Ok(self.io.read_u32(CONFIG_DATA))
        }
    }

    fn write_u32(&mut self, address: PciAddress, offset: u16, value: u32) -> Result<(), PciError> {
        validate_legacy_register(address, offset)?;
        let _guard = LockGuard::acquire();
        let selector = config_selector(address, offset);
        // SAFETY: The configuration mechanism 1 selector/data pair is serialized by the lock.
        unsafe {
            self.io.write_u32(CONFIG_ADDRESS, selector);
            self.io.write_u32(CONFIG_DATA, value);
        }
        Ok(())
    }

    fn write_command(&mut self, address: PciAddress, command: u16) -> Result<(), PciError> {
        validate_legacy_register(address, 0x04)?;
        let _guard = LockGuard::acquire();
        let selector = config_selector(address, 0x04);
        // Writing zero to the status half preserves its write-one-to-clear bits.
        // SAFETY: The configuration mechanism 1 selector/data pair is serialized by the lock.
        unsafe {
            self.io.write_u32(CONFIG_ADDRESS, selector);
            self.io.write_u32(CONFIG_DATA, u32::from(command));
        }
        Ok(())
    }
}

fn validate_legacy_register(address: PciAddress, offset: u16) -> Result<(), PciError> {
    if address.segment != 0 {
        return Err(PciError::UnsupportedSegment);
    }
    if address.device >= 32 {
        return Err(PciError::InvalidDeviceNumber);
    }
    if address.function >= 8 {
        return Err(PciError::InvalidFunctionNumber);
    }
    if offset > 0xfc || offset % 4 != 0 {
        return Err(PciError::InvalidRegisterOffset);
    }
    Ok(())
}

const fn config_selector(address: PciAddress, offset: u16) -> u32 {
    0x8000_0000
        | ((address.bus as u32) << 16)
        | ((address.device as u32) << 11)
        | ((address.function as u32) << 8)
        | offset as u32
}

pub struct EcamConfigAccess<'a> {
    region: McfgRegion,
    window: &'a MmioWindow,
}

impl<'a> EcamConfigAccess<'a> {
    /// # Safety
    /// `window` must map exactly the ECAM physical range described by `region`.
    pub unsafe fn new(region: McfgRegion, window: &'a MmioWindow) -> Result<Self, HalError> {
        let length = (region.end_bus as u64)
            .checked_sub(region.start_bus as u64)
            .and_then(|buses| buses.checked_add(1))
            .and_then(|buses| buses.checked_mul(1024 * 1024))
            .and_then(|length| usize::try_from(length).ok())
            .ok_or(HalError::InvalidMmioRange)?;
        if region.start_bus > region.end_bus
            || region.base_address % (1024 * 1024) != 0
            || region.base_address.checked_add(length as u64).is_none()
            || window.length() != length
        {
            return Err(HalError::InvalidMmioRange);
        }
        Ok(Self { region, window })
    }
}

impl ConfigAccess for EcamConfigAccess<'_> {
    fn read_u32(&mut self, address: PciAddress, offset: u16) -> Result<u32, PciError> {
        if address.segment != self.region.segment {
            return Err(PciError::UnsupportedSegment);
        }
        if address.bus < self.region.start_bus || address.bus > self.region.end_bus {
            return Err(PciError::InvalidRegisterOffset);
        }
        if address.device >= 32 {
            return Err(PciError::InvalidDeviceNumber);
        }
        if address.function >= 8 {
            return Err(PciError::InvalidFunctionNumber);
        }
        if offset > 0xffc || offset % 4 != 0 {
            return Err(PciError::InvalidRegisterOffset);
        }
        let bus_offset = (address.bus as usize - self.region.start_bus as usize) << 20;
        let device_offset = (address.device as usize) << 15;
        let function_offset = (address.function as usize) << 12;
        let register_offset = offset as usize;
        let offset = bus_offset | device_offset | function_offset | register_offset;
        self.window
            .read_u32(offset)
            .map_err(|_| PciError::MmioAccessFailed)
    }
}
