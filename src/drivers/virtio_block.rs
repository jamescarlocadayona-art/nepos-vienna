use core::{
    hint::spin_loop,
    ptr::{read_volatile, write_volatile},
    sync::atomic::{fence, AtomicBool, AtomicU64, Ordering},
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
const MSI_VECTOR: u16 = 48;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VirtioInterruptMode {
    Polling,
    Intx,
    Msi,
    MsiX,
}

static ISR_ADDRESS: AtomicU64 = AtomicU64::new(0);
static INTERRUPT_PENDING: AtomicBool = AtomicBool::new(false);
static INTERRUPT_COUNT: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
extern "C" fn virtio_block_interrupt_handler(
    _frame: &mut crate::arch::x86_64::idt::InterruptFrame,
) {
    let address = ISR_ADDRESS.load(Ordering::Acquire);
    if address != 0 {
        // SAFETY: ISR_ADDRESS is set only from a validated modern VirtIO ISR MMIO mapping.
        let isr = unsafe { read_volatile(address as *const u8) };
        if isr != 0 {
            INTERRUPT_PENDING.store(true, Ordering::Release);
            INTERRUPT_COUNT.fetch_add(1, Ordering::AcqRel);
        }
    }
}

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
    interrupt_mode: VirtioInterruptMode,
    descriptors: DmaBuffer,
    available: DmaBuffer,
    used: DmaBuffer,
    request_slots: [Option<DmaBuffer>; 8],
    data_slots: [Option<DmaBuffer>; 8],
    active_slots: [bool; 8],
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
            interrupt_mode: VirtioInterruptMode::Polling,
            descriptors: DmaBuffer::allocate(4096, 16, 1 << 52)?,
            available: DmaBuffer::allocate(4096, 2, 1 << 52)?,
            used: DmaBuffer::allocate(4096, 4, 1 << 52)?,
            request_slots: [const { None }; 8],
            data_slots: [const { None }; 8],
            active_slots: [false; 8],
            queue_size: 0,
            available_index: 0,
            used_index: 0,
            notify_multiplier,
            capacity_sectors: 0,
            read_only: true,
            flush_supported: false,
            failed: false,
        };
        for slot in 0..8 {
            driver.request_slots[slot] = Some(DmaBuffer::allocate(4096, 16, 1 << 52)?);
            driver.data_slots[slot] = Some(DmaBuffer::allocate(MAX_TRANSFER_BYTES, 4096, 1 << 52)?);
        }
        if let Some(isr) = driver._isr.as_ref() {
            ISR_ADDRESS.store(isr.as_ptr() as u64, Ordering::Release);
        } else {
            ISR_ADDRESS.store(0, Ordering::Release);
        }
        INTERRUPT_PENDING.store(false, Ordering::Release);
        driver.initialize_transport(access, device)?;
        Ok(driver)
    }

    pub const fn interrupt_mode(&self) -> VirtioInterruptMode {
        self.interrupt_mode
    }

    pub fn interrupt_count(&self) -> u64 {
        INTERRUPT_COUNT.load(Ordering::Acquire)
    }

    pub fn queue_status(&self) -> (u16, u16, usize) {
        (
            self.queue_size,
            self.available_index,
            self.active_slots.iter().filter(|active| **active).count(),
        )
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
                self.failed = false;
                self.capacity_sectors = 0;
                self.queue_size = 0;
                self.available_index = 0;
                self.used_index = 0;
                self.active_slots = [false; 8];
                for index in 0..self.available.allocated_len().min(4096) {
                    // SAFETY: available ring is a device-owned DMA page.
                    unsafe { write_volatile(self.available.as_mut_ptr().add(index), 0) };
                }
                for index in 0..self.used.allocated_len().min(4096) {
                    // SAFETY: used ring is a device-owned DMA page.
                    unsafe { write_volatile(self.used.as_mut_ptr().add(index), 0) };
                }
                for slot in 0..8 {
                    for index in 0..16 {
                        // SAFETY: descriptor slots remain within their fixed DMA pages.
                        unsafe {
                            write_volatile(self.descriptors.as_mut_ptr().add(slot * 48 + index), 0)
                        };
                    }
                }
                fence(Ordering::Release);
                return Ok(());
            }
            spin_loop();
        }
        self.failed = true;
        Err(VirtioBlockError::Timeout)
    }

    pub fn reset_and_reinitialize<A: ConfigAccess>(
        &mut self,
        access: &mut A,
        device: &PciDevice,
    ) -> Result<(), VirtioBlockError> {
        self.reset()?;
        self.initialize_transport(access, device)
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
        self.interrupt_mode = VirtioInterruptMode::Polling;
        match setup_interrupt(access, device) {
            Ok(mode) => self.interrupt_mode = mode,
            Err(_) => self.interrupt_mode = VirtioInterruptMode::Polling,
        }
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

    fn process_used_completions(&mut self) {
        self.used.sync_for_cpu();
        let ring_index = read_dma_u16(&self.used, 2);
        while self.used_index != ring_index {
            let offset = 4 + usize::from(self.used_index % self.queue_size) * 8;
            let used_id = read_dma_u32(&self.used, offset);
            if let Some(slot) = (used_id as usize).checked_div(3) {
                if slot < 8 {
                    self.active_slots[slot] = false;
                }
            }
            self.used_index = self.used_index.wrapping_add(1);
        }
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
        let mut slot = None;
        for attempt in 0..POLL_LIMIT {
            for candidate in 0..self.queue_size as usize {
                if !self.active_slots[candidate] {
                    slot = Some(candidate);
                    break;
                }
            }
            if slot.is_some() {
                break;
            }
            self.process_used_completions();
            if attempt % 4096 == 0 {
                spin_loop();
            }
        }
        let slot = slot.ok_or(DeviceError::Timeout)?;
        self.active_slots[slot] = true;
        let request = self.request_slots[slot]
            .as_mut()
            .ok_or(DeviceError::IoFailure)?;
        let data = self.data_slots[slot]
            .as_mut()
            .ok_or(DeviceError::IoFailure)?;
        if let Some(input) = input {
            // SAFETY: The caller's input is live and the preallocated DMA bounce buffer has
            // at least `data_len` bytes.
            unsafe { core::ptr::copy_nonoverlapping(input.as_ptr(), data.as_mut_ptr(), data_len) };
        }
        write_dma_u32(request, 0, request_type);
        write_dma_u32(request, 4, 0);
        write_dma_u64(request, 8, sector);
        write_dma_u8(request, 16, 0xff);
        let descriptor_base = descriptor_id(slot);
        write_descriptor(
            &mut self.descriptors,
            descriptor_base,
            request.physical_address(),
            16,
            DESCRIPTOR_NEXT,
            descriptor_base + 1,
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
                descriptor_base + 1,
                data.physical_address(),
                data_len as u32,
                data_flags,
                descriptor_base + 2,
            );
            write_descriptor(
                &mut self.descriptors,
                descriptor_base + 2,
                request.physical_address() + 16,
                1,
                DESCRIPTOR_DEVICE_WRITES,
                0,
            );
        } else {
            write_descriptor(
                &mut self.descriptors,
                descriptor_base + 1,
                request.physical_address() + 16,
                1,
                DESCRIPTOR_DEVICE_WRITES,
                0,
            );
        }
        let ring_offset = 4 + usize::from(self.available_index % self.queue_size) * 2;
        write_dma_u16(&mut self.available, ring_offset, descriptor_base);
        write_dma_u16(&mut self.available, 2, self.available_index.wrapping_add(1));
        self.available_index = self.available_index.wrapping_add(1);
        self.descriptors.sync_for_device();
        request.sync_for_device();
        data.sync_for_device();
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
            if INTERRUPT_PENDING.swap(false, Ordering::AcqRel) {
                // Re-read the ring after the ISR acknowledgement.
                self.used.sync_for_cpu();
                if read_dma_u16(&self.used, 2) != self.used_index {
                    completed = true;
                    break;
                }
            }
            spin_loop();
        }
        if !completed {
            self.active_slots[slot] = false;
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
        if used_id != u32::from(descriptor_base) || used_length != expected_length {
            self.active_slots[slot] = false;
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        let status = read_dma_u8(request, 16);
        if status != 0 {
            self.active_slots[slot] = false;
            return Err(DeviceError::IoFailure);
        }
        if let Some(slice) = output {
            // SAFETY: Completion status and used length were validated before copying.
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), slice.as_mut_ptr(), data_len) };
        }
        self.active_slots[slot] = false;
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

