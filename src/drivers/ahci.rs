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

const POLL_LIMIT: usize = 2_000_000;
const MAX_TRANSFER_BYTES: usize = 64 * 1024;
const COMMAND_TABLE_PRDT_OFFSET: usize = 128;
const HBA_CAP: usize = 0x00;
const HBA_GHC: usize = 0x04;
const HBA_IS: usize = 0x08;
const HBA_PI: usize = 0x0c;
const HBA_GHC_HR: u32 = 1;
const HBA_GHC_AE: u32 = 1 << 31;
const HBA_CAP_S64A: u32 = 1 << 31;
const PORT_CLB: usize = 0x00;
const PORT_FB: usize = 0x08;
const PORT_IS: usize = 0x10;
const PORT_CMD: usize = 0x18;
const PORT_TFD: usize = 0x20;
const PORT_SSTS: usize = 0x28;
const PORT_SERR: usize = 0x30;
const PORT_SACT: usize = 0x34;
const PORT_CI: usize = 0x38;
const PORT_CMD_ST: u32 = 1;
const PORT_CMD_FRE: u32 = 1 << 4;
const PORT_CMD_FR: u32 = 1 << 14;
const PORT_CMD_CR: u32 = 1 << 15;
const PORT_TFD_ERR: u32 = 1;
const PORT_TFD_DRQ: u32 = 1 << 3;
const PORT_TFD_DF: u32 = 1 << 5;
const PORT_TFD_BSY: u32 = 1 << 7;
const PORT_IS_FATAL: u32 =
    (1 << 4) | (1 << 24) | (1 << 26) | (1 << 27) | (1 << 28) | (1 << 29) | (1 << 30);
