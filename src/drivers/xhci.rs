use core::{hint::spin_loop, ptr::read_volatile, ptr::write_volatile};

use nepos_kernel::{
    devices::{BlockDevice, DeviceError, StorageInfo},
    pci::{self, ConfigAccess, PciBarKind, PciDevice},
    usb::{
        self, BotTransaction, CommandBlockWrapper, CommandStatusWrapper, MassStorageEndpoints,
        UsbDeviceDescriptor, UsbError, BOT_CBW_LENGTH, BOT_CSW_LENGTH, MAX_USB_TRANSFER_BYTES,
        SCSI_CDB_LENGTH,
    },
};

use crate::{
    arch::x86_64::paging,
    kprintln,
    memory::dma::{DmaBuffer, DmaError},
};

const POLL_LIMIT: usize = 30_000_000;
const BAR_MAP_LIMIT: usize = 16 * 1024 * 1024;
const MIN_BAR_LENGTH: usize = 0x4000;
const RING_TRBS: usize = 256;
const RING_LINK_INDEX: usize = RING_TRBS - 1;
const MAX_PORTS: usize = 64;
const MAX_BLOCK_SIZE: usize = 4096;
const MAX_DMA32_ADDRESS: u64 = 1 << 32;

const USBCMD_RUN: u32 = 1;
const USBCMD_RESET: u32 = 1 << 1;
const USBSTS_HALTED: u32 = 1;
const USBSTS_CONTROLLER_NOT_READY: u32 = 1 << 11;
const PORTSC_CONNECTED: u32 = 1;
const PORTSC_ENABLED: u32 = 1 << 1;
const PORTSC_RESET: u32 = 1 << 4;
const PORTSC_CHANGE_BITS: u32 = 0x00fe_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XhciError {
    UnsupportedDevice,
    InvalidBar,
    BarTooSmall,
    InvalidCapabilities,
    ControllerNotHalted,
    ResetTimeout,
    ControllerNotReady,
    LegacyHandoffTimeout,
    NoConnectedDevice,
    PortResetTimeout,
    NoDeviceSlot,
    CommandTimeout,
    CommandFailed(u8),
    TransferTimeout,
    TransferFailed(u8),
    InvalidContext,
    DeviceDescriptor(UsbError),
    ConfigurationDescriptor(UsbError),
    MassStorageNotFound,
    InvalidCapacity,
    Dma(DmaError),
    Paging(paging::MapError),
    Pci(pci::PciError),
    Device(DeviceError),
}

impl From<DmaError> for XhciError {
    fn from(error: DmaError) -> Self {
        Self::Dma(error)
    }
}

impl From<pci::PciError> for XhciError {
    fn from(error: pci::PciError) -> Self {
        Self::Pci(error)
    }
}

impl From<DeviceError> for XhciError {
    fn from(error: DeviceError) -> Self {
        Self::Device(error)
    }
}

#[derive(Clone, Copy)]
struct RingCursor {
    index: usize,
    cycle: u32,
}

impl RingCursor {
    const fn new() -> Self {
        Self { index: 0, cycle: 1 }
    }

    fn advance(&mut self, ring: &DmaBuffer) -> (u64, u32) {
        let address = ring.physical_address() + (self.index * 16) as u64;
        let cycle = self.cycle;
        self.index += 1;
        if self.index == RING_LINK_INDEX {
            write_trb(
                ring,
                self.index,
                ring.physical_address() as u64,
                0,
                (6 << 10) | (1 << 1) | self.cycle,
            );
            self.index = 0;
            self.cycle ^= 1;
        }
        (address, cycle)
    }
}

struct XhciController {
    mmio: *mut u8,
    mmio_length: usize,
    operational: usize,
    doorbells: usize,
    runtime: usize,
    context_size: usize,
    max_slots: u8,
    max_ports: u8,
    command_ring: DmaBuffer,
    event_ring: DmaBuffer,
    erst: DmaBuffer,
    dcbaa: DmaBuffer,
    command_cursor: RingCursor,
    event_index: usize,
    event_cycle: u32,
    slot_id: u8,
    root_port: u8,
    speed: u8,
    device_context: DmaBuffer,
    input_context: DmaBuffer,
    ep0_ring: DmaBuffer,
    ep0_data: DmaBuffer,
    bulk_in_ring: DmaBuffer,
    bulk_out_ring: DmaBuffer,
    bulk_data: DmaBuffer,
    ep0_cursor: RingCursor,
    bulk_in_cursor: RingCursor,
    bulk_out_cursor: RingCursor,
}

pub struct XhciUsbStorage {
    controller: XhciController,
    endpoints: MassStorageEndpoints,
    device: UsbDeviceDescriptor,
    storage: StorageInfo,
    next_tag: u32,
    failed: bool,
    inquiry_vendor: [u8; 8],
    inquiry_product: [u8; 16],
}

