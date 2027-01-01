use core::{
    hint::spin_loop,
    ptr::{read_volatile, write_volatile},
    sync::atomic::{fence, Ordering},
};

use nepos_kernel::{
    devices::{BlockDevice, DeviceError, StorageInfo},
    hal::{HalError, MmioWindow},
    pci::{self, ConfigAccess, PciBarKind, PciDevice, PciError, VirtioPciRegion},
};

use crate::{
    arch::x86_64::paging,
    memory::dma::{DmaBuffer, DmaError},
};

const COMMON_LENGTH: usize = 56;
const BLOCK_CONFIG_LENGTH: usize = 8;
const MAX_QUEUE_SIZE: u16 = 8;
const MAX_TRANSFER_BYTES: usize = 64 * 1024;
const POLL_LIMIT: usize = 50_000_000;

const VIRTIO_F_VERSION_1: u64 = 1 << 32;
const VIRTIO_BLK_F_RO: u64 = 1 << 5;
const VIRTIO_BLK_F_FLUSH: u64 = 1 << 9;
const VIRTIO_STATUS_ACKNOWLEDGE: u8 = 1;
const VIRTIO_STATUS_DRIVER: u8 = 2;
const VIRTIO_STATUS_DRIVER_OK: u8 = 4;
const VIRTIO_STATUS_FEATURES_OK: u8 = 8;
const VIRTIO_STATUS_FAILED: u8 = 128;
const DESCRIPTOR_NEXT: u16 = 1;
const DESCRIPTOR_DEVICE_WRITES: u16 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VirtioBlockError {
    UnsupportedDevice,
    MissingCapability,
    InvalidCapability,
    InvalidQueue,
    DeviceRejectedFeatures,
    DeviceFailed,
    Timeout,
    Pci(PciError),
    Mmio(HalError),
    Paging(paging::MapError),
    Dma(DmaError),
}

impl From<PciError> for VirtioBlockError {
    fn from(error: PciError) -> Self {
        Self::Pci(error)
    }
}

impl From<HalError> for VirtioBlockError {
    fn from(error: HalError) -> Self {
        Self::Mmio(error)
    }
}

impl From<DmaError> for VirtioBlockError {
    fn from(error: DmaError) -> Self {
        Self::Dma(error)
    }
}

pub struct VirtioBlockDevice {
    common: MmioWindow,
    notify: MmioWindow,
    device_config: MmioWindow,
    _isr: Option<MmioWindow>,
    descriptors: DmaBuffer,
    available: DmaBuffer,
    used: DmaBuffer,
    request: DmaBuffer,
    data: DmaBuffer,
    queue_size: u16,
    available_index: u16,
    used_index: u16,
    notify_multiplier: u32,
    capacity_sectors: u64,
    read_only: bool,
    flush_supported: bool,
    failed: bool,
}

