use limine::{memory_map::EntryType, response::MemoryMapResponse};

const RSDP_V1_LENGTH: usize = 20;
const RSDP_V2_MIN_LENGTH: usize = 36;
const SDT_HEADER_LENGTH: usize = 36;
const MAX_SDT_LENGTH: usize = 1024 * 1024;
const MAX_RSDP_LENGTH: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcpiError {
    AddressMissing,
    AddressOverflow,
    AddressOutsideMemoryMap,
    InvalidHhdmAddress,
    TruncatedRsdp,
    InvalidRsdpSignature,
    InvalidRsdpChecksum,
    InvalidRsdpLength,
    UnsupportedRootTable,
    TruncatedSdt,
    InvalidSdtLength,
    InvalidSdtChecksum,
    InvalidRootEntrySize,
    InvalidTableAddress,
    InvalidMadtEntry,
    InvalidFadtLength,
}

pub trait PhysicalReader {
    fn read_physical(&self, physical_address: u64, length: usize) -> Option<&[u8]>;
}

pub struct DirectMapReader<'a> {
    hhdm_offset: u64,
    memory_map: &'a MemoryMapResponse,
}

impl<'a> DirectMapReader<'a> {
    pub const fn new(hhdm_offset: u64, memory_map: &'a MemoryMapResponse) -> Self {
        Self {
            hhdm_offset,
            memory_map,
        }
    }
}

impl PhysicalReader for DirectMapReader<'_> {
    fn read_physical(&self, physical_address: u64, length: usize) -> Option<&[u8]> {
        if length == 0 {
            return None;
        }
        let length_u64 = u64::try_from(length).ok()?;
        let physical_end = physical_address.checked_add(length_u64)?;
        let covered = self.memory_map.entries().iter().any(|entry| {
            entry.entry_type != EntryType::BAD_MEMORY
                && physical_address >= entry.base
                && entry
                    .base
                    .checked_add(entry.length)
                    .is_some_and(|entry_end| physical_end <= entry_end)
        });
        if !covered {
            return None;
        }
        let virtual_address = if physical_address < self.hhdm_offset {
            physical_address
        } else {
            self.hhdm_offset.checked_add(physical_address)?
        };
        let virtual_end = virtual_address.checked_add(length_u64)?;
        if !is_canonical(virtual_address)
            || !is_canonical(virtual_end - 1)
            || virtual_address > usize::MAX as u64
        {
            return None;
        }
        // SAFETY: Limine's HHDM maps physical memory. The preceding checks ensure the complete
        // range is inside one bootloader-described, non-bad memory region.
        Some(unsafe { core::slice::from_raw_parts(virtual_address as *const u8, length) })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SdtInfo {
    pub signature: [u8; 4],
    pub length: usize,
    pub revision: u8,
}

pub struct ValidatedTable<'a> {
    physical_address: u64,
    info: SdtInfo,
    bytes: &'a [u8],
}

pub struct AcpiInfo<'a> {
    revision: u8,
    root: ValidatedTable<'a>,
}

impl AcpiInfo<'_> {
    pub const fn revision(&self) -> u8 {
        self.revision
    }

    pub const fn root_signature(&self) -> [u8; 4] {
        self.root.info.signature
    }

    pub fn root_entry_count(&self) -> usize {
        (self.root.info.length - SDT_HEADER_LENGTH)
            / if self.root.info.signature == *b"XSDT" {
                8
            } else {
                4
            }
    }
}

