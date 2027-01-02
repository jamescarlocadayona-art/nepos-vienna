use super::{Fat32Error, Fat32Volume};

pub const MAX_PERSISTENT_PAYLOAD: usize = 4096;
const MAGIC: &[u8; 4] = b"NPSF";
const VERSION: u16 = 2;
const LEGACY_VERSION: u16 = 1;
const HEADER_LENGTH: usize = 24;
const SLOT_PATHS: [&str; 3] = ["/NPSTATE0.DAT", "/NPSTATE1.DAT", "/NPSTATE2.DAT"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PersistentStoreError {
    VolumeUnavailable,
    Filesystem(Fat32Error),
    CorruptData,
    UnsupportedVersion(u16),
    InvalidPayload,
    CapacityExceeded,
    GenerationExhausted,
}

impl From<Fat32Error> for PersistentStoreError {
    fn from(error: Fat32Error) -> Self {
        Self::Filesystem(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PersistentFileStore;

impl PersistentFileStore {
    pub fn load(
        volume: &mut Fat32Volume<'_>,
        output: &mut [u8],
    ) -> Result<Option<(u64, usize)>, PersistentStoreError> {
        if output.len() < MAX_PERSISTENT_PAYLOAD {
            return Err(PersistentStoreError::CapacityExceeded);
        }
        let mut newest: Option<(usize, u64, usize)> = None;
        let mut corrupt = false;
        let mut payload = [0u8; MAX_PERSISTENT_PAYLOAD];
        let mut newest_payload = [0u8; MAX_PERSISTENT_PAYLOAD];

        for index in 0..SLOT_PATHS.len() {
            match read_slot(volume, index, &mut payload) {
                Ok(Some((generation, length))) => {
                    if newest.is_none_or(|(_, current, _)| generation > current) {
                        newest = Some((index, generation, length));
                        newest_payload[..length].copy_from_slice(&payload[..length]);
                    } else if let Some((_, current, current_length)) = newest {
                        if generation == current
                            && (current_length != length
                                || newest_payload[..length] != payload[..length])
                        {
                            return Err(PersistentStoreError::CorruptData);
                        }
                    }
                }
                Ok(None) => {}
                Err(PersistentStoreError::CorruptData) => corrupt = true,
                Err(error) => return Err(error),
            }
        }
        let Some((_, generation, length)) = newest else {
            return if corrupt {
                Err(PersistentStoreError::CorruptData)
            } else {
                Ok(None)
            };
        };
        output[..length].copy_from_slice(&newest_payload[..length]);
        Ok(Some((generation, length)))
    }

    pub fn save(volume: &mut Fat32Volume<'_>, payload: &[u8]) -> Result<u64, PersistentStoreError> {
        if payload.len() > MAX_PERSISTENT_PAYLOAD {
            return Err(PersistentStoreError::CapacityExceeded);
        }
        let mut records = [None; SLOT_PATHS.len()];
        let mut newest_generation = 0u64;
        let mut corrupt = [false; SLOT_PATHS.len()];
        let mut scratch = [0u8; MAX_PERSISTENT_PAYLOAD];
        let mut target = None;

        for index in 0..SLOT_PATHS.len() {
            match read_slot(volume, index, &mut scratch) {
                Ok(Some((generation, _))) => {
                    records[index] = Some(generation);
                    newest_generation = newest_generation.max(generation);
                }
                Ok(None) => {
                    target.get_or_insert(index);
                }
                Err(PersistentStoreError::CorruptData) => {
                    corrupt[index] = true;
                    target.get_or_insert(index);
                }
                Err(error) => return Err(error),
            }
        }
        let generation = newest_generation
            .checked_add(1)
            .filter(|generation| *generation != 0)
            .ok_or(PersistentStoreError::GenerationExhausted)?;
        let target = target.unwrap_or_else(|| {
            records
                .iter()
                .enumerate()
                .filter_map(|(index, generation)| generation.map(|generation| (index, generation)))
                .min_by_key(|(_, generation)| *generation)
                .map(|(index, _)| index)
                .unwrap_or(0)
        });

        if records[target].is_some() || corrupt[target] {
            volume.delete_file(SLOT_PATHS[target])?;
        }
        let mut encoded = [0u8; HEADER_LENGTH + MAX_PERSISTENT_PAYLOAD];
        encoded[..4].copy_from_slice(MAGIC);
        encoded[4..6].copy_from_slice(&VERSION.to_le_bytes());
        encoded[6..8].copy_from_slice(&(HEADER_LENGTH as u16).to_le_bytes());
        encoded[8..16].copy_from_slice(&generation.to_le_bytes());
        encoded[16..20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        let checksum = crc32(&encoded[..20], payload);
        encoded[20..24].copy_from_slice(&checksum.to_le_bytes());
        encoded[HEADER_LENGTH..HEADER_LENGTH + payload.len()].copy_from_slice(payload);
        volume.create_file(
            SLOT_PATHS[target],
            &encoded[..HEADER_LENGTH + payload.len()],
        )?;
        let mut verified = [0u8; MAX_PERSISTENT_PAYLOAD];
        if read_slot(volume, target, &mut verified)? != Some((generation, payload.len()))
            || verified[..payload.len()] != payload[..]
        {
            return Err(PersistentStoreError::CorruptData);
        }
        Ok(generation)
    }
}

fn read_slot(
    volume: &mut Fat32Volume<'_>,
    index: usize,
    output: &mut [u8],
) -> Result<Option<(u64, usize)>, PersistentStoreError> {
    let path = *SLOT_PATHS
        .get(index)
        .ok_or(PersistentStoreError::InvalidPayload)?;
    let mut encoded = [0u8; HEADER_LENGTH + MAX_PERSISTENT_PAYLOAD];
    let length = match volume.read_file(path, &mut encoded) {
        Ok(length) => length,
        Err(Fat32Error::NotFound) => return Ok(None),
        Err(Fat32Error::InvalidBuffer) => return Err(PersistentStoreError::CorruptData),
        Err(error) => return Err(error.into()),
    };
    if length < HEADER_LENGTH || &encoded[..4] != MAGIC {
        return Err(PersistentStoreError::CorruptData);
    }
    let version = u16::from_le_bytes([encoded[4], encoded[5]]);
    if version != VERSION && version != LEGACY_VERSION {
        return Err(PersistentStoreError::UnsupportedVersion(version));
    }
    if u16::from_le_bytes([encoded[6], encoded[7]]) as usize != HEADER_LENGTH {
        return Err(PersistentStoreError::CorruptData);
    }
    let generation = u64::from_le_bytes(encoded[8..16].try_into().unwrap());
    let payload_length = u32::from_le_bytes(encoded[16..20].try_into().unwrap()) as usize;
    let checksum = u32::from_le_bytes(encoded[20..24].try_into().unwrap());
    let end = HEADER_LENGTH
        .checked_add(payload_length)
        .filter(|end| *end == length && payload_length <= MAX_PERSISTENT_PAYLOAD)
        .ok_or(PersistentStoreError::CorruptData)?;
    let payload = &encoded[HEADER_LENGTH..end];
    let actual_checksum = if version == LEGACY_VERSION {
        crc32(&[], payload)
    } else {
        crc32(&encoded[..20], payload)
    };
    if generation == 0 || actual_checksum != checksum || output.len() < payload_length {
        return Err(PersistentStoreError::CorruptData);
    }
    output[..payload_length].copy_from_slice(payload);
    Ok(Some((generation, payload_length)))
}

fn crc32(header: &[u8], payload: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in header.iter().chain(payload) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{BlockDevice, DeviceError, StorageInfo};

    struct MemoryDisk {
        bytes: std::vec::Vec<u8>,
        writes_until_failure: Option<usize>,
    }

    impl BlockDevice for MemoryDisk {
        fn identify(&mut self) -> Result<StorageInfo, DeviceError> {
            Ok(StorageInfo {
                block_size: 512,
                block_count: (self.bytes.len() / 512) as u64,
                removable: false,
            })
        }

        fn read_blocks(&mut self, lba: u64, output: &mut [u8]) -> Result<(), DeviceError> {
            let start = lba as usize * 512;
            output.copy_from_slice(&self.bytes[start..start + output.len()]);
            Ok(())
        }

        fn write_blocks(&mut self, lba: u64, input: &[u8]) -> Result<(), DeviceError> {
            if let Some(remaining) = &mut self.writes_until_failure {
                if *remaining == 0 {
                    return Err(DeviceError::IoFailure);
                }
                *remaining -= 1;
            }
            let start = lba as usize * 512;
            self.bytes[start..start + input.len()].copy_from_slice(input);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
    }

    fn make_system_volume() -> MemoryDisk {
        let mut bytes = std::vec![0u8; 8192 * 512];
        {
            let boot = &mut bytes[..512];
            boot[11..13].copy_from_slice(&512u16.to_le_bytes());
            boot[13] = 1;
            boot[14..16].copy_from_slice(&1u16.to_le_bytes());
            boot[16] = 1;
            boot[32..36].copy_from_slice(&8192u32.to_le_bytes());
            boot[36..40].copy_from_slice(&64u32.to_le_bytes());
            boot[44..48].copy_from_slice(&2u32.to_le_bytes());
            boot[71..82].copy_from_slice(b"NEPOS SYS  ");
            boot[82..90].copy_from_slice(b"FAT32   ");
            boot[510..512].copy_from_slice(&[0x55, 0xaa]);
        }
        bytes[512..516].copy_from_slice(&0x0fff_fff8u32.to_le_bytes());
        bytes[516..520].copy_from_slice(&0x0fff_ffffu32.to_le_bytes());
        bytes[520..524].copy_from_slice(&0x0fff_ffffu32.to_le_bytes());
        MemoryDisk {
            bytes,
            writes_until_failure: None,
        }
    }

    #[test]
    fn versioned_file_store_survives_volume_remount_and_rotates_bounded_slots() {
        let mut disk = make_system_volume();
        for expected_generation in 1..=5 {
            let payload = [expected_generation as u8; 512];
            {
                let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
                assert_eq!(volume.volume_label(), b"NEPOS SYS  ");
                assert_eq!(
                    PersistentFileStore::save(&mut volume, &payload),
                    Ok(expected_generation)
                );
            }
            let mut restored = [0u8; MAX_PERSISTENT_PAYLOAD];
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            let (generation, length) = PersistentFileStore::load(&mut volume, &mut restored)
                .unwrap()
                .unwrap();
            assert_eq!(generation, expected_generation);
            assert_eq!(&restored[..length], &payload);
        }
        let mut volume = Fat32Volume::mount(&mut disk, 0, true).unwrap();
        assert_eq!(
            volume.list_directory("/").unwrap().iter().flatten().count(),
            3
        );
    }

    #[test]
    fn corrupt_latest_record_falls_back_to_previous_committed_generation() {
        let mut disk = make_system_volume();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            PersistentFileStore::save(&mut volume, b"previous").unwrap();
            PersistentFileStore::save(&mut volume, b"current").unwrap();
        }
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut corrupt = [0u8; 8];
        assert_eq!(
            volume.read_file("/NPSTATE1.DAT", &mut corrupt),
            Err(Fat32Error::InvalidBuffer)
        );
        let mut full = [0u8; HEADER_LENGTH + MAX_PERSISTENT_PAYLOAD];
        let length = volume.read_file("/NPSTATE1.DAT", &mut full).unwrap();
        full[HEADER_LENGTH] ^= 0xff;
        volume.delete_file("/NPSTATE1.DAT").unwrap();
        volume
            .create_file("/NPSTATE1.DAT", &full[..length])
            .unwrap();
        let mut result = [0u8; MAX_PERSISTENT_PAYLOAD];
        let (generation, length) = PersistentFileStore::load(&mut volume, &mut result)
            .unwrap()
            .unwrap();
        assert_eq!(generation, 1);
        assert_eq!(&result[..length], b"previous");
    }

    #[test]
    fn failed_slot_write_keeps_the_latest_committed_generation_readable() {
        let mut disk = make_system_volume();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            PersistentFileStore::save(&mut volume, b"committed").unwrap();
        }
        disk.writes_until_failure = Some(0);
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        assert!(PersistentFileStore::save(&mut volume, b"interrupted").is_err());
        let mut result = [0u8; MAX_PERSISTENT_PAYLOAD];
        let (generation, length) = PersistentFileStore::load(&mut volume, &mut result)
            .unwrap()
            .unwrap();
        assert_eq!(generation, 1);
        assert_eq!(&result[..length], b"committed");
    }

    #[test]
    fn unsupported_future_slot_version_is_not_treated_as_reusable_corruption() {
        let mut disk = make_system_volume();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            PersistentFileStore::save(&mut volume, b"committed").unwrap();
        }
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut encoded = [0u8; HEADER_LENGTH + MAX_PERSISTENT_PAYLOAD];
        let length = volume.read_file("/NPSTATE0.DAT", &mut encoded).unwrap();
        encoded[4..6].copy_from_slice(&99u16.to_le_bytes());
        volume.delete_file("/NPSTATE0.DAT").unwrap();
        volume
            .create_file("/NPSTATE0.DAT", &encoded[..length])
            .unwrap();
        assert_eq!(
            PersistentFileStore::save(&mut volume, b"new"),
            Err(PersistentStoreError::UnsupportedVersion(99))
        );
    }

    #[test]
    fn reads_legacy_version_one_payload_crc_records() {
        let mut disk = make_system_volume();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            PersistentFileStore::save(&mut volume, b"legacy-state").unwrap();
        }
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut encoded = [0u8; HEADER_LENGTH + MAX_PERSISTENT_PAYLOAD];
        let length = volume.read_file("/NPSTATE0.DAT", &mut encoded).unwrap();
        encoded[4..6].copy_from_slice(&LEGACY_VERSION.to_le_bytes());
        let legacy_checksum = crc32(&[], &encoded[HEADER_LENGTH..length]);
        encoded[20..24].copy_from_slice(&legacy_checksum.to_le_bytes());
        volume.delete_file("/NPSTATE0.DAT").unwrap();
        volume
            .create_file("/NPSTATE0.DAT", &encoded[..length])
            .unwrap();
        let mut output = [0u8; MAX_PERSISTENT_PAYLOAD];
        let (generation, payload_length) = PersistentFileStore::load(&mut volume, &mut output)
            .unwrap()
            .unwrap();
        assert_eq!(generation, 1);
        assert_eq!(&output[..payload_length], b"legacy-state");
    }

    #[test]
    fn crc_covers_record_header_fields() {
        let mut disk = make_system_volume();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            PersistentFileStore::save(&mut volume, b"first").unwrap();
        }
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut encoded = [0u8; HEADER_LENGTH + MAX_PERSISTENT_PAYLOAD];
        let length = volume.read_file("/NPSTATE0.DAT", &mut encoded).unwrap();
        encoded[8] ^= 1;
        volume.delete_file("/NPSTATE0.DAT").unwrap();
        volume
            .create_file("/NPSTATE0.DAT", &encoded[..length])
            .unwrap();
        let mut output = [0u8; MAX_PERSISTENT_PAYLOAD];
        assert_eq!(
            PersistentFileStore::load(&mut volume, &mut output),
            Err(PersistentStoreError::CorruptData)
        );
    }

    #[test]
    fn conflicting_duplicate_generations_fail_closed() {
        let mut disk = make_system_volume();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            PersistentFileStore::save(&mut volume, b"first").unwrap();
        }
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut encoded = [0u8; HEADER_LENGTH + MAX_PERSISTENT_PAYLOAD];
        let length = volume.read_file("/NPSTATE0.DAT", &mut encoded).unwrap();
        encoded[HEADER_LENGTH] ^= 1;
        let checksum = crc32(&encoded[..20], &encoded[HEADER_LENGTH..length]);
        encoded[20..24].copy_from_slice(&checksum.to_le_bytes());
        volume
            .create_file("/NPSTATE1.DAT", &encoded[..length])
            .unwrap();
        let mut output = [0u8; MAX_PERSISTENT_PAYLOAD];
        assert_eq!(
            PersistentFileStore::load(&mut volume, &mut output),
            Err(PersistentStoreError::CorruptData)
        );
    }

    #[test]
    fn interrupted_multisector_write_keeps_previous_generation_readable() {
        let mut disk = make_system_volume();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            PersistentFileStore::save(&mut volume, b"durable").unwrap();
        }
        disk.writes_until_failure = Some(3);
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            let _ = PersistentFileStore::save(&mut volume, &[0x5a; 2048]);
        }
        disk.writes_until_failure = None;
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut output = [0u8; MAX_PERSISTENT_PAYLOAD];
        let (generation, length) = PersistentFileStore::load(&mut volume, &mut output)
            .unwrap()
            .unwrap();
        assert_eq!(generation, 1);
        assert_eq!(&output[..length], b"durable");
    }
}