impl VirtioBlockDevice {
    pub fn initialize<A: ConfigAccess>(
        access: &mut A,
        device: &PciDevice,
    ) -> Result<Self, VirtioBlockError> {
        if device.vendor_id != 0x1af4 || device.class_code != 0x01 || device.subclass != 0x00 {
            return Err(VirtioBlockError::UnsupportedDevice);
        }
        let caps = pci::read_virtio_pci_capabilities(access, device)?
            .ok_or(VirtioBlockError::MissingCapability)?;
        let common_region = caps.common.ok_or(VirtioBlockError::MissingCapability)?;
        let notify_region = caps.notify.ok_or(VirtioBlockError::MissingCapability)?;
        let device_region = caps.device.ok_or(VirtioBlockError::MissingCapability)?;
        if (common_region.length as usize) < COMMON_LENGTH
            || (device_region.length as usize) < BLOCK_CONFIG_LENGTH
        {
            return Err(VirtioBlockError::InvalidCapability);
        }
        let notify_multiplier = notify_region
            .notify_multiplier
            .filter(|multiplier| *multiplier != 0)
            .ok_or(VirtioBlockError::InvalidCapability)?;
        let common = map_region(access, device, common_region)?;
        let notify = map_region(access, device, notify_region)?;
        let device_config = map_region(access, device, device_region)?;
        let isr = caps
            .isr
            .map(|region| map_region(access, device, region))
            .transpose()?;
        let mut driver = Self {
            common,
            notify,
            device_config,
            _isr: isr,
            descriptors: DmaBuffer::allocate(4096, 16, 1 << 52)?,
            available: DmaBuffer::allocate(4096, 2, 1 << 52)?,
            used: DmaBuffer::allocate(4096, 4, 1 << 52)?,
            request: DmaBuffer::allocate(4096, 16, 1 << 52)?,
            data: DmaBuffer::allocate(MAX_TRANSFER_BYTES, 4096, 1 << 52)?,
            queue_size: 0,
            available_index: 0,
            used_index: 0,
            notify_multiplier,
            capacity_sectors: 0,
            read_only: true,
            flush_supported: false,
            failed: false,
        };
        driver.initialize_transport(access, device)?;
        Ok(driver)
    }

    pub const fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub const fn flush_supported(&self) -> bool {
        self.flush_supported
    }

    pub fn reset(&mut self) -> Result<(), VirtioBlockError> {
        self.common.write_u8(20, 0)?;
        for _ in 0..POLL_LIMIT {
            if self.common.read_u8(20)? == 0 {
                self.failed = true;
                return Ok(());
            }
            spin_loop();
        }
        self.failed = true;
        Err(VirtioBlockError::Timeout)
    }

    fn initialize_transport<A: ConfigAccess>(
        &mut self,
        access: &mut A,
        device: &PciDevice,
    ) -> Result<(), VirtioBlockError> {
        self.common.write_u8(20, 0)?;
        wait_status(&self.common, 0)?;
        self.common.write_u8(20, VIRTIO_STATUS_ACKNOWLEDGE)?;
        self.common
            .write_u8(20, VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER)?;

        let device_features = read_features(&mut self.common)?;
        if device_features & VIRTIO_F_VERSION_1 == 0 {
            return Err(VirtioBlockError::DeviceRejectedFeatures);
        }
        self.read_only = device_features & VIRTIO_BLK_F_RO != 0;
        self.flush_supported = device_features & VIRTIO_BLK_F_FLUSH != 0;
        let driver_features = VIRTIO_F_VERSION_1
            | if self.flush_supported {
                VIRTIO_BLK_F_FLUSH
            } else {
                0
            };
        write_features(&mut self.common, driver_features)?;
        self.common.write_u8(
            20,
            VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER | VIRTIO_STATUS_FEATURES_OK,
        )?;
        if self.common.read_u8(20)? & VIRTIO_STATUS_FEATURES_OK == 0 {
            return Err(VirtioBlockError::DeviceRejectedFeatures);
        }

        self.configure_queue()?;
        let command = access.read_u32(device.address, 0x04)? as u16;
        access.write_command(device.address, command | 0x6)?;
        self.common.write_u8(
            20,
            VIRTIO_STATUS_ACKNOWLEDGE
                | VIRTIO_STATUS_DRIVER
                | VIRTIO_STATUS_FEATURES_OK
                | VIRTIO_STATUS_DRIVER_OK,
        )?;
        let capacity = self.read_capacity()?;
        if capacity == 0 {
            return Err(VirtioBlockError::InvalidCapability);
        }
        self.capacity_sectors = capacity;
        Ok(())
    }