const MAX_DMA32_ADDRESS_EXCLUSIVE: u64 = 1 << 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AhciError {
    UnsupportedDevice,
    InvalidBar,
    InvalidController,
    NoSataDevice,
    DeviceNotReady,
    PortReadyTimeout,
    DeviceBusyTimeout,
    PortStopTimeout,
    PortStartTimeout,
    CommandTimeout,
    ControllerResetTimeout,
    RecoveryFailed,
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
    dma_may_be_active: bool,
    commands_submitted: u64,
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

        let command = access.read_u32(device.address, 0x04)? as u16;
        access.write_command(device.address, command | 0x6)?;

        let capabilities = abar.read_u32(HBA_CAP)?;
        if abar.read_u32(0x10)? == 0 {
            return Err(AhciError::InvalidController);
        }
        let mut ghc = abar.read_u32(HBA_GHC)?;
        for _ in 0..POLL_LIMIT {
            if ghc & HBA_GHC_HR == 0 {
                break;
            }
            spin_loop();
            ghc = abar.read_u32(HBA_GHC)?;
        }
        if ghc & HBA_GHC_HR != 0 {
            return Err(AhciError::ControllerResetTimeout);
        }
        abar.write_u32(HBA_GHC, ghc | HBA_GHC_AE)?;
        if abar.read_u32(HBA_GHC)? & HBA_GHC_AE == 0 {
            return Err(AhciError::InvalidController);
        }

        let implemented = abar.read_u32(HBA_PI)?;
        if implemented == 0 {
            return Err(AhciError::NoSataDevice);
        }
        let mut port = None;
        for index in 0..32u32 {
            if implemented & (1 << index) == 0 {
                continue;
            }
            let base = 0x100 + index as usize * 0x80;
            let status = abar.read_u32(base + PORT_SSTS)?;
            if status & 0xf == 3 && (status >> 8) & 0xf == 1 {
                port = Some(index);
                break;
            }
        }
        let port = port.ok_or(AhciError::NoSataDevice)?;
        let dma_limit = if capabilities & HBA_CAP_S64A != 0 {
            1 << 52
        } else {
            MAX_DMA32_ADDRESS_EXCLUSIVE
        };
        let mut device = Self {
            abar,
            port,
            command_list: DmaBuffer::allocate(1024, 1024, dma_limit)?,
            received_fis: DmaBuffer::allocate(256, 256, dma_limit)?,
            command_table: DmaBuffer::allocate(256, 128, dma_limit)?,
            identify: DmaBuffer::allocate(512, 4096, dma_limit)?,
            data: DmaBuffer::allocate(MAX_TRANSFER_BYTES, 4096, dma_limit)?,
            capacity_sectors: 0,
            failed: false,
            dma_may_be_active: false,
            commands_submitted: 0,
        };
        if let Err(error) = device.initialize_port() {
            if !device.quiesce_for_drop() {
                core::mem::forget(device);
            }
            return Err(error);
        }
        if let Err(error) = device.identify() {
            if !device.quiesce_for_drop() {
                core::mem::forget(device);
            }
            return Err(error);
        }
        Ok(device)
    }

    pub const fn port_number(&self) -> u32 {
        self.port
    }

    pub(crate) const fn submitted_commands(&self) -> u64 {
        self.commands_submitted
    }

    pub(crate) fn inject_completion_timeout(&mut self) -> Result<(), AhciError> {
        match self.issue_ata_inner(0x25, 0, None, 512, true) {
            Err(AhciError::CommandTimeout) => Ok(()),
            Err(error) => Err(error),
            Ok(()) => Err(AhciError::DeviceError),
        }
    }

    fn port_base(&self) -> usize {
        0x100 + self.port as usize * 0x80
    }

    fn initialize_port(&mut self) -> Result<(), AhciError> {
        let base = self.port_base();
        self.wait_port_ready()?;
        self.stop_port()?;
        if self.abar.read_u32(base + PORT_CI)? != 0 || self.abar.read_u32(base + PORT_SACT)? != 0 {
            return Err(AhciError::PortStopTimeout);
        }
        unsafe {
            core::ptr::write_bytes(self.command_list.as_mut_ptr(), 0, 1024);
            core::ptr::write_bytes(self.received_fis.as_mut_ptr(), 0, 256);
            core::ptr::write_bytes(self.command_table.as_mut_ptr(), 0, 256);
            core::ptr::write_bytes(self.identify.as_mut_ptr(), 0, 512);
            core::ptr::write_bytes(self.data.as_mut_ptr(), 0, MAX_TRANSFER_BYTES);
        }
        self.abar.write_u32(base + PORT_IS, u32::MAX)?;
        self.abar.write_u32(base + PORT_SERR, u32::MAX)?;
        self.abar
            .write_u64(base + PORT_CLB, self.command_list.physical_address())?;
        self.abar
            .write_u64(base + PORT_FB, self.received_fis.physical_address())?;
        self.command_list.sync_for_device();
        self.received_fis.sync_for_device();

        let command = self.abar.read_u32(base + PORT_CMD)?;
        self.abar
            .write_u32(base + PORT_CMD, command | PORT_CMD_FRE)?;
        self.dma_may_be_active = true;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(base + PORT_CMD)? & PORT_CMD_FR != 0 {
                break;
            }
            spin_loop();
        }
        if self.abar.read_u32(base + PORT_CMD)? & PORT_CMD_FR == 0 {
            return Err(AhciError::PortStartTimeout);
        }

        let command = self.abar.read_u32(base + PORT_CMD)?;
        self.abar
            .write_u32(base + PORT_CMD, command | PORT_CMD_ST)?;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(base + PORT_CMD)? & PORT_CMD_CR != 0 {
                self.wait_device_ready()?;
                return Ok(());
            }
            spin_loop();
        }
        Err(AhciError::PortStartTimeout)
    }

    fn wait_port_ready(&self) -> Result<(), AhciError> {
        for _ in 0..POLL_LIMIT {
            let status = self.abar.read_u32(self.port_base() + PORT_SSTS)?;
            if status & 0xf == 3 && (status >> 8) & 0xf == 1 {
                return Ok(());
            }
            spin_loop();
        }
        Err(AhciError::PortReadyTimeout)
    }

    fn wait_device_ready(&self) -> Result<(), AhciError> {
        let tfd = self.port_base() + PORT_TFD;
        for _ in 0..POLL_LIMIT {
            let status = self.abar.read_u32(tfd)?;
            if status & (PORT_TFD_BSY | PORT_TFD_DRQ) == 0 {
                return Ok(());
            }
            spin_loop();
        }
        Err(AhciError::DeviceBusyTimeout)
    }

    fn stop_port(&mut self) -> Result<(), AhciError> {
        let base = self.port_base();
        let command = self.abar.read_u32(base + PORT_CMD)?;
        self.abar
            .write_u32(base + PORT_CMD, command & !PORT_CMD_ST)?;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(base + PORT_CMD)? & PORT_CMD_CR == 0 {
                break;
            }
            spin_loop();
        }
        if self.abar.read_u32(base + PORT_CMD)? & PORT_CMD_CR != 0 {
            return Err(AhciError::PortStopTimeout);
        }

        let command = self.abar.read_u32(base + PORT_CMD)?;
        self.abar
            .write_u32(base + PORT_CMD, command & !PORT_CMD_FRE)?;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(base + PORT_CMD)? & PORT_CMD_FR == 0 {
                break;
            }
            spin_loop();
        }
        if self.abar.read_u32(base + PORT_CMD)? & PORT_CMD_FR != 0 {
            return Err(AhciError::PortStopTimeout);
        }
        if self.abar.read_u32(base + PORT_CI)? != 0 || self.abar.read_u32(base + PORT_SACT)? != 0 {
            return Err(AhciError::PortStopTimeout);
        }
        self.dma_may_be_active = false;
        Ok(())
    }

    fn reset_controller(&mut self) -> Result<(), AhciError> {
        let capabilities = self.abar.read_u32(HBA_CAP)?;
        if capabilities == 0 {
            return Err(AhciError::InvalidController);
        }
        let implemented = self.abar.read_u32(HBA_PI)?;
        if implemented & (1 << self.port) == 0 {
            return Err(AhciError::InvalidController);
        }
        for port in 0..32u32 {
            if port == self.port || implemented & (1 << port) == 0 {
                continue;
            }
            let base = 0x100 + port as usize * 0x80;
            let command = self.abar.read_u32(base + PORT_CMD)?;
            if command & (PORT_CMD_ST | PORT_CMD_FRE | PORT_CMD_CR | PORT_CMD_FR) != 0
                || self.abar.read_u32(base + PORT_CI)? != 0
                || self.abar.read_u32(base + PORT_SACT)? != 0
            {
                return Err(AhciError::RecoveryFailed);
            }
        }
        let mut ghc = self.abar.read_u32(HBA_GHC)?;
        for _ in 0..POLL_LIMIT {
            if ghc & HBA_GHC_HR == 0 {
                break;
            }
            spin_loop();
            ghc = self.abar.read_u32(HBA_GHC)?;
        }
        if ghc & HBA_GHC_HR != 0 {
            return Err(AhciError::ControllerResetTimeout);
        }
        self.abar.write_u32(HBA_GHC, ghc | HBA_GHC_HR)?;
        for _ in 0..POLL_LIMIT {
            if self.abar.read_u32(HBA_GHC)? & HBA_GHC_HR == 0 {
                self.dma_may_be_active = false;
                let ghc = self.abar.read_u32(HBA_GHC)?;
                self.abar.write_u32(HBA_GHC, ghc | HBA_GHC_AE)?;
                if self.abar.read_u32(HBA_GHC)? & HBA_GHC_AE == 0 {
                    return Err(AhciError::RecoveryFailed);
                }
                self.abar.write_u32(HBA_IS, u32::MAX)?;
                if self.abar.read_u32(HBA_PI)? & (1 << self.port) == 0 {
                    return Err(AhciError::RecoveryFailed);
                }
                return Ok(());
            }
            spin_loop();
        }
        Err(AhciError::ControllerResetTimeout)
    }

    fn recover(&mut self, reset_controller: bool) -> Result<(), AhciError> {
        self.failed = true;
        if reset_controller {
            self.reset_controller()
                .map_err(|_| AhciError::RecoveryFailed)?;
        }
        self.initialize_port()
            .map_err(|_| AhciError::RecoveryFailed)?;
        self.failed = false;
        Ok(())
    }

    fn quiesce_for_drop(&mut self) -> bool {
        !self.dma_may_be_active || self.reset_controller().is_ok()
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
        self.issue_ata_inner(command, lba, input, length, false)
    }

    fn issue_ata_inner(
        &mut self,
        command: u8,
        lba: u64,
        input: Option<&[u8]>,
        length: usize,
        inject_completion_timeout: bool,
    ) -> Result<(), AhciError> {
        if self.failed {
            return Err(AhciError::DeviceError);
        }
        if length > MAX_TRANSFER_BYTES || (length != 0 && length % 512 != 0) {
            return Err(AhciError::InvalidController);
        }
        if let Some(input) = input {
            if input.len() != length {
                return Err(AhciError::InvalidController);
            }
        }
        self.wait_port_ready()
            .map_err(|_| AhciError::DeviceNotReady)?;
        if let Err(error) = self.wait_device_ready() {
            if self.recover(true).is_err() {
                return Err(AhciError::RecoveryFailed);
            }
            return Err(error);
        }
        let base = self.port_base();
        if self.abar.read_u32(base + PORT_CI)? & 1 != 0
            || self.abar.read_u32(base + PORT_SACT)? != 0
        {
            return Err(AhciError::DeviceError);
        }
        if length != 0 {
            // SAFETY: data DMA range is exactly sized for MAX_TRANSFER_BYTES.
            if let Some(input) = input {
                unsafe {
                    core::ptr::copy_nonoverlapping(input.as_ptr(), self.data.as_mut_ptr(), length);
                }
            } else if command != 0xec {
                unsafe {
                    core::ptr::write_bytes(self.data.as_mut_ptr(), 0, length);
                }
            }
        }
        if command == 0xec {
            unsafe {
                core::ptr::write_bytes(self.identify.as_mut_ptr(), 0, 512);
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
            write_dma_u32(
                &mut self.command_table,
                COMMAND_TABLE_PRDT_OFFSET,
                data_address as u32,
            );
            write_dma_u32(
                &mut self.command_table,
                COMMAND_TABLE_PRDT_OFFSET + 4,
                (data_address >> 32) as u32,
            );
            write_dma_u32(
                &mut self.command_table,
                COMMAND_TABLE_PRDT_OFFSET + 12,
                length as u32 - 1,
            );
        }

        self.command_list.sync_for_device();
        self.command_table.sync_for_device();
        self.data.sync_for_device();
        self.identify.sync_for_device();
        fence(Ordering::Release);

        self.abar.write_u32(base + PORT_IS, u32::MAX)?;
        self.abar.write_u32(base + PORT_SERR, u32::MAX)?;
        self.commands_submitted = self.commands_submitted.saturating_add(1);
        self.abar.write_u32(base + PORT_CI, 1)?;
        let mut completion_seen = false;
        if !inject_completion_timeout {
            for _ in 0..POLL_LIMIT {
                if self.abar.read_u32(base + PORT_CI)? & 1 == 0 {
                    completion_seen = true;
                    break;
                }
                spin_loop();
            }
        }
        if !completion_seen {
            if self.recover(true).is_err() {
                return Err(AhciError::RecoveryFailed);
            }
            return Err(AhciError::CommandTimeout);
        }

        self.received_fis.sync_for_cpu();
        let interrupt_status = self.abar.read_u32(base + PORT_IS)?;
        let tfd = self.abar.read_u32(base + PORT_TFD)?;
        if interrupt_status & PORT_IS_FATAL != 0 || tfd & (PORT_TFD_ERR | PORT_TFD_DF) != 0 {
            if self.recover(false).is_err() {
                return Err(AhciError::RecoveryFailed);
            }
            return Err(AhciError::DeviceError);
        }
        if let Err(error) = self.wait_device_ready() {
            if self.recover(true).is_err() {
                return Err(AhciError::RecoveryFailed);
            }
            return Err(error);
        }
        if command == 0xec {
            self.identify.sync_for_cpu();
        } else if length != 0 {
            self.data.sync_for_cpu();
        }
        Ok(())
    }

    fn transfer(&mut self, write: bool, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError> {
        if buffer.len() > MAX_TRANSFER_BYTES {
            return Err(DeviceError::InvalidBuffer);
        }
        validate_request(lba, buffer.len(), self.capacity_sectors)?;
        if write {
            self.issue_ata(0x35, lba, Some(buffer), buffer.len())
                .map_err(map_device_error)?;
        } else {
            self.issue_ata(0x25, lba, None, buffer.len())
                .map_err(map_device_error)?;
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
        validate_request(lba, buffer.len(), self.capacity_sectors)?;
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(MAX_TRANSFER_BYTES);
            let current_lba = lba
                .checked_add((completed / 512) as u64)
                .ok_or(DeviceError::OutOfRange)?;
            self.transfer(
                false,
                current_lba,
                &mut buffer[completed..completed + length],
            )?;
            completed += length;
        }
        Ok(())
    }

    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError> {
        validate_request(lba, buffer.len(), self.capacity_sectors)?;
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(MAX_TRANSFER_BYTES);
            let mut temporary = [0u8; MAX_TRANSFER_BYTES];
            temporary[..length].copy_from_slice(&buffer[completed..completed + length]);
            let current_lba = lba
                .checked_add((completed / 512) as u64)
                .ok_or(DeviceError::OutOfRange)?;
            self.transfer(true, current_lba, &mut temporary[..length])?;
            completed += length;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        self.issue_ata(0xea, 0, None, 0).map_err(map_device_error)
    }
}

fn map_device_error(error: AhciError) -> DeviceError {
    match error {
        AhciError::PortReadyTimeout
        | AhciError::DeviceBusyTimeout
        | AhciError::PortStopTimeout
        | AhciError::PortStartTimeout
        | AhciError::CommandTimeout
        | AhciError::ControllerResetTimeout => DeviceError::Timeout,
        _ => DeviceError::IoFailure,
    }
}

fn validate_request(lba: u64, length: usize, capacity_sectors: u64) -> Result<u64, DeviceError> {
    if length == 0 || length % 512 != 0 {
        return Err(DeviceError::InvalidBuffer);
    }
    let sectors = u64::try_from(length / 512).map_err(|_| DeviceError::OutOfRange)?;
    let end = lba.checked_add(sectors).ok_or(DeviceError::OutOfRange)?;
    if lba >= capacity_sectors || end > capacity_sectors {
        return Err(DeviceError::OutOfRange);
    }
    Ok(sectors)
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

    #[test]
    fn invalid_requests_are_rejected_before_transfer() {
        assert_eq!(
            validate_request(0, 0, 1024),
            Err(DeviceError::InvalidBuffer)
        );
        assert_eq!(
            validate_request(0, 511, 1024),
            Err(DeviceError::InvalidBuffer)
        );
        assert_eq!(
            validate_request(0, 513, 1024),
            Err(DeviceError::InvalidBuffer)
        );
        assert_eq!(
            validate_request(1023, 1024, 1024),
            Err(DeviceError::OutOfRange)
        );
        assert_eq!(
            validate_request(1024, 512, 1024),
            Err(DeviceError::OutOfRange)
        );
        assert_eq!(
            validate_request(u64::MAX, 512, u64::MAX),
            Err(DeviceError::OutOfRange)
        );
        assert_eq!(validate_request(10, 1024, 1024), Ok(2));
    }
}
