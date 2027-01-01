use crate::devices::{BlockDevice, DeviceError};

pub const FAT32_MAX_NAME: usize = 64;
const DIRECTORY_ENTRY_SIZE: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fat32Error {
    InvalidGeometry,
    InvalidBootSector,
    UnsupportedFat,
    InvalidCluster,
    ClusterOutOfRange,
    NotFound,
    AlreadyExists,
    DirectoryExpected,
    NotEmpty,
    InvalidName,
    InvalidBuffer,
    CapacityReached,
    ReadOnly,
    Device(DeviceError),
}

impl From<DeviceError> for Fat32Error {
    fn from(error: DeviceError) -> Self {
        Self::Device(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fat32Entry {
    pub name: [u8; FAT32_MAX_NAME],
    pub name_len: u8,
    pub directory: bool,
    pub size: u32,
    pub cluster: u32,
}

impl Fat32Entry {
    pub fn name(&self) -> Option<&str> {
        core::str::from_utf8(&self.name[..self.name_len as usize]).ok()
    }
}

pub struct Fat32Volume<'a> {
    device: &'a mut dyn BlockDevice,
    partition_lba: u64,
    sector_size: u32,
    sectors_per_cluster: u32,
    reserved_sectors: u32,
    fat_count: u32,
    sectors_per_fat: u32,
    root_cluster: u32,
    cluster_count: u32,
    data_start_lba: u64,
    read_only: bool,
}

impl<'a> Fat32Volume<'a> {
    pub fn mount(
        device: &'a mut dyn BlockDevice,
        partition_lba: u64,
        read_only: bool,
    ) -> Result<Self, Fat32Error> {
        let info = device.identify()?;
        if info.block_size != 512 || info.block_count == 0 || partition_lba >= info.block_count {
            return Err(Fat32Error::InvalidGeometry);
        }
        let mut boot = [0u8; 512];
        device.read_blocks(partition_lba, &mut boot)?;
        if boot[510] != 0x55 || boot[511] != 0xaa {
            return Err(Fat32Error::InvalidBootSector);
        }
        if &boot[82..90] != b"FAT32   " {
            return Err(Fat32Error::UnsupportedFat);
        }
        let bytes_per_sector = u16::from_le_bytes([boot[11], boot[12]]) as u32;
        let sectors_per_cluster = boot[13] as u32;
        let reserved = u16::from_le_bytes([boot[14], boot[15]]) as u32;
        let fat_count = boot[16] as u32;
        let total_sectors = if u16::from_le_bytes([boot[19], boot[20]]) != 0 {
            u16::from_le_bytes([boot[19], boot[20]]) as u32
        } else {
            u32::from_le_bytes([boot[32], boot[33], boot[34], boot[35]])
        };
        let sectors_per_fat = u32::from_le_bytes([boot[36], boot[37], boot[38], boot[39]]);
        let root_cluster = u32::from_le_bytes([boot[44], boot[45], boot[46], boot[47]]);
        if bytes_per_sector != 512
            || sectors_per_cluster == 0
            || !sectors_per_cluster.is_power_of_two()
            || sectors_per_cluster > 64
            || reserved == 0
            || fat_count == 0
            || sectors_per_fat == 0
            || root_cluster < 2
            || total_sectors == 0
        {
            return Err(Fat32Error::InvalidBootSector);
        }
        let partition_end = partition_lba
            .checked_add(total_sectors as u64)
            .filter(|end| *end <= info.block_count)
            .ok_or(Fat32Error::InvalidGeometry)?;
        let fat_area_sectors = (fat_count as u64)
            .checked_mul(sectors_per_fat as u64)
            .ok_or(Fat32Error::InvalidGeometry)?;
        let first_data_sector = (reserved as u64)
            .checked_add(fat_area_sectors)
            .ok_or(Fat32Error::InvalidGeometry)?;
        if first_data_sector >= total_sectors as u64 {
            return Err(Fat32Error::InvalidGeometry);
        }
        let data_sectors = total_sectors as u64 - first_data_sector;
        if data_sectors / sectors_per_cluster as u64 > u32::MAX as u64 {
            return Err(Fat32Error::InvalidGeometry);
        }
        let cluster_count = (data_sectors / sectors_per_cluster as u64) as u32;
        let last_cluster = cluster_count
            .checked_add(1)
            .filter(|cluster| *cluster < 0x0fff_fff0)
            .ok_or(Fat32Error::InvalidGeometry)?;
        let fat_capacity_entries = (sectors_per_fat as u64)
            .checked_mul(bytes_per_sector as u64)
            .ok_or(Fat32Error::InvalidGeometry)?
            / 4;
        if cluster_count < 1
            || root_cluster > last_cluster
            || fat_capacity_entries <= last_cluster as u64
        {
            return Err(Fat32Error::InvalidGeometry);
        }
        let data_start_lba = partition_lba
            .checked_add(first_data_sector)
            .ok_or(Fat32Error::InvalidGeometry)?;
        let data_end_lba = data_start_lba
            .checked_add(data_sectors)
            .ok_or(Fat32Error::InvalidGeometry)?;
        if data_start_lba >= partition_end || data_end_lba > partition_end {
            return Err(Fat32Error::ClusterOutOfRange);
        }
        Ok(Self {
            device,
            partition_lba,
            sector_size: bytes_per_sector,
            sectors_per_cluster,
            reserved_sectors: reserved,
            fat_count,
            sectors_per_fat,
            root_cluster,
            cluster_count,
            data_start_lba,
            read_only,
        })
    }

    pub fn free_cluster_count(&mut self) -> Result<u32, Fat32Error> {
        let mut free = 0u32;
        for cluster in 2..=self.cluster_count + 1 {
            if self.read_fat(cluster)? == 0 {
                free = free.saturating_add(1);
            }
        }
        Ok(free)
    }

    pub fn cluster_count(&self) -> u32 {
        self.cluster_count
    }

    pub fn list_directory(&mut self, path: &str) -> Result<[Option<Fat32Entry>; 64], Fat32Error> {
        let mut entries = [None; 64];
        let cluster = self.resolve_directory(path)?;
        self.collect_directory(cluster, &mut entries, 0)?;
        Ok(entries)
    }

    pub fn read_file(&mut self, path: &str, output: &mut [u8]) -> Result<usize, Fat32Error> {
        let (cluster, size, directory) = self.find_entry(path)?;
        if directory {
            return Err(Fat32Error::DirectoryExpected);
        }
        if size as usize > output.len() {
            return Err(Fat32Error::InvalidBuffer);
        }
        let mut offset = 0usize;
        let mut current = cluster;
        while current >= 2 && current < 0x0fff_ff8 && offset < size as usize {
            let cluster_bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
            let mut cluster_buffer = [0u8; 32768];
            if cluster_bytes > cluster_buffer.len() {
                return Err(Fat32Error::InvalidBuffer);
            }
            self.read_cluster(current, &mut cluster_buffer[..cluster_bytes])?;
            let take = (size as usize - offset).min(cluster_bytes);
            output[offset..offset + take].copy_from_slice(&cluster_buffer[..take]);
            offset += take;
            current = self.read_fat(current)?;
        }
        if offset < size as usize {
            return Err(Fat32Error::ClusterOutOfRange);
        }
        Ok(offset)
    }

    pub fn create_file(&mut self, path: &str, data: &[u8]) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let result = (|| {
            if data.len() > u32::MAX as usize {
                return Err(Fat32Error::InvalidBuffer);
            }
            let (parent, name) = split_path(path)?;
            self.ensure_path_absent(path)?;
            let cluster = if data.is_empty() {
                0
            } else {
                self.write_cluster_chain(data)?
            };
            let parent_cluster = self.resolve_directory(parent)?;
            self.add_directory_entry(parent_cluster, name, false, cluster, data.len() as u32)
        })();
        self.flush_after_mutation(result)
    }

    pub fn delete_file(&mut self, path: &str) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let result = (|| {
            let (cluster, _size, directory) = self.find_entry(path)?;
            if directory {
                return Err(Fat32Error::DirectoryExpected);
            }
            let (parent, name) = split_path(path)?;
            let parent_cluster = self.resolve_directory(parent)?;
            self.mark_directory_entry_deleted(parent_cluster, name)?;
            if cluster >= 2 {
                self.free_cluster_chain(cluster)?;
            }
            Ok(())
        })();
        self.flush_after_mutation(result)
    }

