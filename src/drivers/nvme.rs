use core::{
    hint::spin_loop,
    sync::atomic::{fence, Ordering},
};

use nepos_kernel::{
    devices::{BlockDevice, DeviceError, StorageInfo},
    hal::{HalError, MmioWindow},
    pci::{self, ConfigAccess, PciDevice, PciError},
    storage::{
        build_nvme_prps, namespace_geometry, nvme_read_u32, poll_nvme_completion,
        validate_nvme_bar, validate_nvme_queue_state, validate_nvme_transfer, NvmeCapabilities,
        NvmeCommand, NvmeCompletion, NvmePollError, NvmeProtocolError, NvmeQueueState,
        NVME_DMA_ADDRESS_LIMIT, NVME_DOORBELL_BASE, NVME_PAGE_SIZE, NVME_QUEUE_DEPTH,
    },
};

use crate::{
    arch::x86_64::paging,
    kprintln,
    memory::dma::{DmaBuffer, DmaError},
};

const CAP: usize = 0x0000;
const VS: usize = 0x0008;
const CC: usize = 0x0014;
const CSTS: usize = 0x001c;
const INTMS: usize = 0x000c;
const AQA: usize = 0x0024;
const ASQ: usize = 0x0028;
const ACQ: usize = 0x0030;
const PAGE_SIZE: usize = NVME_PAGE_SIZE;
const QUEUE_DEPTH: u16 = NVME_QUEUE_DEPTH;
const QUEUE_BYTES: usize = PAGE_SIZE;
const MAX_TRANSFER_BYTES: usize = 64 * 1024;
const READY_POLL_LIMIT: usize = 2_000_000;
const COMMAND_POLL_LIMIT: usize = 2_000_000;
const NAMESPACE_ID: u32 = 1;
const DMA_ADDRESS_LIMIT: u64 = NVME_DMA_ADDRESS_LIMIT;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NvmeError {
    UnsupportedDevice,
    InvalidBar,
    InvalidCapabilities,
    UnsupportedCommandSet,
    UnsupportedPageSize,
    UnsupportedNamespace,
    InvalidNamespace,
    InvalidDma,
    ControllerFatal,
    ControllerReadyTimeout,
    CommandTimeout,
    QueueFull,
    InvalidCompletion,
    CompletionStatus(u16),
    InvalidRequest,
    Pci(PciError),
    Mmio(HalError),
    Paging(paging::MapError),
    Dma(DmaError),
}

impl From<PciError> for NvmeError {
    fn from(error: PciError) -> Self {
        Self::Pci(error)
    }
}

impl From<HalError> for NvmeError {
    fn from(error: HalError) -> Self {
        Self::Mmio(error)
    }
}

impl From<DmaError> for NvmeError {
    fn from(error: DmaError) -> Self {
        Self::Dma(error)
    }
}
impl From<NvmeProtocolError> for NvmeError {
    fn from(error: NvmeProtocolError) -> Self {
        match error {
            NvmeProtocolError::InvalidBar => Self::InvalidBar,
            NvmeProtocolError::InvalidCapabilities => Self::InvalidCapabilities,
            NvmeProtocolError::UnsupportedCommandSet => Self::UnsupportedCommandSet,
            NvmeProtocolError::UnsupportedPageSize => Self::UnsupportedPageSize,
            NvmeProtocolError::InvalidRequest => Self::InvalidRequest,
            NvmeProtocolError::InvalidDma => Self::InvalidDma,
            NvmeProtocolError::InvalidNamespace => Self::InvalidNamespace,
            NvmeProtocolError::UnsupportedNamespace => Self::UnsupportedNamespace,
            NvmeProtocolError::InvalidCompletion => Self::InvalidCompletion,
            NvmeProtocolError::CompletionStatus(status) => Self::CompletionStatus(status),
            NvmeProtocolError::QueueFull => Self::QueueFull,
        }
    }
}

