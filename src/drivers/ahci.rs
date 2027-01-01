use core::hint::spin_loop;
use core::ptr::write_volatile;
use core::sync::atomic::{fence, Ordering};

use nepos_kernel::{
    devices::{BlockDevice, DeviceError, StorageInfo},
    hal::{HalError, MmioWindow},
    pci::{self, ConfigAccess, PciBarKind, PciDevice, PciError},
};

use crate::{
    arch::x86_64::paging,
    memory::dma::{DmaBuffer, DmaError},
};

const POLL_LIMIT: usize = 50_000_000;
const MAX_TRANSFER_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AhciError {
    UnsupportedDevice,
    InvalidBar,
    InvalidController,
    NoSataDevice,
    Timeout,
    DeviceError,
    Pci(PciError),
    Mmio(HalError),
    Paging(paging::MapError),
    Dma(DmaError),
}

impl From<PciError> for AhciError {
    fn from(value: PciError) -> Self {
        Self::Pci(value)
    }
}

impl From<HalError> for AhciError {
    fn from(value: HalError) -> Self {
        Self::Mmio(value)
    }
}

impl From<DmaError> for AhciError {
    fn from(value: DmaError) -> Self {
        Self::Dma(value)
    }
}

pub struct AhciBlockDevice {
    abar: MmioWindow,
    port: u32,
    command_list: DmaBuffer,
    received_fis: DmaBuffer,
    command_table: DmaBuffer,
    identify: DmaBuffer,
    data: DmaBuffer,
    capacity_sectors: u64,
    failed: bool,
}

impl AhciBlockDevice {
    pub fn initialize<A: ConfigAccess>(
        access: &mut A,
        device: &PciDevice,
    ) -> Result<Self, AhciError> {
        if device.vendor_id == u16::MAX
            || device.class_code != 0x01
            || device.subclass != 0x06
            || device.programming_interface != 0x01
        {
            return Err(AhciError::UnsupportedDevice);
        }
        let bar = pci::read_bar(access, device, 5)?.ok_or(AhciError::InvalidBar)?;
        if !matches!(bar.kind, PciBarKind::Memory32 | PciBarKind::Memory64) {
            return Err(AhciError::InvalidBar);
        }
        const ABAR_MAP_LENGTH: usize = 0x1100;
        let pointer = paging::map_mmio(bar.base, ABAR_MAP_LENGTH).map_err(AhciError::Paging)?;
        // SAFETY: BAR5 is memory-mapped and the fixed AHCI register window is bounded.
        let mut abar = unsafe { MmioWindow::from_mapped(pointer, ABAR_MAP_LENGTH) }?;

        abar.write_u32(0x04, 1 << 31)?;
        if abar.read_u32(0x04)? & (1 << 31) == 0 {
            return Err(AhciError::InvalidController);
        }

        let command = access.read_u32(device.address, 0x04)? as u16;
        access.write_command(device.address, command | 0x6)?;

        let implemented = abar.read_u32(0x0c)?;
        if implemented == 0 {
            return Err(AhciError::NoSataDevice);
        }
        let mut port = None;
        for index in 0..32u32 {
            if implemented & (1 << index) == 0 {
                continue;
            }
            let base = 0x100 + (index as usize * 0x80);
            let status = abar.read_u32(base + 0x28)?;
            if status & 0xf == 3 && ((status >> 4) & 0xf) >= 1 && ((status >> 8) & 0xf) != 0 {
                port = Some(index);
                break;
            }
        }
        let port = port.ok_or(AhciError::NoSataDevice)?;
        let mut device = Self {
            abar,
            port,
            command_list: DmaBuffer::allocate(1024, 1024, 1 << 52)?,
            received_fis: DmaBuffer::allocate(256, 256, 1 << 52)?,
            command_table: DmaBuffer::allocate(256, 128, 1 << 52)?,
            identify: DmaBuffer::allocate(512, 4096, 1 << 52)?,
            data: DmaBuffer::allocate(MAX_TRANSFER_BYTES, 4096, 1 << 52)?,
            capacity_sectors: 0,
            failed: false,
        };
        device.initialize_port()?;
        device.identify()?;
        Ok(device)
    }

    pub const fn port_number(&self) -> u32 {
        self.port
    }

    fn port_base(&self) -> usize {
        0x100 + self.port as usize * 0x80
    }