fn setup_interrupt<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
) -> Result<VirtioInterruptMode, VirtioBlockError> {
    let capabilities = pci::read_capabilities(access, device)?;

    if let Some(offset) = capabilities.msix_offset {
        if configure_msix(access, device, offset).is_ok()
            && crate::arch::x86_64::irq::register_msi(virtio_block_interrupt_handler).is_ok()
        {
            return Ok(VirtioInterruptMode::MsiX);
        }
    }
    if let Some(offset) = capabilities.msi_offset {
        if configure_msi(access, device, offset).is_ok()
            && crate::arch::x86_64::irq::register_msi(virtio_block_interrupt_handler).is_ok()
        {
            return Ok(VirtioInterruptMode::Msi);
        }
    }
    if let Some(irq) = capabilities.interrupt_line {
        if irq < 16
            && crate::arch::x86_64::irq::register(irq, virtio_block_interrupt_handler).is_ok()
        {
            return Ok(VirtioInterruptMode::Intx);
        }
    }
    Ok(VirtioInterruptMode::Polling)
}

fn configure_msi<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
    offset: u16,
) -> Result<(), PciError> {
    let control = access.read_u32(device.address, offset)? as u16;
    let is64 = control & (1 << 7) != 0;
    access.write_u32(device.address, offset + 4, 0xfee0_0000)?;
    if is64 {
        access.write_u32(device.address, offset + 8, 0)?;
        access.write_u32(device.address, offset + 12, u32::from(MSI_VECTOR))?;
        access.write_u32(device.address, offset, (u32::from(control) & !0xffff) | 1)?;
    } else {
        access.write_u32(device.address, offset + 8, u32::from(MSI_VECTOR))?;
        access.write_u32(device.address, offset, (u32::from(control) & !0xffff) | 1)?;
    }
    let command = access.read_u32(device.address, 0x04)? as u16;
    access.write_command(device.address, command | 0x6)
}