impl ValidatedTable<'_> {
    pub const fn physical_address(&self) -> u64 {
        self.physical_address
    }

    pub const fn signature(&self) -> [u8; 4] {
        self.info.signature
    }

    pub const fn length(&self) -> usize {
        self.info.length
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct McfgRegion {
    pub base_address: u64,
    pub segment: u16,
    pub start_bus: u8,
    pub end_bus: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MadtInfo {
    pub local_apic_address: u64,
    pub flags: u32,
    pub enabled_processors: u16,
    pub io_apics: u16,
    pub interrupt_overrides: u16,
    pub x2apic_processors: u16,
    pub io_apic_address: Option<u64>,
    pub io_apic_gsi_base: u32,
    pub irq0_override_gsi: Option<u32>,
    pub irq0_override_flags: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FadtInfo {
    pub firmware_control: u32,
    pub dsdt: u32,
    pub sci_interrupt: u16,
    pub pm_timer_block: u32,
    pub pm_timer_length: u8,
    pub x_dsdt: Option<u64>,
}

pub fn discover<'a>(
    rsdp_physical_address: u64,
    reader: &'a impl PhysicalReader,
) -> Result<AcpiInfo<'a>, AcpiError> {
    let rsdp_v1 = reader
        .read_physical(rsdp_physical_address, RSDP_V1_LENGTH)
        .ok_or(AcpiError::AddressOutsideMemoryMap)?;
    validate_rsdp_v1(rsdp_v1)?;
    let revision = rsdp_v1[15];
    let (root_address, root_signature) = if revision >= 2 {
        let prefix = reader
            .read_physical(rsdp_physical_address, RSDP_V2_MIN_LENGTH)
            .ok_or(AcpiError::AddressOutsideMemoryMap)?;
        let length = read_u32(prefix, 20).ok_or(AcpiError::TruncatedRsdp)? as usize;
        if !(RSDP_V2_MIN_LENGTH..=MAX_RSDP_LENGTH).contains(&length) {
            return Err(AcpiError::InvalidRsdpLength);
        }
        let full = reader
            .read_physical(rsdp_physical_address, length)
            .ok_or(AcpiError::AddressOutsideMemoryMap)?;
        if checksum(full) != 0 {
            return Err(AcpiError::InvalidRsdpChecksum);
        }
        let xsdt = read_u64(full, 24).ok_or(AcpiError::TruncatedRsdp)?;
        if xsdt != 0 {
            (xsdt, *b"XSDT")
        } else {
            (
                read_u32(full, 16).ok_or(AcpiError::TruncatedRsdp)? as u64,
                *b"RSDT",
            )
        }
    } else {
        (
            read_u32(rsdp_v1, 16).ok_or(AcpiError::TruncatedRsdp)? as u64,
            *b"RSDT",
        )
    };
    if root_address == 0 {
        return Err(AcpiError::AddressMissing);
    }
    let root = read_table(reader, root_address)?;
    if root.info.signature != root_signature {
        return Err(AcpiError::UnsupportedRootTable);
    }
    let entry_size = if root_signature == *b"XSDT" { 8 } else { 4 };
    if (root.info.length - SDT_HEADER_LENGTH) % entry_size != 0 {
        return Err(AcpiError::InvalidRootEntrySize);
    }
    Ok(AcpiInfo { revision, root })
}

pub fn find_table<'a>(
    acpi: &AcpiInfo<'_>,
    reader: &'a impl PhysicalReader,
    signature: [u8; 4],
) -> Result<Option<ValidatedTable<'a>>, AcpiError> {
    let entry_size = if acpi.root.info.signature == *b"XSDT" {
        8
    } else {
        4
    };
    let entries = &acpi.root.bytes[SDT_HEADER_LENGTH..acpi.root.info.length];
    for entry in entries.chunks_exact(entry_size) {
        let physical_address = if entry_size == 8 {
            u64::from_le_bytes(
                entry
                    .try_into()
                    .map_err(|_| AcpiError::InvalidRootEntrySize)?,
            )
        } else {
            u32::from_le_bytes(
                entry
                    .try_into()
                    .map_err(|_| AcpiError::InvalidRootEntrySize)?,
            ) as u64
        };
        let table = read_table(reader, physical_address)?;
        if table.info.signature == signature {
            return Ok(Some(table));
        }
    }
    Ok(None)
}

pub fn for_each_mcfg_region(
    table: &ValidatedTable<'_>,
    mut visit: impl FnMut(McfgRegion),
) -> Result<usize, AcpiError> {
    if table.info.signature != *b"MCFG" || table.info.length < 44 {
        return Err(AcpiError::InvalidSdtLength);
    }
    let entries = &table.bytes[44..table.info.length];
    if entries.len() % 16 != 0 {
        return Err(AcpiError::InvalidRootEntrySize);
    }
    let mut count = 0;
    for entry in entries.chunks_exact(16) {
        let region = McfgRegion {
            base_address: read_u64(entry, 0).ok_or(AcpiError::InvalidRootEntrySize)?,
            segment: u16::from_le_bytes(
                entry[8..10]
                    .try_into()
                    .map_err(|_| AcpiError::InvalidRootEntrySize)?,
            ),
            start_bus: entry[10],
            end_bus: entry[11],
        };
        let span = (region.end_bus as u64)
            .checked_sub(region.start_bus as u64)
            .and_then(|buses| buses.checked_add(1))
            .and_then(|buses| buses.checked_mul(1024 * 1024))
            .ok_or(AcpiError::InvalidRootEntrySize)?;
        if region.base_address % (1024 * 1024) != 0
            || region.start_bus > region.end_bus
            || region.base_address.checked_add(span).is_none()
            || entry[12..16].iter().any(|byte| *byte != 0)
        {
            return Err(AcpiError::InvalidRootEntrySize);
        }
        visit(region);
        count += 1;
    }
    Ok(count)
}