impl XhciUsbStorage {
    pub fn initialize<A: ConfigAccess>(
        access: &mut A,
        device: &PciDevice,
    ) -> Result<Self, XhciError> {
        if device.class_code != 0x0c
            || device.subclass != 0x03
            || device.programming_interface != 0x30
        {
            return Err(XhciError::UnsupportedDevice);
        }
        let sized = pci::probe_bar_size(access, device, 0)?.ok_or(XhciError::InvalidBar)?;
        if sized.bar.kind == PciBarKind::Io
            || sized.size < MIN_BAR_LENGTH as u64
            || sized.size > BAR_MAP_LIMIT as u64
        {
            return Err(XhciError::BarTooSmall);
        }
        let map_length = sized.size as usize;
        let mmio = paging::map_mmio(sized.bar.base, map_length).map_err(XhciError::Paging)?;
        let command = access.read_u32(device.address, 0x04)? as u16;
        access.write_command(device.address, command | 0x6)?;
        kprintln!(
            "xHCI: mapped controller BAR0=0x{:x} length=0x{:x}",
            sized.bar.base,
            sized.size
        );
        let mut controller = XhciController::new(mmio, map_length)?;
        controller.initialize().map_err(|error| {
            kprintln!("xHCI: controller initialization failed: {:?}", error);
            error
        })?;
        controller.enumerate_mass_storage().map_err(|error| {
            kprintln!("xHCI: USB enumeration failed: {:?}", error);
            error
        })?;
        let mut storage = Self {
            controller,
            endpoints: MassStorageEndpoints {
                configuration_value: 0,
                interface_number: 0,
                interface_alternate: 0,
                bulk_in_address: 0,
                bulk_out_address: 0,
                bulk_in_max_packet: 0,
                bulk_out_max_packet: 0,
            },
            device: UsbDeviceDescriptor {
                usb_version: 0,
                device_class: 0,
                device_subclass: 0,
                protocol: 0,
                max_packet_size_zero: 0,
                vendor_id: 0,
                product_id: 0,
                device_version: 0,
                configurations: 0,
            },
            storage: StorageInfo {
                block_size: 0,
                block_count: 0,
                removable: true,
            },
            next_tag: 1,
            failed: false,
            inquiry_vendor: [0; 8],
            inquiry_product: [0; 16],
        };
        storage.configure_mass_storage()?;
        storage.identify_scsi()?;
        Ok(storage)
    }

    pub const fn usb_identity(&self) -> (u16, u16) {
        (self.device.vendor_id, self.device.product_id)
    }

    pub fn inquiry_identity(&self) -> (&[u8; 8], &[u8; 16]) {
        (&self.inquiry_vendor, &self.inquiry_product)
    }

    pub fn root_port(&self) -> u8 {
        self.controller.root_port
    }

    fn configure_mass_storage(&mut self) -> Result<(), XhciError> {
        let mut descriptor_bytes = [0u8; 18];
        self.controller
            .get_descriptor(1, 0, &mut descriptor_bytes)?;
        self.device =
            UsbDeviceDescriptor::parse(&descriptor_bytes).map_err(XhciError::DeviceDescriptor)?;

        let ep0_packet = if self.device.max_packet_size_zero == 9 && self.controller.speed >= 4 {
            512
        } else {
            u16::from(self.device.max_packet_size_zero)
        };
        if ep0_packet == 0 || ep0_packet > 512 {
            return Err(XhciError::InvalidContext);
        }
        self.controller.update_ep0_packet_size(ep0_packet)?;

        let mut config_header = [0u8; 9];
        self.controller.get_descriptor(2, 0, &mut config_header)?;
        let total_length = u16::from_le_bytes([config_header[2], config_header[3]]) as usize;
        if !(9..=nepos_kernel::usb::MAX_USB_DESCRIPTOR_BYTES).contains(&total_length) {
            return Err(XhciError::ConfigurationDescriptor(
                UsbError::DescriptorTooLarge,
            ));
        }
        let mut config_bytes = [0u8; nepos_kernel::usb::MAX_USB_DESCRIPTOR_BYTES];
        self.controller
            .get_descriptor(2, 0, &mut config_bytes[..total_length])?;
        self.endpoints = usb::parse_mass_storage_endpoints(&config_bytes[..total_length])
            .map_err(XhciError::ConfigurationDescriptor)?;
        kprintln!(
            "xHCI: mass-storage endpoints IN=0x{:02x}/{} OUT=0x{:02x}/{} interface={} alternate={}",
            self.endpoints.bulk_in_address,
            self.endpoints.bulk_in_max_packet,
            self.endpoints.bulk_out_address,
            self.endpoints.bulk_out_max_packet,
            self.endpoints.interface_number,
            self.endpoints.interface_alternate
        );
        self.controller
            .set_configuration(self.endpoints.configuration_value)?;
        if self.endpoints.interface_alternate != 0 {
            self.controller.set_interface(
                self.endpoints.interface_number,
                self.endpoints.interface_alternate,
            )?;
        }
        self.controller.configure_bulk_endpoints(self.endpoints)?;
        Ok(())
    }

    fn identify_scsi(&mut self) -> Result<(), XhciError> {
        let mut inquiry = [0u8; 36];
        let mut cdb = [0u8; SCSI_CDB_LENGTH];
        usb::scsi_inquiry(&mut cdb, inquiry.len() as u8);
        self.scsi_command(&cdb, 6, Some(&mut inquiry), None)?;
        self.inquiry_vendor.copy_from_slice(&inquiry[8..16]);
        self.inquiry_product.copy_from_slice(&inquiry[16..32]);

        usb::scsi_test_unit_ready(&mut cdb);
        self.scsi_command(&cdb, 6, None, None)?;

        let mut capacity = [0u8; 8];
        usb::scsi_read_capacity_10(&mut cdb);
        self.scsi_command(&cdb, 10, Some(&mut capacity), None)?;
        let last_lba = u32::from_be_bytes(capacity[..4].try_into().unwrap());
        let block_size = u32::from_be_bytes(capacity[4..8].try_into().unwrap());
        if last_lba == u32::MAX
            || block_size == 0
            || block_size as usize > MAX_BLOCK_SIZE
            || !block_size.is_power_of_two()
        {
            return Err(XhciError::InvalidCapacity);
        }
        self.storage = StorageInfo {
            block_size,
            block_count: u64::from(last_lba) + 1,
            removable: true,
        };
        Ok(())
    }