    fn configure_queue(&mut self) -> Result<(), VirtioBlockError> {
        self.common.write_u16(22, 0)?;
        let max_size = self.common.read_u16(24)?;
        let queue_size = (1..=MAX_QUEUE_SIZE)
            .rev()
            .find(|size| *size <= max_size && size.is_power_of_two())
            .ok_or(VirtioBlockError::InvalidQueue)?;
        if queue_size < 3 || self.common.read_u16(28)? != 0 {
            return Err(VirtioBlockError::InvalidQueue);
        }
        self.common.write_u16(26, u16::MAX)?;
        self.common.write_u16(24, queue_size)?;
        write_mmio_u64(&mut self.common, 32, self.descriptors.physical_address())?;
        write_mmio_u64(&mut self.common, 40, self.available.physical_address())?;
        write_mmio_u64(&mut self.common, 48, self.used.physical_address())?;
        self.common.write_u16(28, 1)?;
        self.queue_size = queue_size;
        Ok(())
    }

    fn read_capacity(&self) -> Result<u64, VirtioBlockError> {
        for _ in 0..8 {
            let before = self.common.read_u8(21)?;
            let low = self.device_config.read_u32(0)?;
            let high = self.device_config.read_u32(4)?;
            let after = self.common.read_u8(21)?;
            if before == after {
                return Ok((u64::from(high) << 32) | u64::from(low));
            }
        }
        Err(VirtioBlockError::DeviceFailed)
    }

    fn transfer(
        &mut self,
        request_type: u32,
        sector: u64,
        output: Option<&mut [u8]>,
        input: Option<&[u8]>,
    ) -> Result<(), DeviceError> {
        if self.failed {
            return Err(DeviceError::IoFailure);
        }
        if output.is_some() && input.is_some() {
            return Err(DeviceError::InvalidBuffer);
        }
        let data_len = output
            .as_ref()
            .map_or_else(|| input.map_or(0, |slice| slice.len()), |slice| slice.len());
        if data_len > MAX_TRANSFER_BYTES || data_len % 512 != 0 {
            return Err(DeviceError::InvalidBuffer);
        }
        if let Some(input) = input {
            // SAFETY: The caller's input is live and the preallocated DMA bounce buffer has
            // at least `data_len` bytes.
            unsafe {
                core::ptr::copy_nonoverlapping(input.as_ptr(), self.data.as_mut_ptr(), data_len)
            };
        }
        write_dma_u32(&mut self.request, 0, request_type);
        write_dma_u32(&mut self.request, 4, 0);
        write_dma_u64(&mut self.request, 8, sector);
        write_dma_u8(&mut self.request, 16, 0xff);
        write_descriptor(
            &mut self.descriptors,
            0,
            self.request.physical_address(),
            16,
            DESCRIPTOR_NEXT,
            1,
        );
        if data_len != 0 {
            let data_flags = DESCRIPTOR_NEXT
                | if output.is_some() {
                    DESCRIPTOR_DEVICE_WRITES
                } else {
                    0
                };
            write_descriptor(
                &mut self.descriptors,
                1,
                self.data.physical_address(),
                data_len as u32,
                data_flags,
                2,
            );
            write_descriptor(
                &mut self.descriptors,
                2,
                self.request.physical_address() + 16,
                1,
                DESCRIPTOR_DEVICE_WRITES,
                0,
            );
        } else {
            write_descriptor(
                &mut self.descriptors,
                1,
                self.request.physical_address() + 16,
                1,
                DESCRIPTOR_DEVICE_WRITES,
                0,
            );
        }
        let ring_offset = 4 + usize::from(self.available_index % self.queue_size) * 2;
        write_dma_u16(&mut self.available, ring_offset, 0);
        write_dma_u16(&mut self.available, 2, self.available_index.wrapping_add(1));
        self.available_index = self.available_index.wrapping_add(1);
        self.descriptors.sync_for_device();
        self.request.sync_for_device();
        self.data.sync_for_device();
        self.available.sync_for_device();
        fence(Ordering::Release);

        let notify_offset = match self.common.read_u16(30) {
            Ok(offset) => u32::from(offset).checked_mul(self.notify_multiplier),
            Err(_) => None,
        }
        .and_then(|offset| usize::try_from(offset).ok())
        .ok_or(DeviceError::IoFailure)?;
        if self.notify.write_u16(notify_offset, 0).is_err() {
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        let mut completed = false;
        for _ in 0..POLL_LIMIT {
            self.used.sync_for_cpu();
            let index = read_dma_u16(&self.used, 2);
            if index != self.used_index {
                completed = true;
                break;
            }
            spin_loop();
        }
        if !completed {
            self.failed = true;
            let _ = self.common.write_u8(
                20,
                VIRTIO_STATUS_ACKNOWLEDGE
                    | VIRTIO_STATUS_DRIVER
                    | VIRTIO_STATUS_FEATURES_OK
                    | VIRTIO_STATUS_DRIVER_OK
                    | VIRTIO_STATUS_FAILED,
            );
            return Err(DeviceError::Timeout);
        }
        fence(Ordering::Acquire);
        let used_offset = 4 + usize::from(self.used_index % self.queue_size) * 8;
        let used_id = read_dma_u32(&self.used, used_offset);
        let used_length = read_dma_u32(&self.used, used_offset + 4) as usize;
        self.used_index = self.used_index.wrapping_add(1);
        let expected_length = if output.is_some() { data_len + 1 } else { 1 };
        if used_id != 0 || used_length != expected_length {
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        let status = read_dma_u8(&self.request, 16);
        if status != 0 {
            return Err(DeviceError::IoFailure);
        }
        if let Some(slice) = output {
            // SAFETY: Completion status and used length were validated before copying.
            unsafe {
                core::ptr::copy_nonoverlapping(self.data.as_ptr(), slice.as_mut_ptr(), data_len)
            };
        }
        Ok(())
    }
}

impl BlockDevice for VirtioBlockDevice {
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
        validate_io(self, lba, buffer.len())?;
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(MAX_TRANSFER_BYTES);
            let sector = lba + (completed / 512) as u64;
            self.transfer(
                0,
                sector,
                Some(&mut buffer[completed..completed + length]),
                None,
            )?;
            completed += length;
        }
        Ok(())
    }

    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError> {
        if self.read_only {
            return Err(DeviceError::Unsupported);
        }
        validate_io(self, lba, buffer.len())?;
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(MAX_TRANSFER_BYTES);
            let input = &buffer[completed..completed + length];
            if self.failed {
                return Err(DeviceError::IoFailure);
            }
            let sector = lba + (completed / 512) as u64;
            self.transfer(1, sector, None, Some(input))?;
            completed += length;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        if !self.flush_supported {
            return Err(DeviceError::Unsupported);
        }
        self.transfer(4, 0, None, None)
    }
}