pub fn parse_madt(table: &ValidatedTable<'_>) -> Result<MadtInfo, AcpiError> {
    if table.info.signature != *b"APIC" || table.info.length < 44 {
        return Err(AcpiError::InvalidMadtEntry);
    }
    let bytes = table.bytes;
    let mut info = MadtInfo {
        local_apic_address: read_u32(bytes, 36).ok_or(AcpiError::InvalidMadtEntry)? as u64,
        flags: read_u32(bytes, 40).ok_or(AcpiError::InvalidMadtEntry)?,
        ..MadtInfo::default()
    };
    let mut offset = 44;
    while offset < table.info.length {
        let entry_type = *bytes.get(offset).ok_or(AcpiError::InvalidMadtEntry)?;
        let length = *bytes.get(offset + 1).ok_or(AcpiError::InvalidMadtEntry)? as usize;
        if length < 2
            || offset
                .checked_add(length)
                .is_none_or(|end| end > table.info.length)
        {
            return Err(AcpiError::InvalidMadtEntry);
        }
        let entry = &bytes[offset..offset + length];
        match entry_type {
            0 => {
                if length < 8 {
                    return Err(AcpiError::InvalidMadtEntry);
                }
                let flags = read_u32(entry, 4).ok_or(AcpiError::InvalidMadtEntry)?;
                if flags & 0x3 != 0 {
                    info.enabled_processors = info.enabled_processors.saturating_add(1);
                }
            }
            1 => {
                if length < 12 {
                    return Err(AcpiError::InvalidMadtEntry);
                }
                info.io_apics = info.io_apics.saturating_add(1);
                info.io_apic_address =
                    Some(read_u32(entry, 4).ok_or(AcpiError::InvalidMadtEntry)? as u64);
                info.io_apic_gsi_base = read_u32(entry, 8).ok_or(AcpiError::InvalidMadtEntry)?;
            }
            2 => {
                if length < 10 {
                    return Err(AcpiError::InvalidMadtEntry);
                }
                info.interrupt_overrides = info.interrupt_overrides.saturating_add(1);
                let source = *entry.get(3).ok_or(AcpiError::InvalidMadtEntry)?;
                if source == 0 {
                    info.irq0_override_gsi =
                        Some(read_u32(entry, 4).ok_or(AcpiError::InvalidMadtEntry)?);
                    info.irq0_override_flags =
                        read_u16(entry, 8).ok_or(AcpiError::InvalidMadtEntry)? as u16;
                }
            }
            5 => {
                if length < 12 {
                    return Err(AcpiError::InvalidMadtEntry);
                }
                info.local_apic_address = read_u64(entry, 4).ok_or(AcpiError::InvalidMadtEntry)?;
            }
            9 => {
                if length < 16 {
                    return Err(AcpiError::InvalidMadtEntry);
                }
                let flags = read_u32(entry, 8).ok_or(AcpiError::InvalidMadtEntry)?;
                if flags & 0x3 != 0 {
                    info.x2apic_processors = info.x2apic_processors.saturating_add(1);
                }
            }
            10 if length < 12 => return Err(AcpiError::InvalidMadtEntry),
            _ => {}
        }
        offset += length;
    }
    Ok(info)
}

pub fn parse_fadt(table: &ValidatedTable<'_>) -> Result<FadtInfo, AcpiError> {
    if table.info.signature != *b"FACP" || table.info.length < 92 {
        return Err(AcpiError::InvalidFadtLength);
    }
    let bytes = table.bytes;
    Ok(FadtInfo {
        firmware_control: read_u32(bytes, 36).ok_or(AcpiError::InvalidFadtLength)?,
        dsdt: read_u32(bytes, 40).ok_or(AcpiError::InvalidFadtLength)?,
        sci_interrupt: read_u16(bytes, 46).ok_or(AcpiError::InvalidFadtLength)?,
        pm_timer_block: read_u32(bytes, 76).ok_or(AcpiError::InvalidFadtLength)?,
        pm_timer_length: *bytes.get(91).ok_or(AcpiError::InvalidFadtLength)?,
        x_dsdt: if table.info.length >= 148 {
            Some(read_u64(bytes, 140).ok_or(AcpiError::InvalidFadtLength)?)
        } else {
            None
        },
    })
}