    fn initialize_port(&mut self) -> Result<(), AhciError> {
        let base = self.port_base();
        self.abar
            .write_u32(base + 0x18, self.abar.read_u32(base + 0x18)? & !1u32)?;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(base + 0x18)? & (1 << 15) == 0 {
                break;
            }
            spin_loop();
        }
        if self.abar.read_u32(base + 0x18)? & (1 << 15) != 0 {
            return Err(AhciError::Timeout);
        }
        self.abar
            .write_u32(base + 0x18, self.abar.read_u32(base + 0x18)? & !(1 << 4))?;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(base + 0x18)? & (1 << 14) == 0 {
                break;
            }
            spin_loop();
        }
        if self.abar.read_u32(base + 0x18)? & (1 << 14) != 0 {
            return Err(AhciError::Timeout);
        }
        self.abar.write_u32(base + 0x10, u32::MAX)?;
        self.abar.write_u32(base + 0x30, u32::MAX)?;
        self.abar
            .write_u64(base + 0x00, self.command_list.physical_address())?;
        self.abar
            .write_u64(base + 0x08, self.received_fis.physical_address())?;
        self.command_list.sync_for_device();
        self.received_fis.sync_for_device();
        let command = self.abar.read_u32(base + 0x18)?;
        self.abar.write_u32(base + 0x18, command | (1 << 4) | 1)?;
        for _ in 0..POLL_LIMIT {
            let command = self.abar.read_u32(base + 0x18)?;
            if command & (1 << 15) != 0 && command & (1 << 14) != 0 {
                return Ok(());
            }
            spin_loop();
        }
        Err(AhciError::Timeout)
    }

    fn identify(&mut self) -> Result<(), AhciError> {
        self.issue_ata(0xec, 0, None, 512)?;
        let bytes = unsafe { core::slice::from_raw_parts(self.identify.as_ptr(), 512) };
        let word = |index: usize| u16::from_le_bytes([bytes[index * 2], bytes[index * 2 + 1]]);
        let mut sectors = u64::from(word(100))
            | (u64::from(word(101)) << 16)
            | (u64::from(word(102)) << 32)
            | (u64::from(word(103)) << 48);
        if sectors == 0 {
            sectors = u64::from(word(60)) | (u64::from(word(61)) << 16);
        }
        if sectors == 0 {
            return Err(AhciError::InvalidController);
        }
        self.capacity_sectors = sectors;
        Ok(())
    }

    fn issue_ata(
        &mut self,
        command: u8,
        lba: u64,
        input: Option<&[u8]>,
        length: usize,
    ) -> Result<(), AhciError> {
        if self.failed {
            return Err(AhciError::DeviceError);
        }
        if length > MAX_TRANSFER_BYTES {
            return Err(AhciError::InvalidController);
        }
        if let Some(input) = input {
            if input.len() != length {
                return Err(AhciError::InvalidController);
            }
            // SAFETY: data DMA range is exactly sized for MAX_TRANSFER_BYTES.
            unsafe {
                core::ptr::copy_nonoverlapping(input.as_ptr(), self.data.as_mut_ptr(), length);
            }
        }

        unsafe {
            core::ptr::write_bytes(self.command_list.as_mut_ptr(), 0, 1024);
            core::ptr::write_bytes(self.command_table.as_mut_ptr(), 0, 256);
        }
        let write = matches!(command, 0x35 | 0xca);
        let description = 5u32 | if write { 1 << 6 } else { 0 };
        write_dma_u32(&mut self.command_list, 0, description);
        write_dma_u16(&mut self.command_list, 2, if length == 0 { 0 } else { 1 });
        write_dma_u32(&mut self.command_list, 4, 0);
        write_dma_u64(
            &mut self.command_list,
            8,
            self.command_table.physical_address(),
        );

        let fis = self.command_table.as_mut_ptr();
        unsafe {
            write_volatile(fis, 0x27);
            write_volatile(fis.add(1), 1 << 7);
            write_volatile(fis.add(2), command);
            write_volatile(fis.add(4), (lba & 0xff) as u8);
            write_volatile(fis.add(5), ((lba >> 8) & 0xff) as u8);
            write_volatile(fis.add(6), ((lba >> 16) & 0xff) as u8);
            write_volatile(fis.add(7), 0x40 | (((lba >> 24) & 0xff) as u8));
            write_volatile(fis.add(8), ((lba >> 24) & 0xff) as u8);
            write_volatile(fis.add(9), ((lba >> 32) & 0xff) as u8);
            write_volatile(fis.add(10), ((lba >> 40) & 0xff) as u8);
            write_volatile(fis.add(11), 0);
            let count = (length / 512) as u16;
            write_volatile(fis.add(12), (count & 0xff) as u8);
            write_volatile(fis.add(13), ((count >> 8) & 0xff) as u8);
        }
        if length != 0 {
            let data_address = if command == 0xec {
                self.identify.physical_address()
            } else {
                self.data.physical_address()
            };
            write_dma_u32(&mut self.command_table, 80, data_address as u32);
            write_dma_u32(&mut self.command_table, 84, (data_address >> 32) as u32);
            write_dma_u32(&mut self.command_table, 88, length as u32 - 1);
        }

        self.command_list.sync_for_device();
        self.command_table.sync_for_device();
        self.data.sync_for_device();
        self.identify.sync_for_device();
        fence(Ordering::Release);

        let base = self.port_base();
        self.abar.write_u32(base + 0x10, u32::MAX)?;
        self.abar.write_u32(base + 0x30, u32::MAX)?;
        self.abar.write_u32(base + 0x38, 1)?;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(base + 0x38)? & 1 == 0 {
                self.received_fis.sync_for_cpu();
                self.abar.read_u32(base + 0x10)?;
                let tfd = self.abar.read_u32(base + 0x20)?;
                if tfd & ((1 << 7) | (1 << 3)) != 0 {
                    spin_loop();
                    continue;
                }
                if tfd & ((1 << 7) | (1 << 0)) != 0 {
                    self.failed = true;
                    return Err(AhciError::DeviceError);
                }
                if let Some(output) = input {
                    let _ = output;
                }
                if command == 0xec {
                    self.identify.sync_for_cpu();
                } else if length != 0 {
                    self.data.sync_for_cpu();
                }
                return Ok(());
            }
            spin_loop();
        }
        self.failed = true;
        Err(AhciError::Timeout)
    }

    fn transfer(&mut self, write: bool, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError> {
        if buffer.is_empty() || buffer.len() % 512 != 0 || buffer.len() > MAX_TRANSFER_BYTES {
            return Err(DeviceError::InvalidBuffer);
        }
        let sectors = u64::try_from(buffer.len() / 512).map_err(|_| DeviceError::OutOfRange)?;
        if lba
            .checked_add(sectors)
            .is_none_or(|end| lba >= self.capacity_sectors || end > self.capacity_sectors)
        {
            return Err(DeviceError::OutOfRange);
        }
        if write {
            self.issue_ata(0x35, lba, Some(buffer), buffer.len())
                .map_err(|_| DeviceError::IoFailure)?;
        } else {
            self.issue_ata(0x25, lba, None, buffer.len())
                .map_err(|_| DeviceError::IoFailure)?;
            // SAFETY: completion confirmed and DMA bounce buffer contains the requested sectors.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    self.data.as_ptr(),
                    buffer.as_mut_ptr(),
                    buffer.len(),
                );
            }
        }
        Ok(())
    }
}

