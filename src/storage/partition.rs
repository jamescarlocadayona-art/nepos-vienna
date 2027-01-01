#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionError {
    InvalidSignature,
    InvalidGeometry,
    InvalidEntry,
    OutOfRange,
    CorruptHeader,
    UnsupportedTable,
}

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
            if count == 0 {
                return Err(PartitionError::InvalidEntry);
            }
            entries[index] = Some(MbrPartition {
                index: index as u8,
                kind: PartitionKind::Mbr(kind),
                start_lba: start,
                lba_count: count,
                bootable: status == 0x80,
            });
        }
        Ok(Self::Mbr(entries))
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
        let header_crc = read_u32(gpt_header, 16).ok_or(PartitionError::CorruptHeader)?;
        if header_crc == 0 {
            return Err(PartitionError::CorruptHeader);
        }
        let current_lba = read_u64(gpt_header, 24).ok_or(PartitionError::CorruptHeader)?;
        let backup_lba = read_u64(gpt_header, 32).ok_or(PartitionError::CorruptHeader)?;
        let first_usable = read_u64(gpt_header, 40).ok_or(PartitionError::CorruptHeader)?;
        let last_usable = read_u64(gpt_header, 48).ok_or(PartitionError::CorruptHeader)?;
        if current_lba == 0 || backup_lba == 0 || first_usable > last_usable {
            return Err(PartitionError::CorruptHeader);
        }
        let entry_count = read_u32(gpt_header, 80).ok_or(PartitionError::CorruptHeader)? as usize;
        let entry_size = read_u32(gpt_header, 84).ok_or(PartitionError::CorruptHeader)? as usize;
        if !(1..=128).contains(&entry_count)
            || entry_size != 128
            || entry_table.len() < entry_count * entry_size
        {
            return Err(PartitionError::CorruptHeader);
        }
        let mut partitions = [None; 128];
        let mut count = 0usize;
        for index in 0..entry_count {
            let offset = index * entry_size;
            let entry = &entry_table[offset..offset + entry_size];
            if entry[..16].iter().all(|byte| *byte == 0) {
                continue;
            }
            let mut type_guid = [0u8; 16];
            type_guid.copy_from_slice(&entry[..16]);
            let start = read_u64(entry, 32).ok_or(PartitionError::InvalidEntry)?;
            let end = read_u64(entry, 40).ok_or(PartitionError::InvalidEntry)?;
            if start < first_usable || end > last_usable || start > end {
                return Err(PartitionError::OutOfRange);
            }
            partitions[count] = Some(MbrPartition {
                index: count as u8,
                kind: PartitionKind::Gpt(type_guid),
                start_lba: start,
                lba_count: end - start + 1,
                bootable: false,
            });
            count += 1;
        }
        Ok(Self::Gpt {
            partitions,
            partition_count: count,
        })
    }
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
        let table = PartitionTable::parse_mbr(&sector).unwrap();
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
    fn parses_gpt_entries_and_validates_usable_range() {
        let mbr = [0u8; 512];
        let mut mbr = mbr;
        mbr[510..512].copy_from_slice(&[0x55, 0xaa]);
        let mut header = [0u8; 92];
        header[..8].copy_from_slice(b"EFI PART");
        header[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        header[12..16].copy_from_slice(&92u32.to_le_bytes());
        header[16..20].copy_from_slice(&1u32.to_le_bytes());
        header[24..32].copy_from_slice(&1u64.to_le_bytes());
        header[32..40].copy_from_slice(&8191u64.to_le_bytes());
        header[40..48].copy_from_slice(&34u64.to_le_bytes());
        header[48..56].copy_from_slice(&8157u64.to_le_bytes());
        header[80..84].copy_from_slice(&1u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        let mut entries = [0u8; 128];
        entries[..16].copy_from_slice(&[0x11; 16]);
        entries[32..40].copy_from_slice(&34u64.to_le_bytes());
        entries[40..48].copy_from_slice(&100u64.to_le_bytes());
        let table = PartitionTable::parse_gpt(&mbr, &header, &entries).unwrap();
        let parts: Vec<_> = table.partitions().collect();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].start_lba, 34);
        assert_eq!(parts[0].lba_count, 67);
    }
}