    fn scsi_command(
        &mut self,
        cdb: &[u8; SCSI_CDB_LENGTH],
        cdb_length: u8,
        mut data_in: Option<&mut [u8]>,
        data_out: Option<&[u8]>,
    ) -> Result<(), XhciError> {
        if self.failed || data_in.is_some() && data_out.is_some() {
            return Err(XhciError::Device(DeviceError::IoFailure));
        }
        let length = data_in.as_ref().map_or_else(
            || data_out.map_or(0, |bytes| bytes.len()),
            |bytes| bytes.len(),
        );
        if length > MAX_USB_TRANSFER_BYTES {
            return Err(XhciError::Device(DeviceError::InvalidBuffer));
        }
        let tag = self.next_tag;
        self.next_tag = self.next_tag.wrapping_add(1).max(1);
        let mut cbw = [0u8; BOT_CBW_LENGTH];
        CommandBlockWrapper {
            tag,
            transfer_length: length as u32,
            direction_in: data_in.is_some(),
            lun: 0,
            cdb: *cdb,
            cdb_length,
        }
        .encode(&mut cbw)
        .map_err(|_| XhciError::Device(DeviceError::InvalidBuffer))?;
        let mut transaction = BotTransaction::new(length, data_in.is_some());
        transaction
            .command_sent()
            .map_err(|_| XhciError::Device(DeviceError::IoFailure))?;
        let result = (|| {
            self.controller
                .bulk_out(self.endpoints.bulk_out_address, &cbw)?;
            if let Some(output) = data_in.as_deref_mut() {
                self.controller
                    .bulk_in(self.endpoints.bulk_in_address, output)?;
                transaction
                    .data_completed(true)
                    .map_err(|_| XhciError::Device(DeviceError::IoFailure))?;
            } else if let Some(input) = data_out {
                self.controller
                    .bulk_out(self.endpoints.bulk_out_address, input)?;
                transaction
                    .data_completed(false)
                    .map_err(|_| XhciError::Device(DeviceError::IoFailure))?;
            }
            let mut csw = [0u8; BOT_CSW_LENGTH];
            self.controller
                .bulk_in(self.endpoints.bulk_in_address, &mut csw)?;
            let parsed = CommandStatusWrapper::parse(&csw, tag).map_err(|error| match error {
                UsbError::CommandFailed | UsbError::PhaseError | UsbError::InvalidCsw => {
                    XhciError::Device(DeviceError::IoFailure)
                }
                _ => XhciError::Device(DeviceError::IoFailure),
            })?;
            if parsed.residue != 0 {
                return Err(XhciError::Device(DeviceError::IoFailure));
            }
            transaction
                .status_completed(true)
                .map_err(|_| XhciError::Device(DeviceError::IoFailure))
        })();
        if let Err(error) = result {
            kprintln!(
                "xHCI: BOT opcode=0x{:02x} length={} failed: {:?}",
                cdb[0],
                length,
                error
            );
            self.failed = true;
        }
        result
    }