pub struct NvmeBlockDevice {
    registers: MmioWindow,
    admin_submission: DmaBuffer,
    admin_completion: DmaBuffer,
    identify_buffer: DmaBuffer,
    io_submission: DmaBuffer,
    io_completion: DmaBuffer,
    data_buffer: DmaBuffer,
    prp_list: DmaBuffer,
    admin_queue: NvmeQueueState,
    io_queue: NvmeQueueState,
    admin_submission_doorbell: usize,
    admin_completion_doorbell: usize,
    io_submission_doorbell: usize,
    io_completion_doorbell: usize,
    namespace_blocks: u64,
    block_size: u32,
    max_transfer_bytes: usize,
    serial: [u8; 20],
    model: [u8; 40],
    failed: bool,
    controller_enabled: bool,
}

impl NvmeBlockDevice {
    pub fn initialize<A: ConfigAccess>(
        access: &mut A,
        device: &PciDevice,
    ) -> Result<Self, NvmeError> {
        if device.vendor_id == 0
            || device.vendor_id == u16::MAX
            || device.device_id == 0
            || device.device_id == u16::MAX
            || device.class_code != 0x01
            || device.subclass != 0x08
            || device.programming_interface != 0x02
            || device.header_type & 0x7f != 0
        {
            return Err(NvmeError::UnsupportedDevice);
        }
        let sized_bar = pci::probe_bar_size(access, device, 0)?.ok_or(NvmeError::InvalidBar)?;
        let map_length = validate_nvme_bar(sized_bar)?;
        let command = access.read_u32(device.address, 0x04)? as u16;
        access.write_command(device.address, command | 0x6 | (1 << 10))?;
        let mapped = paging::map_mmio(sized_bar.bar.base, map_length).map_err(NvmeError::Paging)?;
        // SAFETY: BAR0 has been sized and validated as non-prefetchable MMIO before mapping.
        let registers = unsafe { MmioWindow::from_mapped(mapped, map_length) }?;
        let capabilities = NvmeCapabilities::parse(registers.read_u64(CAP)?)?;
        let required_length = capabilities.register_length()?;
        if required_length > map_length || required_length as u64 > sized_bar.size {
            return Err(NvmeError::InvalidBar);
        }
        let version = registers.read_u32(VS)?;
        if version >> 16 == 0 || version == u32::MAX {
            return Err(NvmeError::InvalidCapabilities);
        }
        let doorbell_stride = capabilities.doorbell_stride;
        let mut controller = Self {
            registers,
            admin_submission: DmaBuffer::allocate(QUEUE_BYTES, PAGE_SIZE, DMA_ADDRESS_LIMIT)?,
            admin_completion: DmaBuffer::allocate(QUEUE_BYTES, PAGE_SIZE, DMA_ADDRESS_LIMIT)?,
            identify_buffer: DmaBuffer::allocate(PAGE_SIZE, PAGE_SIZE, DMA_ADDRESS_LIMIT)?,
            io_submission: DmaBuffer::allocate(QUEUE_BYTES, PAGE_SIZE, DMA_ADDRESS_LIMIT)?,
            io_completion: DmaBuffer::allocate(QUEUE_BYTES, PAGE_SIZE, DMA_ADDRESS_LIMIT)?,
            data_buffer: DmaBuffer::allocate(MAX_TRANSFER_BYTES, PAGE_SIZE, DMA_ADDRESS_LIMIT)?,
            prp_list: DmaBuffer::allocate(PAGE_SIZE, PAGE_SIZE, DMA_ADDRESS_LIMIT)?,
            admin_queue: NvmeQueueState::new(),
            io_queue: NvmeQueueState::new(),
            admin_submission_doorbell: NVME_DOORBELL_BASE,
            admin_completion_doorbell: NVME_DOORBELL_BASE + doorbell_stride,
            io_submission_doorbell: NVME_DOORBELL_BASE + 2 * doorbell_stride,
            io_completion_doorbell: NVME_DOORBELL_BASE + 3 * doorbell_stride,
            namespace_blocks: 0,
            block_size: 0,
            max_transfer_bytes: MAX_TRANSFER_BYTES,
            serial: [b' '; 20],
            model: [b' '; 40],
            failed: false,
            controller_enabled: false,
        };
        if let Err(error) = controller.initialize_controller() {
            if !controller.shutdown_controller() {
                core::mem::forget(controller);
            }
            return Err(error);
        }
        Ok(controller)
    }