fn validate_io(device: &VirtioBlockDevice, lba: u64, length: usize) -> Result<(), DeviceError> {
    if length == 0 || length % 512 != 0 {
        return Err(DeviceError::InvalidBuffer);
    }
    let sectors = u64::try_from(length / 512).map_err(|_| DeviceError::OutOfRange)?;
    if lba
        .checked_add(sectors)
        .is_none_or(|end| lba >= device.capacity_sectors || end > device.capacity_sectors)
    {
        return Err(DeviceError::OutOfRange);
    }
    Ok(())
}

fn map_region<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
    region: VirtioPciRegion,
) -> Result<MmioWindow, VirtioBlockError> {
    let sized = pci::probe_bar_size(access, device, region.bar)?
        .ok_or(VirtioBlockError::InvalidCapability)?;
    if !matches!(sized.bar.kind, PciBarKind::Memory32 | PciBarKind::Memory64)
        || u64::from(region.offset)
            .checked_add(u64::from(region.length))
            .is_none_or(|end| end > sized.size)
    {
        return Err(VirtioBlockError::InvalidCapability);
    }
    let physical = sized
        .bar
        .base
        .checked_add(u64::from(region.offset))
        .ok_or(VirtioBlockError::InvalidCapability)?;
    let length = usize::try_from(region.length).map_err(|_| VirtioBlockError::InvalidCapability)?;
    let pointer = paging::map_mmio(physical, length).map_err(VirtioBlockError::Paging)?;
    // SAFETY: map_mmio created an uncached mapping for the validated PCI BAR subrange.
    Ok(unsafe { MmioWindow::from_mapped(pointer, length)? })
}