    fn transfer_scsi_read(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError> {
        usb::validate_transfer(self.storage, lba, buffer.len())
            .map_err(|_| DeviceError::InvalidBuffer)?;
        if self.failed {
            return Err(DeviceError::IoFailure);
        }
        let mut offset = 0usize;
        while offset < buffer.len() {
            let chunk = (buffer.len() - offset).min(MAX_USB_TRANSFER_BYTES);
            let blocks = u16::try_from(chunk / self.storage.block_size as usize)
                .map_err(|_| DeviceError::InvalidBuffer)?;
            let current_lba = lba
                .checked_add((offset / self.storage.block_size as usize) as u64)
                .ok_or(DeviceError::OutOfRange)?;
            let mut cdb = [0; SCSI_CDB_LENGTH];
            usb::scsi_read_10(&mut cdb, current_lba, blocks)
                .map_err(|_| DeviceError::OutOfRange)?;
            self.scsi_command(&cdb, 10, Some(&mut buffer[offset..offset + chunk]), None)
                .map_err(map_device_error)?;
            offset += chunk;
        }
        Ok(())
    }

    fn transfer_scsi_write(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError> {
        usb::validate_transfer(self.storage, lba, buffer.len())
            .map_err(|_| DeviceError::InvalidBuffer)?;
        if self.failed {
            return Err(DeviceError::IoFailure);
        }
        let mut offset = 0usize;
        while offset < buffer.len() {
            let chunk = (buffer.len() - offset).min(MAX_USB_TRANSFER_BYTES);
            let blocks = u16::try_from(chunk / self.storage.block_size as usize)
                .map_err(|_| DeviceError::InvalidBuffer)?;
            let current_lba = lba
                .checked_add((offset / self.storage.block_size as usize) as u64)
                .ok_or(DeviceError::OutOfRange)?;
            let mut cdb = [0; SCSI_CDB_LENGTH];
            usb::scsi_write_10(&mut cdb, current_lba, blocks)
                .map_err(|_| DeviceError::OutOfRange)?;
            self.scsi_command(&cdb, 10, None, Some(&buffer[offset..offset + chunk]))
                .map_err(map_device_error)?;
            offset += chunk;
        }
        Ok(())
    }
}

impl BlockDevice for XhciUsbStorage {
    fn identify(&mut self) -> Result<StorageInfo, DeviceError> {
        if self.failed || self.storage.block_count == 0 {
            return Err(DeviceError::NotInitialized);
        }
        if !self.controller.device_connected() {
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        Ok(self.storage)
    }

    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError> {
        if !self.controller.device_connected() {
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        self.transfer_scsi_read(lba, buffer)
    }

    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError> {
        if !self.controller.device_connected() {
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        usb::validate_transfer(self.storage, lba, buffer.len())
            .map_err(|_| DeviceError::InvalidBuffer)?;
        if !self.controller.device_connected() {
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        self.transfer_scsi_write(lba, buffer)
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        if self.failed || !self.controller.device_connected() {
            self.failed = true;
            return Err(DeviceError::IoFailure);
        }
        let mut cdb = [0; SCSI_CDB_LENGTH];
        usb::scsi_synchronize_cache_10(&mut cdb);
        self.scsi_command(&cdb, 10, None, None)
            .map_err(map_device_error)
    }
}

fn map_device_error(error: XhciError) -> DeviceError {
    match error {
        XhciError::Device(error) => error,
        XhciError::TransferTimeout | XhciError::CommandTimeout => DeviceError::Timeout,
        _ => DeviceError::IoFailure,
    }
}

impl XhciController {
    fn new(mmio: *mut u8, mmio_length: usize) -> Result<Self, XhciError> {
        if mmio_length < MIN_BAR_LENGTH {
            return Err(XhciError::BarTooSmall);
        }
        let capability_length = read_mmio_u8(mmio, 0);
        let version = (read_mmio_u32(mmio, 0) >> 16) as u16;
        let structural = read_mmio_u32(mmio, 4);
        let hccparams1 = read_mmio_u32(mmio, 0x10);
        if capability_length < 0x20 || version < 0x0100 {
            return Err(XhciError::InvalidCapabilities);
        }
        let operational = capability_length as usize;
        let doorbells = (read_mmio_u32(mmio, 0x14) & !0x3) as usize;
        let runtime = (read_mmio_u32(mmio, 0x18) & !0x1f) as usize;
        let max_slots = structural as u8;
        let max_ports = (structural >> 24) as u8;
        let context_size = if hccparams1 & (1 << 2) != 0 { 64 } else { 32 };
        if max_slots == 0
            || max_ports == 0
            || doorbells.checked_add(4).is_none_or(|end| end > mmio_length)
            || runtime
                .checked_add(0x40)
                .is_none_or(|end| end > mmio_length)
            || operational
                .checked_add(0x400 + (max_ports as usize) * 0x10)
                .is_none_or(|end| end > mmio_length)
        {
            return Err(XhciError::InvalidCapabilities);
        }
        let dma_limit = if hccparams1 & 1 != 0 {
            1 << 52
        } else {
            MAX_DMA32_ADDRESS
        };
        let command_ring = DmaBuffer::allocate(4096, 64, dma_limit)?;
        let event_ring = DmaBuffer::allocate(4096, 64, dma_limit)?;
        let erst = DmaBuffer::allocate(4096, 64, dma_limit)?;
        let dcbaa = DmaBuffer::allocate(4096, 64, dma_limit)?;
        let device_context = DmaBuffer::allocate(4096, context_size, dma_limit)?;
        let input_context = DmaBuffer::allocate(4096, context_size, dma_limit)?;
        let ep0_ring = DmaBuffer::allocate(4096, 64, dma_limit)?;
        let ep0_data = DmaBuffer::allocate(MAX_USB_TRANSFER_BYTES, 4096, dma_limit)?;
        let bulk_in_ring = DmaBuffer::allocate(4096, 64, dma_limit)?;
        let bulk_out_ring = DmaBuffer::allocate(4096, 64, dma_limit)?;
        let bulk_data = DmaBuffer::allocate(MAX_USB_TRANSFER_BYTES, 4096, dma_limit)?;
        Ok(Self {
            mmio,
            mmio_length,
            operational,
            doorbells,
            runtime,
            context_size,
            max_slots,
            max_ports,
            command_ring,
            event_ring,
            erst,
            dcbaa,
            command_cursor: RingCursor::new(),
            event_index: 0,
            event_cycle: 1,
            slot_id: 0,
            root_port: 0,
            speed: 0,
            device_context,
            input_context,
            ep0_ring,
            ep0_data,
            bulk_in_ring,
            bulk_out_ring,
            bulk_data,
            ep0_cursor: RingCursor::new(),
            bulk_in_cursor: RingCursor::new(),
            bulk_out_cursor: RingCursor::new(),
        })
    }

    fn initialize(&mut self) -> Result<(), XhciError> {
        self.legacy_handoff()?;
        let command = self.read_op(0);
        self.write_op(0, command & !USBCMD_RUN);
        for _ in 0..POLL_LIMIT {
            if self.read_op(4) & USBSTS_HALTED != 0 {
                break;
            }
            spin_loop();
        }
        if self.read_op(4) & USBSTS_HALTED == 0 {
            return Err(XhciError::ControllerNotHalted);
        }
        self.write_op(0, self.read_op(0) | USBCMD_RESET);
        let mut reset_done = false;
        for _ in 0..POLL_LIMIT {
            if self.read_op(0) & USBCMD_RESET == 0 {
                reset_done = true;
                break;
            }
            spin_loop();
        }
        if !reset_done {
            return Err(XhciError::ResetTimeout);
        }
        let mut ready = false;
        for _ in 0..POLL_LIMIT {
            if self.read_op(4) & USBSTS_CONTROLLER_NOT_READY == 0 {
                ready = true;
                break;
            }
            spin_loop();
        }
        if !ready {
            return Err(XhciError::ControllerNotReady);
        }

        self.command_ring.sync_for_device();
        self.event_ring.sync_for_device();
        self.erst.sync_for_device();
        self.dcbaa.sync_for_device();
        self.write_op(0x30, self.dcbaa.physical_address() as u32);
        self.write_op(0x34, (self.dcbaa.physical_address() >> 32) as u32);
        self.write_op(0x38, self.max_slots as u32);
        self.write_op(0x18, self.command_ring.physical_address() as u32 | 1);
        self.write_op(0x1c, (self.command_ring.physical_address() >> 32) as u32);

        write_dma_u64(&mut self.erst, 0, self.event_ring.physical_address());
        write_dma_u16(&mut self.erst, 8, RING_TRBS as u16);
        self.erst.sync_for_device();
        let ir0 = self.runtime + 0x20;
        self.write_mmio(ir0 + 0x04, 0);
        self.write_mmio(ir0 + 0x08, 1);
        self.write_mmio(ir0 + 0x10, self.erst.physical_address() as u32);
        self.write_mmio(ir0 + 0x14, (self.erst.physical_address() >> 32) as u32);
        self.write_mmio(ir0 + 0x18, self.event_ring.physical_address() as u32);
        self.write_mmio(
            ir0 + 0x1c,
            (self.event_ring.physical_address() >> 32) as u32,
        );
        self.write_mmio(ir0, 1);
        self.write_op(0, self.read_op(0) | USBCMD_RUN);
        for _ in 0..POLL_LIMIT {
            if self.read_op(4) & USBSTS_HALTED == 0 {
                return Ok(());
            }
            spin_loop();
        }
        Err(XhciError::ControllerNotReady)
    }

    fn legacy_handoff(&mut self) -> Result<(), XhciError> {
        let hccparams1 = self.read_mmio(0x10);
        let mut offset = (((hccparams1 >> 16) & 0xffff) as usize) * 4;
        if offset == 0 {
            return Ok(());
        }
        for _ in 0..64 {
            if offset
                .checked_add(4)
                .is_none_or(|end| end > self.mmio_length)
            {
                return Err(XhciError::InvalidCapabilities);
            }
            let header = self.read_mmio(offset);
            let cap_id = header as u8;
            let next = ((header >> 8) & 0xff) as usize * 4;
            if cap_id == 1 {
                self.write_mmio(offset, header | (1 << 24));
                for _ in 0..POLL_LIMIT {
                    if self.read_mmio(offset) & (1 << 16) == 0 {
                        return Ok(());
                    }
                    spin_loop();
                }
                return Err(XhciError::LegacyHandoffTimeout);
            }
            if next == 0 {
                return Ok(());
            }
            offset = offset
                .checked_add(next)
                .ok_or(XhciError::InvalidCapabilities)?;
        }
        Err(XhciError::InvalidCapabilities)
    }

    fn enumerate_mass_storage(&mut self) -> Result<(), XhciError> {
        let port = self.find_connected_port()?;
        self.root_port = port;
        let portsc_offset = self.operational + 0x400 + (port as usize - 1) * 0x10;
        let portsc = self.read_mmio(portsc_offset);
        self.speed = ((portsc >> 10) & 0x0f) as u8;
        self.write_mmio(
            portsc_offset,
            (portsc & !PORTSC_CHANGE_BITS) | PORTSC_RESET | (portsc & PORTSC_CHANGE_BITS),
        );
        let mut enabled = false;
        for _ in 0..POLL_LIMIT {
            let value = self.read_mmio(portsc_offset);
            if value & PORTSC_CONNECTED == 0 {
                return Err(XhciError::NoConnectedDevice);
            }
            if value & PORTSC_ENABLED != 0 && value & PORTSC_RESET == 0 {
                enabled = true;
                break;
            }
            spin_loop();
        }
        if !enabled {
            return Err(XhciError::PortResetTimeout);
        }
        kprintln!(
            "xHCI: port={} speed-id={} PORTSC=0x{:08x}",
            port,
            self.speed,
            self.read_mmio(portsc_offset)
        );
        let slot = self.command(9, 0, 0, 0)?;
        if slot == 0 || slot > self.max_slots {
            return Err(XhciError::NoDeviceSlot);
        }
        self.slot_id = slot;
        kprintln!("xHCI: enabled slot {}", slot);
        self.write_dma_u64_slot(slot, self.device_context.physical_address());
        self.address_device()?;
        Ok(())
    }

    fn find_connected_port(&self) -> Result<u8, XhciError> {
        for port in 1..=self.max_ports.min(MAX_PORTS as u8) {
            let offset = self.operational + 0x400 + (port as usize - 1) * 0x10;
            if self.read_mmio(offset) & PORTSC_CONNECTED != 0 {
                return Ok(port);
            }
        }
        Err(XhciError::NoConnectedDevice)
    }

    fn address_device(&mut self) -> Result<(), XhciError> {
        clear_dma(&mut self.input_context);
        let context_size = self.context_size;
        let slot = unsafe { self.input_context.as_mut_ptr().add(context_size) };
        let ep0 = unsafe { self.input_context.as_mut_ptr().add(context_size * 2) };
        let default_packet: u16 = match self.speed {
            1 | 2 => 8,
            3 => 64,
            4 | 5 => 512,
            _ => return Err(XhciError::InvalidContext),
        };
        unsafe {
            write_volatile(self.input_context.as_mut_ptr().add(4).cast::<u32>(), 0b11);
            write_volatile(
                slot.cast::<u32>(),
                (u32::from(self.speed) << 20) | (1 << 27),
            );
            write_volatile(slot.add(4).cast::<u32>(), u32::from(self.root_port) << 16);
            write_volatile(
                ep0.add(4).cast::<u32>(),
                (3 << 1) | (4 << 3) | (u32::from(default_packet) << 16),
            );
            write_volatile(
                ep0.add(8).cast::<u64>(),
                self.ep0_ring.physical_address() | 1,
            );
            write_volatile(ep0.add(16).cast::<u32>(), 8);
        }
        self.input_context.sync_for_device();
        self.ep0_ring.sync_for_device();
        self.command(
            11,
            self.input_context.physical_address(),
            0,
            u32::from(self.slot_id) << 24,
        )?;
        Ok(())
    }

    fn update_ep0_packet_size(&mut self, packet_size: u16) -> Result<(), XhciError> {
        let ep0 = unsafe { self.input_context.as_mut_ptr().add(self.context_size * 2) };
        let mut control = unsafe { read_volatile(ep0.add(4).cast::<u32>()) };
        control = (control & 0x0000_ffff) | (u32::from(packet_size) << 16);
        clear_dma(&mut self.input_context);
        unsafe {
            write_volatile(self.input_context.as_mut_ptr().add(4).cast::<u32>(), 0b11);
            let slot = self.input_context.as_mut_ptr().add(self.context_size);
            copy_volatile(self.device_context.as_ptr(), slot, self.context_size);
            write_volatile(slot.cast::<u32>(), {
                let old = read_volatile(slot.cast::<u32>());
                (old & !(0x1f << 27)) | (1 << 27)
            });
            write_volatile(self.input_context.as_mut_ptr().add(8).cast::<u32>(), 1 << 1);
            write_volatile(ep0.add(4).cast::<u32>(), control);
            write_volatile(
                ep0.add(8).cast::<u64>(),
                self.ep0_ring.physical_address() | 1,
            );
            write_volatile(ep0.add(16).cast::<u32>(), 8);
        }
        self.input_context.sync_for_device();
        self.command(
            13,
            self.input_context.physical_address(),
            0,
            u32::from(self.slot_id) << 24,
        )?;
        Ok(())
    }

    fn configure_bulk_endpoints(
        &mut self,
        endpoints: MassStorageEndpoints,
    ) -> Result<(), XhciError> {
        let in_dci =
            endpoint_dci(endpoints.bulk_in_address).map_err(|_| XhciError::InvalidContext)?;
        let out_dci =
            endpoint_dci(endpoints.bulk_out_address).map_err(|_| XhciError::InvalidContext)?;
        if in_dci == out_dci {
            return Err(XhciError::InvalidContext);
        }
        clear_dma(&mut self.input_context);
        unsafe {
            let flags = 1 | (1 << in_dci) | (1 << out_dci);
            write_volatile(self.input_context.as_mut_ptr().add(4).cast::<u32>(), flags);
            let output_slot = self.device_context.as_ptr();
            let input_slot = self.input_context.as_mut_ptr().add(self.context_size);
            copy_volatile(output_slot, input_slot, self.context_size);
            let slot_dword0 = input_slot.cast::<u32>();
            let slot_context = read_volatile(slot_dword0);
            let highest_dci = in_dci.max(out_dci) as u32;
            write_volatile(
                slot_dword0,
                (slot_context & !(0x1f << 27)) | (highest_dci << 27),
            );
            write_endpoint_context(
                &mut self.input_context,
                self.context_size,
                in_dci,
                6,
                endpoints.bulk_in_max_packet,
                &self.bulk_in_ring,
            );
            write_endpoint_context(
                &mut self.input_context,
                self.context_size,
                out_dci,
                2,
                endpoints.bulk_out_max_packet,
                &self.bulk_out_ring,
            );
        }
        self.input_context.sync_for_device();
        self.bulk_in_ring.sync_for_device();
        self.bulk_out_ring.sync_for_device();
        self.command(
            12,
            self.input_context.physical_address(),
            0,
            u32::from(self.slot_id) << 24,
        )?;
        Ok(())
    }

    fn get_descriptor(
        &mut self,
        descriptor_type: u8,
        index: u8,
        output: &mut [u8],
    ) -> Result<(), XhciError> {
        if output.is_empty() || output.len() > MAX_USB_TRANSFER_BYTES {
            return Err(XhciError::Device(DeviceError::InvalidBuffer));
        }
        let setup = [
            0x80,
            6,
            index,
            descriptor_type,
            0,
            0,
            output.len() as u8,
            (output.len() >> 8) as u8,
        ];
        self.control_transfer(setup, Some(output), true)
    }

    fn set_configuration(&mut self, configuration: u8) -> Result<(), XhciError> {
        let setup = [0, 9, configuration, 0, 0, 0, 0, 0];
        self.control_transfer(setup, None, false)
    }

    fn set_interface(&mut self, interface: u8, alternate: u8) -> Result<(), XhciError> {
        let setup = [1, 11, alternate, 0, interface, 0, 0, 0];
        self.control_transfer(setup, None, false)
    }

    fn control_transfer(
        &mut self,
        setup: [u8; 8],
        data: Option<&mut [u8]>,
        direction_in: bool,
    ) -> Result<(), XhciError> {
        let data_len = data.as_ref().map_or(0, |slice| slice.len());
        if data_len > MAX_USB_TRANSFER_BYTES {
            return Err(XhciError::Device(DeviceError::InvalidBuffer));
        }
        if let Some(output) = data.as_ref().filter(|_| !direction_in) {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    output.as_ptr(),
                    self.ep0_data.as_mut_ptr(),
                    data_len,
                )
            };
        }
        let setup_value = u64::from_le_bytes(setup);
        let setup_trt = if data_len == 0 {
            0
        } else if direction_in {
            3
        } else {
            2
        };
        let (setup_ptr, setup_cycle) = self.ep0_cursor.advance(&self.ep0_ring);
        let setup_index = ((setup_ptr - self.ep0_ring.physical_address()) / 16) as usize;
        write_trb(
            &self.ep0_ring,
            setup_index,
            setup_value,
            8,
            (2 << 10) | (1 << 4) | (1 << 6) | (setup_trt << 16) | setup_cycle,
        );
        if data_len != 0 {
            let (data_ptr, data_cycle) = self.ep0_cursor.advance(&self.ep0_ring);
            let data_index = ((data_ptr - self.ep0_ring.physical_address()) / 16) as usize;
            write_trb(
                &self.ep0_ring,
                data_index,
                self.ep0_data.physical_address(),
                data_len as u32,
                (3 << 10) | (1 << 4) | (u32::from(direction_in) << 16) | data_cycle,
            );
        }
        let (status_ptr, status_cycle) = self.ep0_cursor.advance(&self.ep0_ring);
        let status_index = ((status_ptr - self.ep0_ring.physical_address()) / 16) as usize;
        let status_direction = if data_len == 0 {
            1
        } else {
            !direction_in as u32
        };
        write_trb(
            &self.ep0_ring,
            status_index,
            0,
            0,
            (4 << 10) | (1 << 5) | (status_direction << 16) | status_cycle,
        );
        self.ep0_ring.sync_for_device();
        self.ep0_data.sync_for_device();
        self.ring_doorbell(self.slot_id, 1);
        self.wait_transfer(1)?;
        if let Some(output) = data {
            self.ep0_data.sync_for_cpu();
            unsafe {
                core::ptr::copy_nonoverlapping(
                    self.ep0_data.as_ptr(),
                    output.as_mut_ptr(),
                    data_len,
                )
            };
        }
        Ok(())
    }

    fn bulk_in(&mut self, endpoint_address: u8, output: &mut [u8]) -> Result<(), XhciError> {
        if output.is_empty() || output.len() > MAX_USB_TRANSFER_BYTES {
            return Err(XhciError::Device(DeviceError::InvalidBuffer));
        }
        self.bulk_transfer(true, endpoint_address, output.as_mut_ptr(), output.len())
    }

    fn bulk_out(&mut self, endpoint_address: u8, input: &[u8]) -> Result<(), XhciError> {
        if input.is_empty() || input.len() > MAX_USB_TRANSFER_BYTES {
            return Err(XhciError::Device(DeviceError::InvalidBuffer));
        }
        unsafe {
            core::ptr::copy_nonoverlapping(input.as_ptr(), self.bulk_data.as_mut_ptr(), input.len())
        };
        self.bulk_data.sync_for_device();
        self.bulk_transfer(false, endpoint_address, core::ptr::null_mut(), input.len())
    }

    fn bulk_transfer(
        &mut self,
        direction_in: bool,
        endpoint_address: u8,
        output: *mut u8,
        length: usize,
    ) -> Result<(), XhciError> {
        let dci = endpoint_dci(endpoint_address).map_err(|_| XhciError::InvalidContext)?;
        let (ring, cursor) = if direction_in {
            (
                &self.bulk_in_ring as *const DmaBuffer,
                &mut self.bulk_in_cursor as *mut RingCursor,
            )
        } else {
            (
                &self.bulk_out_ring as *const DmaBuffer,
                &mut self.bulk_out_cursor as *mut RingCursor,
            )
        };
        let ring = unsafe { &*ring };
        let cursor = unsafe { &mut *cursor };
        let (trb_address, cycle) = cursor.advance(ring);
        let trb_index = ((trb_address - ring.physical_address()) / 16) as usize;
        let data_address = if direction_in {
            self.bulk_data.physical_address()
        } else {
            self.bulk_data.physical_address()
        };
        write_trb(
            ring,
            trb_index,
            data_address,
            length as u32,
            (1 << 10) | (1 << 5) | (u32::from(direction_in) << 2) | cycle,
        );
        ring.sync_for_device();
        self.bulk_data.sync_for_device();
        self.ring_doorbell(self.slot_id, u32::from(dci));
        self.wait_transfer(dci)?;
        if direction_in {
            self.bulk_data.sync_for_cpu();
            unsafe { core::ptr::copy_nonoverlapping(self.bulk_data.as_ptr(), output, length) };
        }
        Ok(())
    }

    fn command(
        &mut self,
        trb_type: u32,
        parameter: u64,
        status: u32,
        control_flags: u32,
    ) -> Result<u8, XhciError> {
        let (trb_address, cycle) = self.command_cursor.advance(&self.command_ring);
        let index = ((trb_address - self.command_ring.physical_address()) / 16) as usize;
        write_trb(
            &self.command_ring,
            index,
            parameter,
            status,
            (trb_type << 10) | control_flags | cycle,
        );
        self.command_ring.sync_for_device();
        self.ring_doorbell(0, 0);
        let event = self.wait_event(33, Some(trb_address))?;
        let status = unsafe { read_volatile(event.add(8).cast::<u32>()) };
        let completion = (status >> 24) as u8;
        if completion != 1 {
            return Err(XhciError::CommandFailed(completion));
        }
        Ok((unsafe { read_volatile(event.add(12).cast::<u32>()) } >> 24) as u8)
    }

    fn wait_transfer(&mut self, endpoint_id: u8) -> Result<(), XhciError> {
        let event = match self.wait_event(32, None) {
            Ok(event) => event,
            Err(error) => {
                {
                    let endpoint = unsafe {
                        self.device_context
                            .as_ptr()
                            .add(usize::from(endpoint_id) * self.context_size)
                    };
                    let ring = if endpoint_id == 1 {
                        self.ep0_ring.as_ptr()
                    } else if endpoint_id == 3 {
                        self.bulk_in_ring.as_ptr()
                    } else {
                        self.bulk_out_ring.as_ptr()
                    };
                    kprintln!(
                        "xHCI: endpoint {} timeout PORTSC=0x{:08x} state={} context={:08x} dequeue=0x{:016x} ep0trbs={:08x}/{:08x}/{:08x}",
                        endpoint_id,
                        self.read_mmio(
                            self.operational + 0x400 + (usize::from(self.root_port) - 1) * 0x10
                        ),
                        unsafe { read_volatile(endpoint.cast::<u32>()) } & 0x7,
                        unsafe { read_volatile(endpoint.add(4).cast::<u32>()) },
                        unsafe { read_volatile(endpoint.add(8).cast::<u64>()) },
                        unsafe { read_volatile(ring.add(12).cast::<u32>()) },
                        unsafe { read_volatile(ring.add(28).cast::<u32>()) },
                        unsafe { read_volatile(ring.add(44).cast::<u32>()) }
                    );
                }
                return Err(error);
            }
        };
        let control = unsafe { read_volatile(event.add(12).cast::<u32>()) };
        if ((control >> 16) & 0x1f) as u8 != endpoint_id || (control >> 24) as u8 != self.slot_id {
            return Err(XhciError::TransferFailed(0xff));
        }
        let status = unsafe { read_volatile(event.add(8).cast::<u32>()) };
        let completion = (status >> 24) as u8;
        if completion != 1 || status & 0x00ff_ffff != 0 {
            self.failed_endpoint(endpoint_id);
            return Err(XhciError::TransferFailed(completion));
        }
        Ok(())
    }

    fn wait_event(
        &mut self,
        expected_type: u32,
        expected_parameter: Option<u64>,
    ) -> Result<*mut u8, XhciError> {
        let events_base = self.event_ring.as_mut_ptr();
        let interrupter = self.runtime + 0x20;
        for _ in 0..POLL_LIMIT {
            let event = unsafe { events_base.add(self.event_index * 16) };
            let control = unsafe { read_volatile(event.add(12).cast::<u32>()) };
            if control & 1 == self.event_cycle {
                let parameter = unsafe { read_volatile(event.cast::<u64>()) };
                let event_type = (control >> 10) & 0x3f;
                self.event_index += 1;
                if self.event_index == RING_TRBS {
                    self.event_index = 0;
                    self.event_cycle ^= 1;
                }
                let dequeue =
                    self.event_ring.physical_address() + (self.event_index * 16) as u64 | (1 << 3);
                self.write_mmio(interrupter + 0x18, dequeue as u32);
                self.write_mmio(interrupter + 0x1c, (dequeue >> 32) as u32);
                if event_type == expected_type
                    && expected_parameter.is_none_or(|expected| parameter == expected)
                {
                    return Ok(event);
                }
                kprintln!(
                    "xHCI: skipped event type={} parameter=0x{:x} control=0x{:08x}",
                    event_type,
                    parameter,
                    control
                );
                continue;
            }
            spin_loop();
        }
        if expected_type == 33 {
            kprintln!(
                "xHCI: event timeout type={} status=0x{:08x} event-index={} cycle={}",
                expected_type,
                self.read_op(4),
                self.event_index,
                self.event_cycle
            );
            Err(XhciError::CommandTimeout)
        } else {
            kprintln!(
                "xHCI: event timeout type={} status=0x{:08x} event-index={} cycle={}",
                expected_type,
                self.read_op(4),
                self.event_index,
                self.event_cycle
            );
            Err(XhciError::TransferTimeout)
        }
    }

    fn failed_endpoint(&mut self, endpoint_id: u8) {
        let _ = self.command(
            14,
            0,
            0,
            (u32::from(endpoint_id) << 16) | (u32::from(self.slot_id) << 24),
        );
    }

    fn device_connected(&self) -> bool {
        if self.root_port == 0 {
            return false;
        }
        let offset = self.operational + 0x400 + (usize::from(self.root_port) - 1) * 0x10;
        self.read_mmio(offset) & PORTSC_CONNECTED != 0
    }

    fn ring_doorbell(&self, target: u8, value: u32) {
        self.write_mmio(self.doorbells + usize::from(target) * 4, value);
    }

    fn read_op(&self, offset: usize) -> u32 {
        self.read_mmio(self.operational + offset)
    }

    fn write_op(&self, offset: usize, value: u32) {
        self.write_mmio(self.operational + offset, value)
    }

    fn read_mmio(&self, offset: usize) -> u32 {
        debug_assert!(offset + 4 <= self.mmio_length);
        unsafe { read_volatile(self.mmio.add(offset).cast::<u32>()) }
    }

    fn write_mmio(&self, offset: usize, value: u32) {
        debug_assert!(offset + 4 <= self.mmio_length);
        unsafe { write_volatile(self.mmio.add(offset).cast::<u32>(), value) }
    }

    fn write_dma_u64_slot(&mut self, slot: u8, value: u64) {
        write_dma_u64(&mut self.dcbaa, usize::from(slot) * 8, value);
        self.dcbaa.sync_for_device();
    }
}

fn endpoint_dci(address: u8) -> Result<u8, DeviceError> {
    let endpoint = address & 0x0f;
    if endpoint == 0 {
        return Err(DeviceError::InvalidBuffer);
    }
    Ok(endpoint * 2 + u8::from(address & 0x80 != 0))
}

fn write_endpoint_context(
    input_context: &mut DmaBuffer,
    context_size: usize,
    dci: u8,
    endpoint_type: u32,
    max_packet: u16,
    ring: &DmaBuffer,
) {
    let context = unsafe {
        input_context
            .as_mut_ptr()
            .add((usize::from(dci) + 1) * context_size)
    };
    unsafe {
        write_volatile(
            context.add(4).cast::<u32>(),
            (3 << 1) | (endpoint_type << 3) | (u32::from(max_packet) << 16),
        );
        write_volatile(context.add(8).cast::<u64>(), ring.physical_address() | 1);
        write_volatile(context.add(16).cast::<u32>(), 1024);
    }
}

fn write_trb(ring: &DmaBuffer, index: usize, parameter: u64, status: u32, control: u32) {
    let pointer = unsafe { ring.as_ptr().cast_mut().add(index * 16) };
    unsafe {
        write_volatile(pointer.cast::<u64>(), parameter);
        write_volatile(pointer.add(8).cast::<u32>(), status);
        write_volatile(pointer.add(12).cast::<u32>(), control);
    }
}

fn clear_dma(buffer: &mut DmaBuffer) {
    unsafe { core::ptr::write_bytes(buffer.as_mut_ptr(), 0, buffer.allocated_len()) };
}

unsafe fn copy_volatile(source: *const u8, destination: *mut u8, length: usize) {
    for offset in (0..length).step_by(4) {
        let value = unsafe { read_volatile(source.add(offset).cast::<u32>()) };
        unsafe { write_volatile(destination.add(offset).cast::<u32>(), value) };
    }
}

fn read_mmio_u8(base: *mut u8, offset: usize) -> u8 {
    unsafe { read_volatile(base.add(offset)) }
}

fn read_mmio_u32(base: *mut u8, offset: usize) -> u32 {
    unsafe { read_volatile(base.add(offset).cast::<u32>()) }
}

fn write_dma_u16(buffer: &mut DmaBuffer, offset: usize, value: u16) {
    unsafe { write_volatile(buffer.as_mut_ptr().add(offset).cast::<u16>(), value) };
}

fn write_dma_u64(buffer: &mut DmaBuffer, offset: usize, value: u64) {
    unsafe { write_volatile(buffer.as_mut_ptr().add(offset).cast::<u64>(), value) };
}