    pub fn identity(&self) -> (&str, &str) {
        let serial = trim_ascii(&self.serial);
        let model = trim_ascii(&self.model);
        (
            core::str::from_utf8(serial).unwrap_or(""),
            core::str::from_utf8(model).unwrap_or(""),
        )
    }

    pub const fn namespace_id(&self) -> u32 {
        NAMESPACE_ID
    }

    fn initialize_controller(&mut self) -> Result<(), NvmeError> {
        let capabilities = NvmeCapabilities::parse(self.registers.read_u64(CAP)?)?;
        let control = self.registers.read_u32(CC)?;
        if control & 1 != 0 {
            self.registers.write_u32(CC, control & !1)?;
            self.wait_ready(false)?;
        }
        if self.registers.read_u32(CSTS)? & 1 != 0 {
            return Err(NvmeError::ControllerReadyTimeout);
        }
        if self.registers.read_u32(CSTS)? & (1 << 1) != 0 {
            return Err(NvmeError::ControllerFatal);
        }
        self.registers.write_u32(INTMS, u32::MAX)?;
        self.admin_submission.sync_for_device();
        self.admin_completion.sync_for_device();
        let queue_size = u32::from(QUEUE_DEPTH - 1);
        self.registers
            .write_u32(AQA, queue_size | (queue_size << 16))?;
        self.registers
            .write_u64(ASQ, self.admin_submission.physical_address())?;
        self.registers
            .write_u64(ACQ, self.admin_completion.physical_address())?;
        let enable = 1 | (6 << 16) | (4 << 20);
        self.registers.write_u32(CC, enable)?;
        self.controller_enabled = true;
        self.wait_ready(true)?;

        let mut identify_controller = NvmeCommand::new(0x06, 0, 0);
        identify_controller.set_prps(self.identify_buffer.physical_address(), 0);
        identify_controller.set_dword(10, 1)?;
        self.submit_admin(identify_controller)?;
        self.identify_buffer.sync_for_cpu();
        // SAFETY: Identify Controller completion guarantees that the 4 KiB DMA output is ready.
        let controller_data =
            unsafe { core::slice::from_raw_parts(self.identify_buffer.as_ptr(), PAGE_SIZE) };
        let namespace_count =
            nvme_read_u32(controller_data, 516).ok_or(NvmeError::InvalidCapabilities)?;
        if namespace_count < NAMESPACE_ID {
            return Err(NvmeError::UnsupportedNamespace);
        }
        self.serial.copy_from_slice(&controller_data[4..24]);
        self.model.copy_from_slice(&controller_data[24..64]);
        let mdts = controller_data[77];
        if mdts != 0 {
            let transfer_limit = 1usize
                .checked_shl(12 + u32::from(mdts))
                .unwrap_or(usize::MAX);
            self.max_transfer_bytes = transfer_limit.min(MAX_TRANSFER_BYTES);
        }

        // Identify Namespace uses NSID 1 and returns a fixed 4 KiB structure.
        unsafe { core::ptr::write_bytes(self.identify_buffer.as_mut_ptr(), 0, PAGE_SIZE) };
        let mut identify_namespace = NvmeCommand::new(0x06, 0, NAMESPACE_ID);
        identify_namespace.set_prps(self.identify_buffer.physical_address(), 0);
        identify_namespace.set_dword(10, 0)?;
        self.submit_admin(identify_namespace)?;
        self.identify_buffer.sync_for_cpu();
        // SAFETY: The command completed before the namespace structure is read.
        let identify = unsafe { &*(self.identify_buffer.as_ptr() as *const [u8; PAGE_SIZE]) };
        (self.namespace_blocks, self.block_size) = namespace_geometry(identify)?;

        self.io_submission.sync_for_device();
        self.io_completion.sync_for_device();
        let mut create_completion = NvmeCommand::new(0x05, 0, 0);
        create_completion.set_prps(self.io_completion.physical_address(), 0);
        create_completion.set_dword(10, 1 | (queue_size << 16))?;
        create_completion.set_dword(11, 1)?;
        self.submit_admin(create_completion)?;

        let mut create_submission = NvmeCommand::new(0x01, 0, 0);
        create_submission.set_prps(self.io_submission.physical_address(), 0);
        create_submission.set_dword(10, 1 | (queue_size << 16))?;
        create_submission.set_dword(11, 1 | (1 << 16))?;
        self.submit_admin(create_submission)?;

        kprintln!(
            "NVMe: controller version={:#x}, doorbell-stride={}, namespace={} blocks x {} bytes",
            self.registers.read_u32(VS)?,
            capabilities.doorbell_stride,
            self.namespace_blocks,
            self.block_size
        );
        Ok(())
    }

