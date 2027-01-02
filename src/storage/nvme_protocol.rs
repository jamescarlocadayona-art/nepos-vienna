use crate::{
    devices::DeviceError,
    pci::{PciBarKind, SizedPciBar},
};

pub const NVME_PAGE_SIZE: usize = 4096;
pub const NVME_QUEUE_DEPTH: u16 = 16;
pub const NVME_DOORBELL_BASE: usize = 0x1000;
pub const NVME_DMA_ADDRESS_LIMIT: u64 = 1 << 52;
const MAX_BAR_MAPPING: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NvmeProtocolError {
    InvalidBar,
    InvalidCapabilities,
    UnsupportedCommandSet,
    UnsupportedPageSize,
    InvalidRequest,
    InvalidDma,
    InvalidNamespace,
    UnsupportedNamespace,
    InvalidCompletion,
    CompletionStatus(u16),
    QueueFull,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NvmePollError<E> {
    Timeout,
    Operation(E),
}

pub fn poll_nvme_completion<T, E>(
    poll_limit: usize,
    mut poll: impl FnMut() -> Result<Option<T>, E>,
) -> Result<T, NvmePollError<E>> {
    for _ in 0..poll_limit {
        match poll().map_err(NvmePollError::Operation)? {
            Some(completion) => return Ok(completion),
            None => core::hint::spin_loop(),
        }
    }
    Err(NvmePollError::Timeout)
}

pub fn validate_nvme_queue_state(
    depth: u16,
    submission_head: u16,
    submission_tail: u16,
) -> Result<(), NvmeProtocolError> {
    if depth < 2 || submission_head >= depth || submission_tail >= depth {
        return Err(NvmeProtocolError::QueueFull);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvmeCapabilities {
    pub max_queue_entries: u16,
    pub doorbell_stride: usize,
    pub nvm_command_set: bool,
    pub min_page_size: u8,
    pub max_page_size: u8,
}

impl NvmeCapabilities {
    pub fn parse(value: u64) -> Result<Self, NvmeProtocolError> {
        let dstrd = ((value >> 32) & 0xf) as u32;
        let doorbell_stride = 4usize
            .checked_shl(dstrd)
            .ok_or(NvmeProtocolError::InvalidCapabilities)?;
        let capabilities = Self {
            max_queue_entries: value as u16,
            doorbell_stride,
            nvm_command_set: value & (1 << 37) != 0,
            min_page_size: ((value >> 48) & 0xf) as u8,
            max_page_size: ((value >> 52) & 0xf) as u8,
        };
        if capabilities.max_queue_entries < NVME_QUEUE_DEPTH - 1
            || capabilities.doorbell_stride == 0
            || !capabilities.nvm_command_set
        {
            return Err(if capabilities.nvm_command_set {
                NvmeProtocolError::InvalidCapabilities
            } else {
                NvmeProtocolError::UnsupportedCommandSet
            });
        }
        if capabilities.min_page_size != 0
            || capabilities.max_page_size < capabilities.min_page_size
        {
            return Err(NvmeProtocolError::UnsupportedPageSize);
        }
        Ok(capabilities)
    }

    pub fn register_length(self) -> Result<usize, NvmeProtocolError> {
        NVME_DOORBELL_BASE
            .checked_add(
                self.doorbell_stride
                    .checked_mul(3)
                    .ok_or(NvmeProtocolError::InvalidCapabilities)?,
            )
            .and_then(|length| length.checked_add(4))
            .ok_or(NvmeProtocolError::InvalidCapabilities)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvmeCommand {
    pub words: [u32; 16],
}

impl NvmeCommand {
    pub const fn new(opcode: u8, cid: u16, nsid: u32) -> Self {
        let mut words = [0; 16];
        words[0] = opcode as u32 | ((cid as u32) << 16);
        words[1] = nsid;
        Self { words }
    }

    pub fn set_prps(&mut self, prp1: u64, prp2: u64) {
        self.words[6] = prp1 as u32;
        self.words[7] = (prp1 >> 32) as u32;
        self.words[8] = prp2 as u32;
        self.words[9] = (prp2 >> 32) as u32;
    }

    pub fn set_dword(&mut self, index: usize, value: u32) -> Result<(), NvmeProtocolError> {
        let Some(word) = self.words.get_mut(index) else {
            return Err(NvmeProtocolError::InvalidRequest);
        };
        *word = value;
        Ok(())
    }

    pub const fn cid(self) -> u16 {
        (self.words[0] >> 16) as u16
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvmeQueueState {
    pub depth: u16,
    pub submission_tail: u16,
    pub submission_head: u16,
    pub completion_head: u16,
    pub completion_phase: bool,
    next_cid: u16,
}

impl NvmeQueueState {
    pub const fn new() -> Self {
        Self {
            depth: NVME_QUEUE_DEPTH,
            submission_tail: 0,
            submission_head: 0,
            completion_head: 0,
            completion_phase: true,
            next_cid: 1,
        }
    }

    pub fn allocate_cid(&mut self) -> u16 {
        let cid = self.next_cid;
        self.next_cid = self.next_cid.wrapping_add(1);
        cid
    }

    pub fn advance_completion(&mut self) {
        self.completion_head += 1;
        if self.completion_head == self.depth {
            self.completion_head = 0;
            self.completion_phase = !self.completion_phase;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvmeCompletion {
    pub result: u32,
    pub submission_head: u16,
    pub submission_queue: u16,
    pub command_id: u16,
    pub status: u16,
}

impl NvmeCompletion {
    pub fn parse(words: [u32; 4]) -> Self {
        Self {
            result: words[0],
            submission_head: words[2] as u16,
            submission_queue: (words[2] >> 16) as u16,
            command_id: words[3] as u16,
            status: (words[3] >> 16) as u16,
        }
    }

    pub fn validate(
        self,
        expected_phase: bool,
        expected_queue: u16,
        expected_cid: u16,
        queue_depth: u16,
    ) -> Result<(), NvmeProtocolError> {
        if self.status & 1 != u16::from(expected_phase)
            || self.submission_queue != expected_queue
            || self.command_id != expected_cid
            || self.submission_head >= queue_depth
        {
            return Err(NvmeProtocolError::InvalidCompletion);
        }
        let status = self.status >> 1;
        if status != 0 {
            return Err(NvmeProtocolError::CompletionStatus(status));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvmePrpMapping {
    pub prp1: u64,
    pub prp2: u64,
    pub uses_list: bool,
}

pub fn build_nvme_prps(
    physical_address: u64,
    length: usize,
    list: &mut [u64],
) -> Result<NvmePrpMapping, NvmeProtocolError> {
    if length == 0
        || physical_address % NVME_PAGE_SIZE as u64 != 0
        || physical_address
            .checked_add(length as u64)
            .is_none_or(|end| end > NVME_DMA_ADDRESS_LIMIT)
    {
        return Err(NvmeProtocolError::InvalidDma);
    }
    let pages = length.div_ceil(NVME_PAGE_SIZE);
    if pages == 1 {
        return Ok(NvmePrpMapping {
            prp1: physical_address,
            prp2: 0,
            uses_list: false,
        });
    }
    if pages == 2 {
        return Ok(NvmePrpMapping {
            prp1: physical_address,
            prp2: physical_address + NVME_PAGE_SIZE as u64,
            uses_list: false,
        });
    }
    let list_length = pages - 1;
    if list.len() < list_length {
        return Err(NvmeProtocolError::InvalidDma);
    }
    for (index, entry) in list[..list_length].iter_mut().enumerate() {
        *entry = physical_address + ((index + 1) * NVME_PAGE_SIZE) as u64;
    }
    Ok(NvmePrpMapping {
        prp1: physical_address,
        prp2: 0,
        uses_list: true,
    })
}

pub fn namespace_geometry(
    identify: &[u8; NVME_PAGE_SIZE],
) -> Result<(u64, u32), NvmeProtocolError> {
    let namespace_size = read_u64(identify, 0).ok_or(NvmeProtocolError::InvalidNamespace)?;
    let namespace_capacity = read_u64(identify, 8).ok_or(NvmeProtocolError::InvalidNamespace)?;
    let namespace_used = read_u64(identify, 16).ok_or(NvmeProtocolError::InvalidNamespace)?;
    let lba_formats = identify[25] as usize + 1;
    let active_format = (identify[26] & 0x0f) as usize;
    if namespace_size == 0
        || namespace_capacity == 0
        || namespace_capacity > namespace_size
        || namespace_used > namespace_capacity
        || active_format >= lba_formats
        || identify[26] & 0x10 != 0
    {
        return Err(NvmeProtocolError::InvalidNamespace);
    }
    let format_offset = 128usize
        .checked_add(
            active_format
                .checked_mul(4)
                .ok_or(NvmeProtocolError::InvalidNamespace)?,
        )
        .ok_or(NvmeProtocolError::InvalidNamespace)?;
    let metadata_size =
        read_u16(identify, format_offset).ok_or(NvmeProtocolError::InvalidNamespace)?;
    let exponent = *identify
        .get(format_offset + 2)
        .ok_or(NvmeProtocolError::InvalidNamespace)?;
    if metadata_size != 0 || !(9..=16).contains(&exponent) {
        return Err(NvmeProtocolError::UnsupportedNamespace);
    }
    Ok((namespace_size, 1u32 << exponent))
}

pub fn nvme_read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

pub fn validate_nvme_transfer(
    lba: u64,
    length: usize,
    block_size: u32,
    block_count: u64,
) -> Result<u32, DeviceError> {
    if block_size == 0 || length == 0 || length % block_size as usize != 0 {
        return Err(DeviceError::InvalidBuffer);
    }
    let blocks =
        u32::try_from(length / block_size as usize).map_err(|_| DeviceError::InvalidBuffer)?;
    if blocks == 0 || blocks > u16::MAX as u32 + 1 {
        return Err(DeviceError::InvalidBuffer);
    }
    let end = lba
        .checked_add(u64::from(blocks))
        .ok_or(DeviceError::OutOfRange)?;
    if lba >= block_count || end > block_count {
        return Err(DeviceError::OutOfRange);
    }
    Ok(blocks)
}

pub fn validate_nvme_bar(bar: SizedPciBar) -> Result<usize, NvmeProtocolError> {
    if !matches!(bar.bar.kind, PciBarKind::Memory32 | PciBarKind::Memory64)
        || bar.bar.prefetchable
        || bar.bar.base == 0
        || bar.bar.base % NVME_PAGE_SIZE as u64 != 0
        || bar.size < 0x1000
    {
        return Err(NvmeProtocolError::InvalidBar);
    }
    usize::try_from(bar.size.min(MAX_BAR_MAPPING as u64)).map_err(|_| NvmeProtocolError::InvalidBar)
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_capabilities_and_register_window() {
        let capabilities = 15 | (1 << 37) | (2 << 32);
        let parsed = NvmeCapabilities::parse(capabilities).unwrap();
        assert_eq!(parsed.doorbell_stride, 16);
        assert_eq!(parsed.register_length(), Ok(0x1034));
        assert_eq!(
            NvmeCapabilities::parse(15),
            Err(NvmeProtocolError::UnsupportedCommandSet)
        );
    }

    #[test]
    fn validates_bar_kind_prefetchability_and_alignment() {
        let bar = |kind, prefetchable, base, size| SizedPciBar {
            bar: crate::pci::PciBar {
                index: 0,
                kind,
                base,
                prefetchable,
            },
            size,
        };
        assert_eq!(
            validate_nvme_bar(bar(PciBarKind::Memory64, false, 0xfee0_0000, 0x4000)),
            Ok(0x4000)
        );
        assert_eq!(
            validate_nvme_bar(bar(PciBarKind::Io, false, 0xc000, 0x4000)),
            Err(NvmeProtocolError::InvalidBar)
        );
        assert_eq!(
            validate_nvme_bar(bar(PciBarKind::Memory32, true, 0xf000_0000, 0x4000)),
            Err(NvmeProtocolError::InvalidBar)
        );
        assert_eq!(
            validate_nvme_bar(bar(PciBarKind::Memory32, false, 0xf000_0001, 0x4000)),
            Err(NvmeProtocolError::InvalidBar)
        );
    }

    #[test]
    fn builds_bounded_prp_mappings() {
        let mut list = [0; 16];
        assert_eq!(
            build_nvme_prps(0x20_000, 4096, &mut list),
            Ok(NvmePrpMapping {
                prp1: 0x20_000,
                prp2: 0,
                uses_list: false,
            })
        );
        assert_eq!(
            build_nvme_prps(0x20_000, 8192, &mut list),
            Ok(NvmePrpMapping {
                prp1: 0x20_000,
                prp2: 0x21_000,
                uses_list: false,
            })
        );
        let mapping = build_nvme_prps(0x20_000, 12_288, &mut list).unwrap();
        assert!(mapping.uses_list);
        assert_eq!(&list[..2], &[0x21_000, 0x22_000]);
        assert_eq!(
            build_nvme_prps(0x20_001, 4096, &mut list),
            Err(NvmeProtocolError::InvalidDma)
        );
        assert_eq!(
            build_nvme_prps(0x20_000, 64 * 1024, &mut []),
            Err(NvmeProtocolError::InvalidDma)
        );
    }

    #[test]
    fn validates_namespace_geometry_and_lba_format() {
        let mut identify = [0; NVME_PAGE_SIZE];
        identify[0..8].copy_from_slice(&10_000u64.to_le_bytes());
        identify[8..16].copy_from_slice(&9_000u64.to_le_bytes());
        identify[25] = 0;
        identify[26] = 0;
        identify[130] = 9;
        assert_eq!(namespace_geometry(&identify), Ok((10_000, 512)));
        identify[130] = 8;
        assert_eq!(
            namespace_geometry(&identify),
            Err(NvmeProtocolError::UnsupportedNamespace)
        );
        identify[130] = 9;
        identify[16..24].copy_from_slice(&9_001u64.to_le_bytes());
        assert_eq!(
            namespace_geometry(&identify),
            Err(NvmeProtocolError::InvalidNamespace)
        );
    }

    #[test]
    fn validates_transfer_ranges_and_alignment() {
        assert_eq!(validate_nvme_transfer(2, 1024, 512, 8), Ok(2));
        assert_eq!(
            validate_nvme_transfer(0, 511, 512, 8),
            Err(DeviceError::InvalidBuffer)
        );
        assert_eq!(
            validate_nvme_transfer(7, 1024, 512, 8),
            Err(DeviceError::OutOfRange)
        );
        assert_eq!(
            validate_nvme_transfer(u64::MAX, 512, 512, u64::MAX),
            Err(DeviceError::OutOfRange)
        );
    }

    #[test]
    fn validates_completion_status_identity_and_phase() {
        let completion = NvmeCompletion {
            result: 0,
            submission_head: 1,
            submission_queue: 1,
            command_id: 7,
            status: 1,
        };
        assert_eq!(completion.validate(true, 1, 7, 16), Ok(()));
        assert_eq!(
            completion.validate(false, 1, 7, 16),
            Err(NvmeProtocolError::InvalidCompletion)
        );
        assert_eq!(
            completion.validate(true, 0, 7, 16),
            Err(NvmeProtocolError::InvalidCompletion)
        );
        assert_eq!(
            NvmeCompletion {
                status: 3,
                ..completion
            }
            .validate(true, 1, 7, 16),
            Err(NvmeProtocolError::CompletionStatus(1))
        );
    }

    #[test]
    fn parses_completion_fields_from_nvme_dword_layout() {
        assert_eq!(
            NvmeCompletion::parse([0x1234_5678, 0, 1 | (2 << 16), 7 | (1 << 16)]),
            NvmeCompletion {
                result: 0x1234_5678,
                submission_head: 1,
                submission_queue: 2,
                command_id: 7,
                status: 1,
            }
        );
    }

    #[test]
    fn queue_phase_toggles_on_completion_ring_wrap() {
        let mut queue = NvmeQueueState::new();
        for _ in 0..15 {
            queue.advance_completion();
            assert!(queue.completion_phase);
        }
        queue.advance_completion();
        assert_eq!(queue.completion_head, 0);
        assert!(!queue.completion_phase);
        assert_eq!(queue.allocate_cid(), 1);
    }

    #[test]
    fn rejects_invalid_queue_positions() {
        assert_eq!(validate_nvme_queue_state(16, 15, 0), Ok(()));
        assert_eq!(
            validate_nvme_queue_state(16, 16, 0),
            Err(NvmeProtocolError::QueueFull)
        );
        assert_eq!(
            validate_nvme_queue_state(1, 0, 0),
            Err(NvmeProtocolError::QueueFull)
        );
    }

    #[test]
    fn bounded_completion_poll_reports_timeout_and_propagates_errors() {
        let mut polls = 0;
        assert_eq!(
            poll_nvme_completion(3, || {
                polls += 1;
                Ok::<_, ()>(None::<u8>)
            }),
            Err(NvmePollError::Timeout)
        );
        assert_eq!(polls, 3);
        assert_eq!(
            poll_nvme_completion(3, || Err::<Option<u8>, _>("controller fault")),
            Err(NvmePollError::Operation("controller fault"))
        );
        let mut polls = 0;
        assert_eq!(
            poll_nvme_completion(3, || {
                polls += 1;
                Ok::<_, ()>((polls == 2).then_some(42))
            }),
            Ok(42)
        );
        assert_eq!(polls, 2);
    }

    #[test]
    fn constructs_commands_with_dma_pointers_and_bounded_fields() {
        let mut command = NvmeCommand::new(0x02, 7, 1);
        command.set_prps(0x1234_5678_9abc_def0, 0x0fed_cba9_8765_4321);
        command.set_dword(10, 0xdead_beef).unwrap();
        assert_eq!(
            command.words[6..10],
            [0x9abc_def0, 0x1234_5678, 0x8765_4321, 0x0fed_cba9]
        );
        assert_eq!(command.words[10], 0xdead_beef);
        assert_eq!(
            command.set_dword(16, 0),
            Err(NvmeProtocolError::InvalidRequest)
        );
    }
}