fn wait_status(common: &MmioWindow, expected: u8) -> Result<(), VirtioBlockError> {
    for _ in 0..POLL_LIMIT {
        if common.read_u8(20)? == expected {
            return Ok(());
        }
        spin_loop();
    }
    Err(VirtioBlockError::Timeout)
}

fn read_features(common: &mut MmioWindow) -> Result<u64, VirtioBlockError> {
    common.write_u32(0, 0)?;
    let low = common.read_u32(4)?;
    common.write_u32(0, 1)?;
    let high = common.read_u32(4)?;
    Ok((u64::from(high) << 32) | u64::from(low))
}

fn write_features(common: &mut MmioWindow, features: u64) -> Result<(), VirtioBlockError> {
    common.write_u32(8, 0)?;
    common.write_u32(12, features as u32)?;
    common.write_u32(8, 1)?;
    common.write_u32(12, (features >> 32) as u32)?;
    Ok(())
}

fn write_mmio_u64(
    window: &mut MmioWindow,
    offset: usize,
    value: u64,
) -> Result<(), VirtioBlockError> {
    window.write_u32(offset, value as u32)?;
    window.write_u32(offset + 4, (value >> 32) as u32)?;
    Ok(())
}

fn write_descriptor(
    buffer: &mut DmaBuffer,
    index: u16,
    address: u64,
    length: u32,
    flags: u16,
    next: u16,
) {
    let offset = usize::from(index) * 16;
    write_dma_u64(buffer, offset, address);
    write_dma_u32(buffer, offset + 8, length);
    write_dma_u16(buffer, offset + 12, flags);
    write_dma_u16(buffer, offset + 14, next);
}

fn write_dma_u8(buffer: &mut DmaBuffer, offset: usize, value: u8) {
    // SAFETY: Every caller uses offsets within the page allocated for the DMA structures.
    unsafe { write_volatile(buffer.as_mut_ptr().add(offset), value) };
}

fn write_dma_u16(buffer: &mut DmaBuffer, offset: usize, value: u16) {
    // SAFETY: Offsets and natural alignment are fixed by the VirtIO split-ring layout.
    unsafe { write_volatile(buffer.as_mut_ptr().add(offset).cast::<u16>(), value) };
}

fn write_dma_u32(buffer: &mut DmaBuffer, offset: usize, value: u32) {
    // SAFETY: Offsets and natural alignment are fixed by the VirtIO request/descriptor layout.
    unsafe { write_volatile(buffer.as_mut_ptr().add(offset).cast::<u32>(), value) };
}

fn write_dma_u64(buffer: &mut DmaBuffer, offset: usize, value: u64) {
    // SAFETY: Offsets and natural alignment are fixed by the VirtIO request/descriptor layout.
    unsafe { write_volatile(buffer.as_mut_ptr().add(offset).cast::<u64>(), value) };
}

fn read_dma_u8(buffer: &DmaBuffer, offset: usize) -> u8 {
    // SAFETY: Offset addresses the status byte reserved in the DMA request page.
    unsafe { read_volatile(buffer.as_ptr().add(offset)) }
}

fn read_dma_u16(buffer: &DmaBuffer, offset: usize) -> u16 {
    // SAFETY: Offsets and natural alignment are fixed by the split-ring layout.
    unsafe { read_volatile(buffer.as_ptr().add(offset).cast::<u16>()) }
}

fn read_dma_u32(buffer: &DmaBuffer, offset: usize) -> u32 {
    // SAFETY: Offsets and natural alignment are fixed by the split-ring layout.
    unsafe { read_volatile(buffer.as_ptr().add(offset).cast::<u32>()) }
}