pub fn validate_sdt(bytes: &[u8]) -> Result<SdtInfo, AcpiError> {
    if bytes.len() < SDT_HEADER_LENGTH {
        return Err(AcpiError::TruncatedSdt);
    }
    let length = read_u32(bytes, 4).ok_or(AcpiError::TruncatedSdt)? as usize;
    if !(SDT_HEADER_LENGTH..=MAX_SDT_LENGTH).contains(&length) || length > bytes.len() {
        return Err(AcpiError::InvalidSdtLength);
    }
    if checksum(&bytes[..length]) != 0 {
        return Err(AcpiError::InvalidSdtChecksum);
    }
    Ok(SdtInfo {
        signature: bytes[0..4]
            .try_into()
            .map_err(|_| AcpiError::TruncatedSdt)?,
        length,
        revision: bytes[8],
    })
}

fn validate_rsdp_v1(bytes: &[u8]) -> Result<(), AcpiError> {
    if bytes.len() < RSDP_V1_LENGTH {
        return Err(AcpiError::TruncatedRsdp);
    }
    if &bytes[..8] != b"RSD PTR " {
        return Err(AcpiError::InvalidRsdpSignature);
    }
    if checksum(&bytes[..RSDP_V1_LENGTH]) != 0 {
        return Err(AcpiError::InvalidRsdpChecksum);
    }
    Ok(())
}

fn read_table(
    reader: &impl PhysicalReader,
    physical_address: u64,
) -> Result<ValidatedTable<'_>, AcpiError> {
    if physical_address == 0 {
        return Err(AcpiError::AddressMissing);
    }
    let header = reader
        .read_physical(physical_address, SDT_HEADER_LENGTH)
        .ok_or(AcpiError::AddressOutsideMemoryMap)?;
    let length = read_u32(header, 4).ok_or(AcpiError::TruncatedSdt)? as usize;
    if !(SDT_HEADER_LENGTH..=MAX_SDT_LENGTH).contains(&length) {
        return Err(AcpiError::InvalidSdtLength);
    }
    let bytes = reader
        .read_physical(physical_address, length)
        .ok_or(AcpiError::AddressOutsideMemoryMap)?;
    let info = validate_sdt(bytes)?;
    Ok(ValidatedTable {
        physical_address,
        info,
        bytes,
    })
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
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