    fn wait_ready(&mut self, ready: bool) -> Result<(), NvmeError> {
        for _ in 0..READY_POLL_LIMIT {
            let status = self.registers.read_u32(CSTS)?;
            if status & (1 << 1) != 0 {
                return Err(NvmeError::ControllerFatal);
            }
            if (status & 1 != 0) == ready {
                return Ok(());
            }
            spin_loop();
        }
        Err(NvmeError::ControllerReadyTimeout)
    }

    fn shutdown_controller(&mut self) -> bool {
        let Ok(control) = self.registers.read_u32(CC) else {
            return false;
        };
        if self.registers.write_u32(CC, control & !1).is_err() {
            return false;
        }
        for _ in 0..READY_POLL_LIMIT {
            let Ok(status) = self.registers.read_u32(CSTS) else {
                return false;
            };
            if status & 1 == 0 {
                self.controller_enabled = false;
                return true;
            }
            spin_loop();
        }
        false
    }

    fn submit_admin(&mut self, command: NvmeCommand) -> Result<u32, NvmeError> {
        if self.failed {
            return Err(NvmeError::ControllerFatal);
        }
        let mut command = command;
        let command_id = self.admin_queue.allocate_cid();
        command.words[0] = (command.words[0] & 0x0000_ffff) | (u32::from(command_id) << 16);
        let result = submit_command(
            &mut self.registers,
            &mut self.admin_queue,
            &mut self.admin_submission,
            &mut self.admin_completion,
            self.admin_submission_doorbell,
            self.admin_completion_doorbell,
            0,
            command,
        );
        if let Err(error) = result {
            kprintln!("NVMe: admin command failed: {:?}", error);
            self.failed = true;
            return Err(error);
        }
        result
    }

    fn submit_io(&mut self, command: NvmeCommand) -> Result<u32, NvmeError> {
        if self.failed || !self.controller_enabled {
            return Err(NvmeError::ControllerFatal);
        }
        let result = submit_command(
            &mut self.registers,
            &mut self.io_queue,
            &mut self.io_submission,
            &mut self.io_completion,
            self.io_submission_doorbell,
            self.io_completion_doorbell,
            1,
            command,
        );
        if let Err(error) = result {
            kprintln!("NVMe: I/O command failed: {:?}", error);
            self.failed = true;
            return Err(error);
        }
        result
    }