fn configure_msix<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
    offset: u16,
) -> Result<(), PciError> {
    let control = access.read_u32(device.address, offset)? as u16;
    if control & 0x7ff == 0 {
        return Err(PciError::InvalidCapabilityList);
    }
    let table = access.read_u32(device.address, offset + 4)?;
    let bar_index = (table & 7) as u8;
    let table_offset = table & !7;
    let sized = pci::probe_bar_size(access, device, bar_index)?.ok_or(PciError::InvalidBar)?;
    if !matches!(sized.bar.kind, PciBarKind::Memory32 | PciBarKind::Memory64)
        || u64::from(table_offset)
            .checked_add(16)
            .is_none_or(|end| end > sized.size)
    {
        return Err(PciError::InvalidBar);
    }
    let physical = sized
        .bar
        .base
        .checked_add(u64::from(table_offset))
        .ok_or(PciError::InvalidBar)?;
    let pointer = paging::map_mmio(physical, 16).map_err(|_| PciError::MmioAccessFailed)?;
    // SAFETY: probe_bar_size and the MSI-X table bounds validated this 16-byte BAR subrange.
    let window =
        unsafe { MmioWindow::from_mapped(pointer, 16).map_err(|_| PciError::MmioAccessFailed)? };
    let mut table_window = window;
    table_window
        .write_u32(0, 0xfee0_0000)
        .map_err(|_| PciError::MmioAccessFailed)?;
    table_window
        .write_u32(4, 0)
        .map_err(|_| PciError::MmioAccessFailed)?;
    table_window
        .write_u32(8, u32::from(MSI_VECTOR))
        .map_err(|_| PciError::MmioAccessFailed)?;
    table_window
        .write_u32(12, 0)
        .map_err(|_| PciError::MmioAccessFailed)?;
    let control = access.read_u32(device.address, offset)?;
    access.write_u32(device.address, offset, (control & !(1 << 14)) | (1 << 15))?;
    let command = access.read_u32(device.address, 0x04)? as u16;
    access.write_command(device.address, command | 0x6)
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

fn descriptor_id(slot: usize) -> u16 {
    (slot as u16).saturating_mul(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_ids_are_unique_across_request_slots() {
        let ids: [u16; 8] = core::array::from_fn(descriptor_id);
        assert_eq!(ids, [0, 3, 6, 9, 12, 15, 18, 21]);
    }

    #[test]
    fn queue_slot_capacity_is_bounded() {
        assert_eq!(MAX_QUEUE_SIZE, 8);
        assert!(MAX_TRANSFER_BYTES >= 512);
        assert_eq!(MAX_TRANSFER_BYTES % 512, 0);
    }
}