const fn is_canonical(address: u64) -> bool {
    let upper = address >> 48;
    let sign = (address >> 47) & 1;
    (sign == 0 && upper == 0) || (sign == 1 && upper == 0xffff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    struct FakeReader {
        regions: Vec<(u64, Vec<u8>)>,
    }

    impl PhysicalReader for FakeReader {
        fn read_physical(&self, physical_address: u64, length: usize) -> Option<&[u8]> {
            let (base, bytes) = self.regions.iter().find(|(base, bytes)| {
                physical_address >= *base
                    && physical_address
                        .checked_add(length as u64)
                        .is_some_and(|end| end <= base.saturating_add(bytes.len() as u64))
            })?;
            let offset = usize::try_from(physical_address - base).ok()?;
            bytes.get(offset..offset.checked_add(length)?)
        }
    }

    fn make_table(signature: &[u8; 4]) -> [u8; SDT_HEADER_LENGTH] {
        let mut bytes = [0; SDT_HEADER_LENGTH];
        bytes[..4].copy_from_slice(signature);
        bytes[4..8].copy_from_slice(&(SDT_HEADER_LENGTH as u32).to_le_bytes());
        bytes[8] = 1;
        let sum = checksum(&bytes);
        bytes[9] = 0u8.wrapping_sub(sum);
        bytes
    }

    fn make_sdt(signature: &[u8; 4], length: usize) -> Vec<u8> {
        let mut bytes = vec![0; length];
        bytes[..4].copy_from_slice(signature);
        bytes[4..8].copy_from_slice(&(length as u32).to_le_bytes());
        bytes[8] = 1;
        bytes
    }

    fn fix_checksum(bytes: &mut [u8]) {
        bytes[9] = 0;
        bytes[9] = 0u8.wrapping_sub(checksum(bytes));
    }

    fn validated_table(bytes: &[u8]) -> ValidatedTable<'_> {
        ValidatedTable {
            physical_address: 0x1000,
            info: validate_sdt(bytes).unwrap(),
            bytes,
        }
    }

    #[test]
    fn validates_acpi_table_length_and_checksum() {
        let table = make_table(b"TEST");
        assert_eq!(
            validate_sdt(&table),
            Ok(SdtInfo {
                signature: *b"TEST",
                length: SDT_HEADER_LENGTH,
                revision: 1
            })
        );
        let mut corrupt = table;
        corrupt[10] ^= 1;
        assert_eq!(validate_sdt(&corrupt), Err(AcpiError::InvalidSdtChecksum));
        assert_eq!(validate_sdt(&table[..12]), Err(AcpiError::TruncatedSdt));
    }

    #[test]
    fn parses_madt_local_apic_and_io_apic_records() {
        let mut bytes = make_sdt(b"APIC", 64);
        bytes[36..40].copy_from_slice(&0xfee0_0000u32.to_le_bytes());
        bytes[40..44].copy_from_slice(&1u32.to_le_bytes());
        bytes[44..52].copy_from_slice(&[0, 8, 0, 1, 1, 0, 0, 0]);
        bytes[52..64].copy_from_slice(&[1, 12, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        fix_checksum(&mut bytes);
        let table = validated_table(&bytes);
        let madt = parse_madt(&table).unwrap();
        assert_eq!(madt.local_apic_address, 0xfee0_0000);
        assert_eq!(madt.enabled_processors, 1);
        assert_eq!(madt.io_apics, 1);
    }

    #[test]
    fn parses_mcfg_region_only_after_validating_table() {
        let mut bytes = make_sdt(b"MCFG", 60);
        bytes[44..52].copy_from_slice(&0xe000_0000u64.to_le_bytes());
        bytes[52..54].copy_from_slice(&0u16.to_le_bytes());
        bytes[54] = 0;
        bytes[55] = 0xff;
        fix_checksum(&mut bytes);
        let table = validated_table(&bytes);
        let mut found = None;
        assert_eq!(
            for_each_mcfg_region(&table, |region| found = Some(region)),
            Ok(1)
        );
        assert_eq!(
            found,
            Some(McfgRegion {
                base_address: 0xe000_0000,
                segment: 0,
                start_bus: 0,
                end_bus: 0xff
            })
        );
    }

    #[test]
    fn discovers_validated_xsdt_and_finds_table() {
        let mut rsdp = vec![0; RSDP_V2_MIN_LENGTH];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[15] = 2;
        rsdp[20..24].copy_from_slice(&(RSDP_V2_MIN_LENGTH as u32).to_le_bytes());
        rsdp[24..32].copy_from_slice(&0x2000u64.to_le_bytes());
        rsdp[9] = 0u8.wrapping_sub(checksum(&rsdp[..RSDP_V1_LENGTH]));
        rsdp[32] = 0u8.wrapping_sub(checksum(&rsdp));

        let mut xsdt = make_sdt(b"XSDT", 44);
        xsdt[36..44].copy_from_slice(&0x3000u64.to_le_bytes());
        fix_checksum(&mut xsdt);

        let mut target = make_sdt(b"TEST", SDT_HEADER_LENGTH);
        fix_checksum(&mut target);
        let reader = FakeReader {
            regions: vec![(0x1000, rsdp), (0x2000, xsdt), (0x3000, target)],
        };
        let acpi = discover(0x1000, &reader).unwrap();
        assert_eq!(acpi.revision(), 2);
        assert_eq!(acpi.root_signature(), *b"XSDT");
        assert_eq!(acpi.root_entry_count(), 1);
        assert_eq!(
            find_table(&acpi, &reader, *b"TEST")
                .unwrap()
                .unwrap()
                .signature(),
            *b"TEST"
        );
    }

    #[test]
    fn parses_fadt_fields_and_extended_dsdt_address() {
        let mut bytes = make_sdt(b"FACP", 148);
        bytes[36..40].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[40..44].copy_from_slice(&0x2000u32.to_le_bytes());
        bytes[46..48].copy_from_slice(&9u16.to_le_bytes());
        bytes[76..80].copy_from_slice(&0x408u32.to_le_bytes());
        bytes[91] = 4;
        bytes[140..148].copy_from_slice(&0x1_0000_2000u64.to_le_bytes());
        fix_checksum(&mut bytes);
        let table = validated_table(&bytes);
        assert_eq!(
            parse_fadt(&table),
            Ok(FadtInfo {
                firmware_control: 0x1000,
                dsdt: 0x2000,
                sci_interrupt: 9,
                pm_timer_block: 0x408,
                pm_timer_length: 4,
                x_dsdt: Some(0x1_0000_2000),
            })
        );
    }
}