    fn issue_data_command(
        &mut self,
        write: bool,
        lba: u64,
        length: usize,
    ) -> Result<(), DeviceError> {
        if self.failed {
            return Err(DeviceError::NotInitialized);
        }
        if length > self.max_transfer_bytes {
            return Err(DeviceError::InvalidBuffer);
        }
        let blocks = validate_nvme_transfer(lba, length, self.block_size, self.namespace_blocks)?;
        if !write {
            // SAFETY: Clearing the used bounce range avoids stale bytes if a device misbehaves.
            unsafe { core::ptr::write_bytes(self.data_buffer.as_mut_ptr(), 0, length) };
        }
        let mut prp_entries = [0u64; 16];
        let mapping = build_nvme_prps(
            self.data_buffer.physical_address(),
            length,
            &mut prp_entries,
        )
        .map_err(|_| DeviceError::InvalidBuffer)?;
        if mapping.uses_list {
            let page_count = length.div_ceil(PAGE_SIZE);
            unsafe {
                let list = self.prp_list.as_mut_ptr().cast::<u64>();
                for (index, entry) in prp_entries[..page_count - 1].iter().enumerate() {
                    core::ptr::write_volatile(list.add(index), *entry);
                }
            }
            self.prp_list.sync_for_device();
        }
        self.data_buffer.sync_for_device();
        let opcode = if write { 0x01 } else { 0x02 };
        let cid = self.io_queue.allocate_cid();
        let mut command = NvmeCommand::new(opcode, cid, NAMESPACE_ID);
        let prp2 = if mapping.uses_list {
            self.prp_list.physical_address()
        } else {
            mapping.prp2
        };
        command.set_prps(mapping.prp1, prp2);
        command
            .set_dword(10, lba as u32)
            .map_err(|_| DeviceError::InvalidBuffer)?;
        command
            .set_dword(11, (lba >> 32) as u32)
            .map_err(|_| DeviceError::InvalidBuffer)?;
        command
            .set_dword(12, blocks - 1)
            .map_err(|_| DeviceError::InvalidBuffer)?;
        self.submit_io(command).map_err(map_error)?;
        self.data_buffer.sync_for_cpu();
        Ok(())
    }

    fn read_chunk(&mut self, lba: u64, output: &mut [u8]) -> Result<(), DeviceError> {
        self.issue_data_command(false, lba, output.len())?;
        // SAFETY: Completion succeeded and the DMA bounce buffer contains the requested bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(
                self.data_buffer.as_ptr(),
                output.as_mut_ptr(),
                output.len(),
            )
        };
        Ok(())
    }

    fn write_chunk(&mut self, lba: u64, input: &[u8]) -> Result<(), DeviceError> {
        // SAFETY: The bounce buffer is large enough and no command is currently in flight.
        unsafe {
            core::ptr::copy_nonoverlapping(
                input.as_ptr(),
                self.data_buffer.as_mut_ptr(),
                input.len(),
            )
        };
        self.issue_data_command(true, lba, input.len())
    }

    fn flush_namespace(&mut self) -> Result<(), DeviceError> {
        if self.failed {
            return Err(DeviceError::NotInitialized);
        }
        let cid = self.io_queue.allocate_cid();
        let command = NvmeCommand::new(0x00, cid, NAMESPACE_ID);
        self.submit_io(command).map(|_| ()).map_err(map_error)
    }
}