impl BlockDevice for AhciBlockDevice {
    fn identify(&mut self) -> Result<StorageInfo, DeviceError> {
        if self.failed || self.capacity_sectors == 0 {
            return Err(DeviceError::NotInitialized);
        }
        Ok(StorageInfo {
            block_size: 512,
            block_count: self.capacity_sectors,
            removable: false,
        })
    }

    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError> {
        if buffer.is_empty() || buffer.len() % 512 != 0 {
            return Err(DeviceError::InvalidBuffer);
        }
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(MAX_TRANSFER_BYTES);
            self.transfer(
                false,
                lba + (completed / 512) as u64,
                &mut buffer[completed..completed + length],
            )?;
            completed += length;
        }
        Ok(())
    }

    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError> {
        if buffer.is_empty() || buffer.len() % 512 != 0 {
            return Err(DeviceError::InvalidBuffer);
        }
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(MAX_TRANSFER_BYTES);
            let mut temporary = [0u8; MAX_TRANSFER_BYTES];
            temporary[..length].copy_from_slice(&buffer[completed..completed + length]);
            self.transfer(
                true,
                lba + (completed / 512) as u64,
                &mut temporary[..length],
            )?;
            completed += length;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        self.issue_ata(0xea, 0, None, 0)
            .map_err(|_| DeviceError::IoFailure)
    }
}

fn write_dma_u32(buffer: &mut DmaBuffer, offset: usize, value: u32) {
    // SAFETY: AHCI structures are fixed-size DMA buffers and offsets are bounded by callers.
    unsafe { core::ptr::write_volatile(buffer.as_mut_ptr().add(offset).cast::<u32>(), value) };
}

fn write_dma_u16(buffer: &mut DmaBuffer, offset: usize, value: u16) {
    // SAFETY: AHCI command headers are fixed-size DMA structures.
    unsafe { core::ptr::write_volatile(buffer.as_mut_ptr().add(offset).cast::<u16>(), value) };
}

fn write_dma_u64(buffer: &mut DmaBuffer, offset: usize, value: u64) {
    // SAFETY: AHCI structures are fixed-size DMA buffers and offsets are bounded by callers.
    unsafe { core::ptr::write_volatile(buffer.as_mut_ptr().add(offset).cast::<u64>(), value) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ahci_limits_transfers_to_dma_bounce_capacity() {
        assert_eq!(MAX_TRANSFER_BYTES, 64 * 1024);
        assert_eq!(MAX_TRANSFER_BYTES % 512, 0);
    }
}