    pub fn create_directory(&mut self, path: &str) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let result = (|| {
            let (parent, name) = split_path(path)?;
            self.ensure_path_absent(path)?;
            let cluster = self.allocate_cluster()?;
            self.write_fat(cluster, 0x0fff_ffff)?;
            let parent_cluster = self.resolve_directory(parent)?;
            self.add_directory_entry(parent_cluster, name, true, cluster, 0)?;
            self.initialize_directory_cluster(cluster, parent_cluster)
        })();
        self.flush_after_mutation(result)
    }

    fn flush_after_mutation(&mut self, result: Result<(), Fat32Error>) -> Result<(), Fat32Error> {
        let flush_result = self.device.flush().map_err(Fat32Error::Device);
        result?;
        flush_result
    }

    fn ensure_path_absent(&mut self, path: &str) -> Result<(), Fat32Error> {
        match self.find_entry(path) {
            Ok(_) => Err(Fat32Error::AlreadyExists),
            Err(Fat32Error::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn collect_directory(
        &mut self,
        cluster: u32,
        entries: &mut [Option<Fat32Entry>; 64],
        depth: usize,
    ) -> Result<(), Fat32Error> {
        if depth > self.cluster_count as usize {
            return Err(Fat32Error::ClusterOutOfRange);
        }
        let mut output_index = 0usize;
        let mut lfn = [0u8; FAT32_MAX_NAME];
        let mut lfn_len = 0usize;
        let mut current = cluster;
        loop {
            if current < 2 || current >= 0x0fff_ff8 {
                break;
            }
            let sector_count = self.sectors_per_cluster as usize;
            let bytes = sector_count * self.sector_size as usize;
            let mut buffer = [0u8; 32768];
            if bytes > buffer.len() {
                return Err(Fat32Error::InvalidBuffer);
            }
            self.read_cluster(current, &mut buffer[..bytes])?;
            for offset in (0..bytes).step_by(DIRECTORY_ENTRY_SIZE) {
                let entry = &buffer[offset..offset + DIRECTORY_ENTRY_SIZE];
                if entry[0] == 0x00 {
                    return Ok(());
                }
                if entry[0] == 0xe5 {
                    lfn_len = 0;
                    continue;
                }
                let attribute = entry[11];
                if attribute == 0x0f {
                    let lfn_part_len = lfn_utf16_chars(entry);
                    if lfn_len + lfn_part_len <= FAT32_MAX_NAME {
                        let start = lfn_len;
                        for (index, char) in entry[1..12].chunks_exact(2).enumerate() {
                            if char[0] == 0xff && char[1] == 0xff {
                                break;
                            }
                            if char[0] == 0 && char[1] == 0 {
                                break;
                            }
                            if start + index < FAT32_MAX_NAME {
                                let value = char[0];
                                if value >= 0x20 && value <= 0x7e {
                                    lfn[start + index] = value;
                                }
                            }
                        }
                        lfn_len = (lfn_len + lfn_part_len).min(FAT32_MAX_NAME);
                    }
                    continue;
                }
                if attribute & 0x08 != 0 {
                    lfn_len = 0;
                    continue;
                }
                let short_name = parse_83_name(entry);
                let (name, name_len) = if lfn_len > 0 {
                    let mut trimmed = lfn_len;
                    while trimmed > 0 && lfn[trimmed - 1] == 0 {
                        trimmed -= 1;
                    }
                    (lfn, trimmed as u8)
                } else {
                    let mut bytes = [0u8; FAT32_MAX_NAME];
                    let len = short_name.len;
                    bytes[..len].copy_from_slice(&short_name.bytes[..len]);
                    (bytes, len as u8)
                };
                lfn_len = 0;
                if short_name.is_dot {
                    continue;
                }
                if output_index < entries.len() {
                    entries[output_index] = Some(Fat32Entry {
                        name,
                        name_len,
                        directory: attribute & 0x10 != 0,
                        size: read_u32(entry, 28).unwrap_or(0),
                        cluster: ((read_u16(entry, 20).unwrap_or(0) as u32) << 16)
                            | read_u16(entry, 26).unwrap_or(0) as u32,
                    });
                    output_index += 1;
                } else {
                    return Err(Fat32Error::CapacityReached);
                }
            }
            current = self.read_fat(current)?;
        }
        Ok(())
    }

    fn resolve_directory(&mut self, path: &str) -> Result<u32, Fat32Error> {
        let path = path.trim();
        if path.is_empty() || path == "/" {
            return Ok(self.root_cluster);
        }
        if !path.starts_with('/') {
            return Err(Fat32Error::InvalidName);
        }
        let mut cluster = self.root_cluster;
        for component in path[1..].split('/').filter(|part| !part.is_empty()) {
            let mut entries = [None; 64];
            self.collect_directory(cluster, &mut entries, 0)?;
            let mut found = None;
            for entry in entries.iter().flatten() {
                if entry
                    .name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(component))
                    && entry.directory
                {
                    found = Some(entry.cluster);
                    break;
                }
            }
            cluster = found.ok_or(Fat32Error::NotFound)?;
        }
        Ok(cluster)
    }

    fn find_entry(&mut self, path: &str) -> Result<(u32, u32, bool), Fat32Error> {
        let (parent, name) = split_path(path)?;
        let parent_cluster = self.resolve_directory(parent)?;
        let mut entries = [None; 64];
        self.collect_directory(parent_cluster, &mut entries, 0)?;
        for entry in entries.iter().flatten() {
            if entry
                .name()
                .is_some_and(|entry_name| entry_name.eq_ignore_ascii_case(name))
            {
                return Ok((entry.cluster, entry.size, entry.directory));
            }
        }
        Err(Fat32Error::NotFound)
    }

    fn cluster_lba(&self, cluster: u32) -> Result<u64, Fat32Error> {
        if cluster < 2 || cluster > self.cluster_count + 1 {
            return Err(Fat32Error::ClusterOutOfRange);
        }
        let cluster_index = cluster - 2;
        let relative = (cluster_index as u64)
            .checked_mul(self.sectors_per_cluster as u64)
            .ok_or(Fat32Error::InvalidCluster)?;
        self.data_start_lba
            .checked_add(relative)
            .ok_or(Fat32Error::InvalidCluster)
    }

    fn read_cluster(&mut self, cluster: u32, output: &mut [u8]) -> Result<(), Fat32Error> {
        let lba = self.cluster_lba(cluster)?;
        let required = self.sectors_per_cluster as usize * self.sector_size as usize;
        if output.len() != required {
            return Err(Fat32Error::InvalidBuffer);
        }
        for sector in 0..self.sectors_per_cluster as usize {
            let start = sector * self.sector_size as usize;
            self.device.read_blocks(
                lba + sector as u64,
                &mut output[start..start + self.sector_size as usize],
            )?;
        }
        Ok(())
    }

    fn read_fat(&mut self, cluster: u32) -> Result<u32, Fat32Error> {
        if cluster < 2 || cluster > self.cluster_count + 1 {
            return Err(Fat32Error::ClusterOutOfRange);
        }
        let fat_offset = cluster as u64 * 4;
        let fat_sector = fat_offset / self.sector_size as u64;
        let fat_offset = (fat_offset % self.sector_size as u64) as usize;
        if fat_sector >= self.sectors_per_fat as u64 {
            return Err(Fat32Error::ClusterOutOfRange);
        }
        let mut sector = [0u8; 512];
        let fat_lba = self
            .partition_lba
            .checked_add(self.reserved_sectors as u64)
            .and_then(|base| base.checked_add(fat_sector))
            .ok_or(Fat32Error::InvalidGeometry)?;
        self.device.read_blocks(fat_lba, &mut sector)?;
        Ok(read_u32(&sector, fat_offset).unwrap_or(0) & 0x0fff_ffff)
    }

    fn write_fat(&mut self, cluster: u32, value: u32) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let fat_offset = cluster as u64 * 4;
        let fat_sector = fat_offset / self.sector_size as u64;
        let in_sector = (fat_offset % self.sector_size as u64) as usize;
        let mut sector = [0u8; 512];
        let fat_lba = self
            .partition_lba
            .checked_add(self.reserved_sectors as u64)
            .and_then(|base| base.checked_add(fat_sector))
            .ok_or(Fat32Error::InvalidGeometry)?;
        self.device.read_blocks(fat_lba, &mut sector)?;
        sector[in_sector..in_sector + 4].copy_from_slice(&(value & 0x0fff_ffff).to_le_bytes());
        self.device.write_blocks(fat_lba, &sector)?;
        for fat in 1..self.fat_count {
            let copy_lba = fat_lba
                .checked_add(fat as u64 * self.sectors_per_fat as u64)
                .ok_or(Fat32Error::InvalidGeometry)?;
            self.device.read_blocks(copy_lba, &mut sector)?;
            sector[in_sector..in_sector + 4].copy_from_slice(&(value & 0x0fff_ffff).to_le_bytes());
            self.device.write_blocks(copy_lba, &sector)?;
        }
        Ok(())
    }

    fn allocate_cluster(&mut self) -> Result<u32, Fat32Error> {
        for cluster in 2..=self.cluster_count + 1 {
            if self.read_fat(cluster)? == 0 {
                self.write_fat(cluster, 0x0fff_ffff)?;
                return Ok(cluster);
            }
        }
        Err(Fat32Error::CapacityReached)
    }

    fn write_cluster_chain(&mut self, data: &[u8]) -> Result<u32, Fat32Error> {
        let bytes_per_cluster = self.sectors_per_cluster as usize * self.sector_size as usize;
        let clusters = data.len().div_ceil(bytes_per_cluster);
        if clusters == 0 {
            return Ok(0);
        }
        let first = self.allocate_cluster()?;
        let mut current = first;
        let mut offset = 0usize;
        for index in 0..clusters {
            let take = (data.len() - offset).min(bytes_per_cluster);
            let mut buffer = [0u8; 32768];
            buffer[..take].copy_from_slice(&data[offset..offset + take]);
            let lba = self.cluster_lba(current)?;
            for sector in 0..self.sectors_per_cluster as usize {
                let start = sector * self.sector_size as usize;
                self.device.write_blocks(
                    lba + sector as u64,
                    &buffer[start..start + self.sector_size as usize],
                )?;
            }
            offset += take;
            if index + 1 < clusters {
                let next = self.allocate_cluster()?;
                self.write_fat(current, next)?;
                current = next;
            } else {
                self.write_fat(current, 0x0fff_ffff)?;
            }
        }
        Ok(first)
    }

    fn free_cluster_chain(&mut self, cluster: u32) -> Result<(), Fat32Error> {
        let mut current = cluster;
        for _ in 0..=self.cluster_count {
            if current < 2 || current >= 0x0fff_ff8 {
                break;
            }
            let next = self.read_fat(current)?;
            self.write_fat(current, 0)?;
            current = next;
        }
        Ok(())
    }

    fn add_directory_entry(
        &mut self,
        parent_cluster: u32,
        name: &str,
        directory: bool,
        cluster: u32,
        size: u32,
    ) -> Result<(), Fat32Error> {
        let short = encode_83_name(name).ok_or(Fat32Error::InvalidName)?;
        let mut current = parent_cluster;
        loop {
            if current < 2 || current >= 0x0fff_ff8 {
                return Err(Fat32Error::ClusterOutOfRange);
            }
            let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
            let mut buffer = [0u8; 32768];
            if bytes > buffer.len() {
                return Err(Fat32Error::InvalidBuffer);
            }
            self.read_cluster(current, &mut buffer[..bytes])?;
            for offset in (0..bytes).step_by(DIRECTORY_ENTRY_SIZE) {
                let entry = &mut buffer[offset..offset + DIRECTORY_ENTRY_SIZE];
                if entry[0] == 0x00 || entry[0] == 0xe5 {
                    entry.fill(0);
                    entry[..11].copy_from_slice(&short);
                    entry[11] = if directory { 0x10 } else { 0x20 };
                    entry[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
                    entry[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
                    entry[28..32].copy_from_slice(&size.to_le_bytes());
                    let lba = self.cluster_lba(current)?;
                    for sector in 0..self.sectors_per_cluster as usize {
                        let start = sector * self.sector_size as usize;
                        self.device.write_blocks(
                            lba + sector as u64,
                            &buffer[start..start + self.sector_size as usize],
                        )?;
                    }
                    return Ok(());
                }
            }
            let next = self.read_fat(current)?;
            if next >= 0x0fff_ff8 {
                let new_cluster = self.allocate_cluster()?;
                self.write_fat(current, new_cluster)?;
                self.write_fat(new_cluster, 0x0fff_ffff)?;
                current = new_cluster;
            } else {
                current = next;
            }
        }
    }

    fn mark_directory_entry_deleted(
        &mut self,
        parent_cluster: u32,
        name: &str,
    ) -> Result<(), Fat32Error> {
        let short = encode_83_name(name).ok_or(Fat32Error::InvalidName)?;
        let mut current = parent_cluster;
        loop {
            if current < 2 || current >= 0x0fff_ff8 {
                break;
            }
            let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
            let mut buffer = [0u8; 32768];
            if bytes > buffer.len() {
                return Err(Fat32Error::InvalidBuffer);
            }
            self.read_cluster(current, &mut buffer[..bytes])?;
            for offset in (0..bytes).step_by(DIRECTORY_ENTRY_SIZE) {
                let entry = &mut buffer[offset..offset + DIRECTORY_ENTRY_SIZE];
                if entry[0] != 0xe5 && entry[0] != 0 && &entry[..11] == short {
                    entry[0] = 0xe5;
                    let lba = self.cluster_lba(current)?;
                    for sector in 0..self.sectors_per_cluster as usize {
                        let start = sector * self.sector_size as usize;
                        self.device.write_blocks(
                            lba + sector as u64,
                            &buffer[start..start + self.sector_size as usize],
                        )?;
                    }
                    return Ok(());
                }
            }
            current = self.read_fat(current)?;
        }
        Err(Fat32Error::NotFound)
    }

    fn initialize_directory_cluster(
        &mut self,
        cluster: u32,
        parent: u32,
    ) -> Result<(), Fat32Error> {
        let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
        let mut buffer = [0u8; 32768];
        if bytes > buffer.len() {
            return Err(Fat32Error::InvalidBuffer);
        }
        buffer[0..11].copy_from_slice(b".          ");
        buffer[11] = 0x10;
        buffer[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
        buffer[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        buffer[32..43].copy_from_slice(b"..         ");
        buffer[32 + 11] = 0x10;
        buffer[32 + 26..32 + 28].copy_from_slice(&(parent as u16).to_le_bytes());
        buffer[32 + 20..32 + 22].copy_from_slice(&((parent >> 16) as u16).to_le_bytes());
        let lba = self.cluster_lba(cluster)?;
        for sector in 0..self.sectors_per_cluster as usize {
            let start = sector * self.sector_size as usize;
            self.device.write_blocks(
                lba + sector as u64,
                &buffer[start..start + self.sector_size as usize],
            )?;
        }
        Ok(())
    }
}

fn split_path(path: &str) -> Result<(&str, &str), Fat32Error> {
    let path = path.trim();
    if !path.starts_with('/') || path.len() < 2 {
        return Err(Fat32Error::InvalidName);
    }
    let path = path.trim_end_matches('/');
    let index = path.rfind('/').ok_or(Fat32Error::InvalidName)?;
    let parent = if index == 0 { "/" } else { &path[..index] };
    let name = &path[index + 1..];
    if name.is_empty() || name.len() > 64 || name.contains(['/', '\\']) {
        return Err(Fat32Error::InvalidName);
    }
    Ok((parent, name))
}

fn encode_83_name(name: &str) -> Option<[u8; 11]> {
    let dot_count = name.bytes().filter(|byte| *byte == b'.').count();
    if name.is_empty()
        || name.len() > 12
        || dot_count > 1
        || name.as_bytes().iter().any(|b| *b < 0x20)
    {
        return None;
    }
    let mut output = [b' '; 11];
    let dot = name.rfind('.');
    let stem = if let Some(dot) = dot {
        &name[..dot]
    } else {
        name
    };
    let ext = dot.map(|dot| &name[dot + 1..]).unwrap_or("");
    if stem.is_empty() || stem.len() > 8 || ext.len() > 3 {
        return None;
    }
    for (index, byte) in stem.bytes().take(8).enumerate() {
        if !byte.is_ascii_alphanumeric() && byte != b'_' {
            return None;
        }
        output[index] = byte.to_ascii_uppercase();
    }
    for (index, byte) in ext.bytes().take(3).enumerate() {
        if !byte.is_ascii_alphanumeric() && byte != b'_' {
            return None;
        }
        output[8 + index] = byte.to_ascii_uppercase();
    }
    Some(output)
}

struct ShortName {
    bytes: [u8; FAT32_MAX_NAME],
    len: usize,
    is_dot: bool,
}

fn parse_83_name(entry: &[u8]) -> ShortName {
    let mut output = [0u8; FAT32_MAX_NAME];
    let mut len = 0usize;
    let stem_end = entry[..8]
        .iter()
        .rposition(|byte| *byte != b' ')
        .map_or(0, |index| index + 1);
    let ext_end = entry[8..11]
        .iter()
        .rposition(|byte| *byte != b' ')
        .map_or(0, |index| index + 1);
    if stem_end > 0 {
        for (index, byte) in entry[..stem_end].iter().enumerate() {
            output[len + index] = byte.to_ascii_uppercase();
        }
        len += stem_end;
    }
    if ext_end > 0 {
        output[len] = b'.';
        len += 1;
        for byte in &entry[8..8 + ext_end] {
            output[len] = byte.to_ascii_uppercase();
            len += 1;
        }
    }
    let is_dot = len == 1 && output[0] == b'.' || len == 2 && &output[..2] == b"..";
    ShortName {
        bytes: output,
        len,
        is_dot,
    }
}

fn lfn_utf16_chars(entry: &[u8]) -> usize {
    let mut count = 0usize;
    for group in entry[1..12]
        .chunks_exact(2)
        .chain(entry[14..26].chunks_exact(2))
        .chain(entry[28..32].chunks_exact(2))
    {
        if group[0] == 0 || (group[0] == 0xff && group[1] == 0xff) {
            break;
        }
        count += 1;
    }
    count
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemoryDisk {
        bytes: Vec<u8>,
        flush_count: usize,
    }

    impl BlockDevice for MemoryDisk {
        fn identify(&mut self) -> Result<crate::devices::StorageInfo, DeviceError> {
            Ok(crate::devices::StorageInfo {
                block_size: 512,
                block_count: (self.bytes.len() / 512) as u64,
                removable: false,
            })
        }

        fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError> {
            let start = lba as usize * 512;
            buffer.copy_from_slice(&self.bytes[start..start + buffer.len()]);
            Ok(())
        }

        fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError> {
            let start = lba as usize * 512;
            self.bytes[start..start + buffer.len()].copy_from_slice(buffer);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            self.flush_count += 1;
            Ok(())
        }
    }

    fn make_fat32_disk() -> MemoryDisk {
        let mut bytes = vec![0u8; 8192 * 512];
        let boot = &mut bytes[..512];
        boot[11..13].copy_from_slice(&512u16.to_le_bytes());
        boot[13] = 1;
        boot[14..16].copy_from_slice(&1u16.to_le_bytes());
        boot[16] = 1;
        boot[19..21].copy_from_slice(&0u16.to_le_bytes());
        boot[32..36].copy_from_slice(&8192u32.to_le_bytes());
        boot[36..40].copy_from_slice(&64u32.to_le_bytes());
        boot[44..48].copy_from_slice(&2u32.to_le_bytes());
        boot[510..512].copy_from_slice(&[0x55, 0xaa]);
        boot[82..90].copy_from_slice(b"FAT32   ");
        bytes[512..1024][0..4].copy_from_slice(&0x0fff_fff8u32.to_le_bytes());
        bytes[512..1024][4..8].copy_from_slice(&0x0fff_ffffu32.to_le_bytes());
        bytes[512..1024][8..12].copy_from_slice(&0x0fff_ffffu32.to_le_bytes());
        bytes[(65 * 512)..(66 * 512)].fill(0);
        bytes[(65 * 512)..(66 * 512)][0] = 0;
        MemoryDisk {
            bytes,
            flush_count: 0,
        }
    }

    #[test]
    fn mounts_and_creates_reads_and_deletes_a_file() {
        let mut disk = make_fat32_disk();
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        assert_eq!(volume.cluster_count(), 8127);
        volume.create_file("/hello.txt", b"Hello NepOS").unwrap();
        let mut entries = [None; 64];
        volume
            .collect_directory(volume.root_cluster, &mut entries, 0)
            .unwrap();
        assert!(entries
            .iter()
            .flatten()
            .any(|entry| entry.name() == Some("HELLO.TXT")));
        let mut output = [0u8; 32];
        assert_eq!(volume.read_file("/hello.txt", &mut output).unwrap(), 11);
        assert_eq!(&output[..11], b"Hello NepOS");
        volume.delete_file("/hello.txt").unwrap();
        assert_eq!(volume.find_entry("/hello.txt"), Err(Fat32Error::NotFound));
    }

    #[test]
    fn filesystem_changes_remain_visible_after_remounting_the_same_device() {
        let mut disk = make_fat32_disk();
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            volume
                .create_file("/persist.txt", b"fixture persistence")
                .unwrap();
        }
        assert_eq!(disk.flush_count, 1);
        let mut remounted = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut output = [0; 32];
        let bytes_read = remounted.read_file("/persist.txt", &mut output).unwrap();
        assert_eq!(&output[..bytes_read], b"fixture persistence");
    }

    #[test]
    fn creates_directory_and_rejects_read_only_writes() {
        let mut disk = make_fat32_disk();
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        volume.create_directory("/docs").unwrap();
        assert!(volume.find_entry("/docs").unwrap().2);
        let mut read_only = Fat32Volume::mount(&mut disk, 0, true).unwrap();
        assert_eq!(
            read_only.create_file("/blocked.txt", b"x"),
            Err(Fat32Error::ReadOnly)
        );
    }

    #[test]
    fn mount_rejects_partitions_and_volume_extents_outside_the_device() {
        let mut disk = make_fat32_disk();
        assert_eq!(
            Fat32Volume::mount(&mut disk, 8192, true).err(),
            Some(Fat32Error::InvalidGeometry)
        );

        disk.bytes[32..36].copy_from_slice(&8193u32.to_le_bytes());
        assert_eq!(
            Fat32Volume::mount(&mut disk, 0, true).err(),
            Some(Fat32Error::InvalidGeometry)
        );
    }
}