fn submit_command(
    registers: &mut MmioWindow,
    queue: &mut NvmeQueueState,
    submission: &mut DmaBuffer,
    completion: &mut DmaBuffer,
    submission_doorbell: usize,
    completion_doorbell: usize,
    queue_id: u16,
    command: NvmeCommand,
) -> Result<u32, NvmeError> {
    validate_nvme_queue_state(queue.depth, queue.submission_head, queue.submission_tail)?;
    let expected_phase = queue.completion_phase;
    let command_id = command.cid();
    let command_pointer = unsafe {
        submission
            .as_mut_ptr()
            .add(queue.submission_tail as usize * 64)
            .cast::<u32>()
    };
    for (index, word) in command.words.iter().enumerate() {
        // SAFETY: The selected queue entry is 64 bytes inside the allocated submission queue.
        unsafe { core::ptr::write_volatile(command_pointer.add(index), *word) };
    }
    submission.sync_for_device();
    queue.submission_tail = (queue.submission_tail + 1) % queue.depth;
    fence(Ordering::Release);
    registers.write_u32(submission_doorbell, u32::from(queue.submission_tail))?;

    let decoded = poll_nvme_completion(COMMAND_POLL_LIMIT, || {
        let entry = unsafe {
            completion
                .as_ptr()
                .add(queue.completion_head as usize * 16)
                .cast::<u32>()
        };
        // Read the phase-bearing status word first; the acquire fence orders the remaining fields.
        let status = unsafe { core::ptr::read_volatile(entry.add(3)) >> 16 } as u16;
        if status & 1 == u16::from(expected_phase) {
            fence(Ordering::Acquire);
            // SAFETY: The phase bit indicates that hardware completed this 16-byte queue entry.
            let words = unsafe {
                [
                    core::ptr::read_volatile(entry),
                    core::ptr::read_volatile(entry.add(1)),
                    core::ptr::read_volatile(entry.add(2)),
                    core::ptr::read_volatile(entry.add(3)),
                ]
            };
            Ok(Some(NvmeCompletion::parse(words)))
        } else if registers.read_u32(CSTS)? & (1 << 1) != 0 {
            Err(NvmeError::ControllerFatal)
        } else {
            Ok(None)
        }
    })
    .map_err(|error| match error {
        NvmePollError::Timeout => NvmeError::CommandTimeout,
        NvmePollError::Operation(error) => error,
    })?;
    queue.advance_completion();
    registers.write_u32(completion_doorbell, u32::from(queue.completion_head))?;
    decoded.validate(expected_phase, queue_id, command_id, queue.depth)?;
    queue.submission_head = decoded.submission_head;
    Ok(decoded.result)
}

fn trim_ascii(value: &[u8]) -> &[u8] {
    let start = value
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(value.len());
    let end = value
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map_or(start, |index| index + 1);
    &value[start..end]
}

fn map_error(error: NvmeError) -> DeviceError {
    match error {
        NvmeError::CommandTimeout | NvmeError::ControllerReadyTimeout => DeviceError::Timeout,
        NvmeError::InvalidRequest | NvmeError::InvalidDma => DeviceError::InvalidBuffer,
        NvmeError::InvalidNamespace => DeviceError::NotInitialized,
        _ => DeviceError::IoFailure,
    }
}

impl BlockDevice for NvmeBlockDevice {
    fn identify(&mut self) -> Result<StorageInfo, DeviceError> {
        if self.failed || self.namespace_blocks == 0 || self.block_size == 0 {
            return Err(DeviceError::NotInitialized);
        }
        Ok(StorageInfo {
            block_size: self.block_size,
            block_count: self.namespace_blocks,
            removable: false,
        })
    }

    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError> {
        validate_nvme_transfer(lba, buffer.len(), self.block_size, self.namespace_blocks)?;
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(self.max_transfer_bytes);
            let current_lba = lba
                .checked_add((completed / self.block_size as usize) as u64)
                .ok_or(DeviceError::OutOfRange)?;
            self.read_chunk(current_lba, &mut buffer[completed..completed + length])?;
            completed += length;
        }
        Ok(())
    }

    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError> {
        validate_nvme_transfer(lba, buffer.len(), self.block_size, self.namespace_blocks)?;
        let mut completed = 0usize;
        while completed < buffer.len() {
            let length = (buffer.len() - completed).min(self.max_transfer_bytes);
            let current_lba = lba
                .checked_add((completed / self.block_size as usize) as u64)
                .ok_or(DeviceError::OutOfRange)?;
            self.write_chunk(current_lba, &buffer[completed..completed + length])?;
            completed += length;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        self.flush_namespace()
    }
}
