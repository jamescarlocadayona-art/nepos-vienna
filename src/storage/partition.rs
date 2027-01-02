#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionError {
    InvalidSignature,
    InvalidGeometry,
    InvalidEntry,
    OutOfRange,
    CorruptHeader,
    UnsupportedTable,
}

const GPT_LOGICAL_SECTOR_SIZE: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionKind {
    Mbr(u8),
    Gpt([u8; 16]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MbrPartition {
    pub index: u8,
    pub kind: PartitionKind,
    pub start_lba: u64,
    pub lba_count: u64,
    pub bootable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionTable {
    Mbr([Option<MbrPartition>; 4]),
    Gpt {
        partitions: [Option<MbrPartition>; 128],
        partition_count: usize,
    },
}

impl PartitionTable {
    pub fn parse_mbr(sector: &[u8]) -> Result<Self, PartitionError> {
        if sector.len() < 512 {
            return Err(PartitionError::InvalidGeometry);
        }
        if sector[510] != 0x55 || sector[511] != 0xaa {
            return Err(PartitionError::InvalidSignature);
        }
        let mut entries = [None; 4];
        for index in 0..4 {
            let offset = 446 + index * 16;
            let status = sector[offset];
            let kind = sector[offset + 4];
            let start = read_u32(sector, offset + 8).ok_or(PartitionError::InvalidEntry)? as u64;
            let count = read_u32(sector, offset + 12).ok_or(PartitionError::InvalidEntry)? as u64;
            if kind == 0x00 {
                continue;
            }
            if kind == 0xee {
                return Err(PartitionError::UnsupportedTable);
            }
            if kind == 0x05 || kind == 0x0f || kind == 0x85 {
                return Err(PartitionError::UnsupportedTable);
            }
            if count == 0 || start == 0 || !matches!(status, 0x00 | 0x80) {
                return Err(PartitionError::InvalidEntry);
            }
            let partition = MbrPartition {
                index: index as u8,
                kind: PartitionKind::Mbr(kind),
                start_lba: start,
                lba_count: count,
                bootable: status == 0x80,
            };
            let end = start.checked_add(count).ok_or(PartitionError::OutOfRange)?;
            if entries.iter().flatten().any(|existing: &MbrPartition| {
                existing
                    .start_lba
                    .checked_add(existing.lba_count)
                    .is_none_or(|existing_end| start < existing_end && existing.start_lba < end)
            }) {
                return Err(PartitionError::InvalidEntry);
            }
            entries[index] = Some(partition);
        }
        Ok(Self::Mbr(entries))
    }

    pub fn parse_mbr_bounded(sector: &[u8], disk_block_count: u64) -> Result<Self, PartitionError> {
        if disk_block_count == 0 {
            return Err(PartitionError::InvalidGeometry);
        }
        let table = Self::parse_mbr(sector)?;
        for partition in table.partitions() {
            let end = partition
                .start_lba
                .checked_add(partition.lba_count)
                .ok_or(PartitionError::OutOfRange)?;
            if end > disk_block_count {
                return Err(PartitionError::OutOfRange);
            }
        }
        Ok(table)
    }

    pub fn partitions(&self) -> impl Iterator<Item = MbrPartition> + '_ {
        let items: &[Option<MbrPartition>] = match self {
            Self::Mbr(entries) => entries.as_slice(),
            Self::Gpt { partitions, .. } => partitions.as_slice(),
        };
        items.iter().flatten().copied()
    }

    pub fn parse_gpt(
        protective_mbr: &[u8],
        gpt_header: &[u8],
        entry_table: &[u8],
    ) -> Result<Self, PartitionError> {
        if protective_mbr.len() < 512 || protective_mbr[510] != 0x55 || protective_mbr[511] != 0xaa
        {
            return Err(PartitionError::InvalidSignature);
        }
        let mut protective_entries = 0usize;
        for index in 0..4 {
            let entry = &protective_mbr[446 + index * 16..446 + (index + 1) * 16];
            if entry[4] == 0 {
                continue;
            }
            if entry[4] != 0xee
                || read_u32(entry, 8) != Some(1)
                || read_u32(entry, 12).is_none_or(|count| count == 0)
            {
                return Err(PartitionError::UnsupportedTable);
            }
            protective_entries += 1;
        }
        if protective_entries != 1 {
            return Err(PartitionError::UnsupportedTable);
        }
        if gpt_header.len() < 92 || &gpt_header[0..8] != b"EFI PART" {
            return Err(PartitionError::CorruptHeader);
        }
        let header_revision = read_u32(gpt_header, 8).ok_or(PartitionError::CorruptHeader)?;
        if header_revision != 0x0001_0000 {
            return Err(PartitionError::UnsupportedTable);
        }
        let header_size = read_u32(gpt_header, 12).ok_or(PartitionError::CorruptHeader)? as usize;
        if !(92..=gpt_header.len()).contains(&header_size) {
            return Err(PartitionError::CorruptHeader);
        }
        if read_u32(gpt_header, 20) != Some(0) || gpt_header[56..72].iter().all(|byte| *byte == 0) {
            return Err(PartitionError::CorruptHeader);
        }
        let header_crc = read_u32(gpt_header, 16).ok_or(PartitionError::CorruptHeader)?;
        if crc32_with_zeroed_range(&gpt_header[..header_size], 16..20) != header_crc {
            return Err(PartitionError::CorruptHeader);
        }
        let current_lba = read_u64(gpt_header, 24).ok_or(PartitionError::CorruptHeader)?;
        let backup_lba = read_u64(gpt_header, 32).ok_or(PartitionError::CorruptHeader)?;
        let first_usable = read_u64(gpt_header, 40).ok_or(PartitionError::CorruptHeader)?;
        let last_usable = read_u64(gpt_header, 48).ok_or(PartitionError::CorruptHeader)?;
        let entry_lba = read_u64(gpt_header, 72).ok_or(PartitionError::CorruptHeader)?;
        if current_lba != 1
            || backup_lba <= current_lba
            || first_usable <= current_lba
            || first_usable > last_usable
            || backup_lba <= last_usable
            || entry_lba <= current_lba
            || entry_lba >= first_usable
        {
            return Err(PartitionError::CorruptHeader);
        }
        let entry_count = read_u32(gpt_header, 80).ok_or(PartitionError::CorruptHeader)? as usize;
        let entry_size = read_u32(gpt_header, 84).ok_or(PartitionError::CorruptHeader)? as usize;
        let table_bytes = entry_count
            .checked_mul(entry_size)
            .filter(|_| (1..=128).contains(&entry_count) && entry_size == 128)
            .ok_or(PartitionError::CorruptHeader)?;
        if entry_table.len() < table_bytes {
            return Err(PartitionError::CorruptHeader);
        }
        let entry_sectors = table_bytes.div_ceil(GPT_LOGICAL_SECTOR_SIZE);
        let entry_end_lba = entry_lba
            .checked_add(entry_sectors as u64)
            .ok_or(PartitionError::CorruptHeader)?;
        if entry_end_lba > first_usable {
            return Err(PartitionError::CorruptHeader);
        }
        let table_crc = read_u32(gpt_header, 88).ok_or(PartitionError::CorruptHeader)?;
        if crc32(&entry_table[..table_bytes]) != table_crc {
            return Err(PartitionError::CorruptHeader);
        }
        let mut partitions: [Option<MbrPartition>; 128] = [None; 128];
        let mut count = 0usize;
        for index in 0..entry_count {
            let offset = index * entry_size;
            let entry = &entry_table[offset..offset + entry_size];
            if entry[..16].iter().all(|byte| *byte == 0) {
                continue;
            }
            let mut type_guid = [0u8; 16];
            type_guid.copy_from_slice(&entry[..16]);
            let unique_guid = &entry[16..32];
            if unique_guid.iter().all(|byte| *byte == 0) {
                return Err(PartitionError::InvalidEntry);
            }
            let start = read_u64(entry, 32).ok_or(PartitionError::InvalidEntry)?;
            let end = read_u64(entry, 40).ok_or(PartitionError::InvalidEntry)?;
            if start < first_usable || end > last_usable || start > end {
                return Err(PartitionError::OutOfRange);
            }
            let lba_count = end
                .checked_sub(start)
                .and_then(|length| length.checked_add(1))
                .ok_or(PartitionError::OutOfRange)?;
            if partitions[..count].iter().flatten().any(|existing| {
                let overlaps = existing
                    .start_lba
                    .checked_add(existing.lba_count)
                    .and_then(|exclusive_end| exclusive_end.checked_sub(1))
                    .is_none_or(|existing_end| start <= existing_end && existing.start_lba <= end);
                overlaps || {
                    let prior_index = existing.index as usize;
                    let prior_offset = prior_index * entry_size + 16;
                    entry_table[prior_offset..prior_offset + 16] == unique_guid[..]
                }
            }) {
                return Err(PartitionError::InvalidEntry);
            }
            partitions[count] = Some(MbrPartition {
                index: index as u8,
                kind: PartitionKind::Gpt(type_guid),
                start_lba: start,
                lba_count,
                bootable: false,
            });
            count += 1;
        }
        Ok(Self::Gpt {
            partitions,
            partition_count: count,
        })
    }

    pub fn parse_gpt_bounded(
        protective_mbr: &[u8],
        gpt_header: &[u8],
        entry_table: &[u8],
        disk_block_count: u64,
    ) -> Result<Self, PartitionError> {
        let table = Self::parse_gpt(protective_mbr, gpt_header, entry_table)?;
        let backup_lba = read_u64(gpt_header, 32).ok_or(PartitionError::CorruptHeader)?;
        if backup_lba >= disk_block_count
            || table.partitions().any(|partition| {
                partition
                    .start_lba
                    .checked_add(partition.lba_count)
                    .is_none_or(|end| end > disk_block_count)
            })
        {
            return Err(PartitionError::OutOfRange);
        }
        Ok(table)
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    crc32_with_zeroed_range(bytes, bytes.len()..bytes.len())
}

fn crc32_with_zeroed_range(bytes: &[u8], zeroed: core::ops::Range<usize>) -> u32 {
    let mut crc = !0u32;
    for (index, byte) in bytes.iter().enumerate() {
        let value = if zeroed.contains(&index) { 0 } else { *byte };
        crc ^= value as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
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
    fn parses_mbr_primary_partitions_and_rejects_signature() {
        let mut sector = [0u8; 512];
        sector[510..512].copy_from_slice(&[0x55, 0xaa]);
        sector[446 + 4] = 0x0b;
        sector[446 + 8..446 + 12].copy_from_slice(&63u32.to_le_bytes());
        sector[446 + 12..446 + 16].copy_from_slice(&4096u32.to_le_bytes());
        let table = PartitionTable::parse_mbr_bounded(&sector, 8192).unwrap();
        let partitions: Vec<_> = table.partitions().collect();
        assert_eq!(partitions.len(), 1);
        assert_eq!(partitions[0].start_lba, 63);
        assert_eq!(partitions[0].lba_count, 4096);
        sector[510] = 0;
        assert_eq!(
            PartitionTable::parse_mbr(&sector),
            Err(PartitionError::InvalidSignature)
        );
    }

    #[test]
    fn bounded_mbr_parser_rejects_partitions_past_the_device() {
        let mut sector = [0u8; 512];
        sector[510..512].copy_from_slice(&[0x55, 0xaa]);
        sector[450] = 0x0b;
        sector[454..458].copy_from_slice(&100u32.to_le_bytes());
        sector[458..462].copy_from_slice(&20u32.to_le_bytes());
        assert_eq!(
            PartitionTable::parse_mbr_bounded(&sector, 119),
            Err(PartitionError::OutOfRange)
        );
    }

    #[test]
    fn mbr_parser_rejects_overlapping_entries_and_invalid_status_bytes() {
        let mut sector = [0u8; 512];
        sector[510..512].copy_from_slice(&[0x55, 0xaa]);
        sector[450] = 0x0b;
        sector[454..458].copy_from_slice(&100u32.to_le_bytes());
        sector[458..462].copy_from_slice(&100u32.to_le_bytes());
        sector[466] = 0x0c;
        sector[470..474].copy_from_slice(&150u32.to_le_bytes());
        sector[474..478].copy_from_slice(&100u32.to_le_bytes());
        assert_eq!(
            PartitionTable::parse_mbr(&sector),
            Err(PartitionError::InvalidEntry)
        );
        sector[470..474].copy_from_slice(&300u32.to_le_bytes());
        sector[446] = 0x7f;
        assert_eq!(
            PartitionTable::parse_mbr(&sector),
            Err(PartitionError::InvalidEntry)
        );
    }

    #[test]
    fn parses_gpt_entries_and_validates_usable_range() {
        let mbr = [0u8; 512];
        let mut mbr = mbr;
        mbr[510..512].copy_from_slice(&[0x55, 0xaa]);
        mbr[450] = 0xee;
        mbr[454..458].copy_from_slice(&1u32.to_le_bytes());
        mbr[458..462].copy_from_slice(&8191u32.to_le_bytes());
        let mut header = [0u8; 92];
        header[..8].copy_from_slice(b"EFI PART");
        header[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        header[12..16].copy_from_slice(&92u32.to_le_bytes());
        header[56..72].copy_from_slice(&[0x22; 16]);
        header[24..32].copy_from_slice(&1u64.to_le_bytes());
        header[32..40].copy_from_slice(&8191u64.to_le_bytes());
        header[40..48].copy_from_slice(&34u64.to_le_bytes());
        header[48..56].copy_from_slice(&8157u64.to_le_bytes());
        header[72..80].copy_from_slice(&2u64.to_le_bytes());
        header[80..84].copy_from_slice(&1u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        let mut entries = [0u8; 128];
        entries[..16].copy_from_slice(&[0x11; 16]);
        entries[16..32].copy_from_slice(&[0x33; 16]);
        entries[32..40].copy_from_slice(&34u64.to_le_bytes());
        entries[40..48].copy_from_slice(&100u64.to_le_bytes());
        header[88..92].copy_from_slice(&crc32(&entries).to_le_bytes());
        let header_crc = crc32_with_zeroed_range(&header, 16..20);
        header[16..20].copy_from_slice(&header_crc.to_le_bytes());
        let table = PartitionTable::parse_gpt_bounded(&mbr, &header, &entries, 8192).unwrap();
        let parts: Vec<_> = table.partitions().collect();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].start_lba, 34);
        assert_eq!(parts[0].lba_count, 67);
    }

    #[test]
    fn gpt_parser_rejects_corrupted_header_and_entry_table_checksums() {
        let mut mbr = [0u8; 512];
        mbr[510..512].copy_from_slice(&[0x55, 0xaa]);
        mbr[450] = 0xee;
        mbr[454..458].copy_from_slice(&1u32.to_le_bytes());
        mbr[458..462].copy_from_slice(&4095u32.to_le_bytes());
        let mut header = [0u8; 92];
        header[..8].copy_from_slice(b"EFI PART");
        header[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        header[12..16].copy_from_slice(&92u32.to_le_bytes());
        header[56..72].copy_from_slice(&[0x22; 16]);
        header[24..32].copy_from_slice(&1u64.to_le_bytes());
        header[32..40].copy_from_slice(&4095u64.to_le_bytes());
        header[40..48].copy_from_slice(&34u64.to_le_bytes());
        header[48..56].copy_from_slice(&4062u64.to_le_bytes());
        header[72..80].copy_from_slice(&2u64.to_le_bytes());
        header[80..84].copy_from_slice(&1u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        let mut entries = [0u8; 128];
        entries[..16].copy_from_slice(&[0x11; 16]);
        entries[16..32].copy_from_slice(&[0x33; 16]);
        entries[32..40].copy_from_slice(&34u64.to_le_bytes());
        entries[40..48].copy_from_slice(&100u64.to_le_bytes());
        header[88..92].copy_from_slice(&crc32(&entries).to_le_bytes());
        let header_crc = crc32_with_zeroed_range(&header, 16..20);
        header[16..20].copy_from_slice(&header_crc.to_le_bytes());

        entries[40] ^= 1;
        assert_eq!(
            PartitionTable::parse_gpt(&mbr, &header, &entries),
            Err(PartitionError::CorruptHeader)
        );
        entries[40] ^= 1;
        header[16] ^= 1;
        assert_eq!(
            PartitionTable::parse_gpt(&mbr, &header, &entries),
            Err(PartitionError::CorruptHeader)
        );
    }

    #[test]
    fn crc32_uses_the_gpt_ieee_polynomial() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }
}
