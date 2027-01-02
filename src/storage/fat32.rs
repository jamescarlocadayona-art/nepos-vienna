use crate::devices::{BlockDevice, DeviceError};

pub const FAT32_MAX_UTF16_NAME: usize = 255;
pub const FAT32_MAX_NAME: usize = FAT32_MAX_UTF16_NAME * 3;
const DIRECTORY_ENTRY_SIZE: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fat32Error {
    InvalidGeometry,
    InvalidBootSector,
    UnsupportedFat,
    InvalidCluster,
    ClusterOutOfRange,
    CorruptFat,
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
    pub name_len: u16,
    pub short_name: [u8; 11],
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
    total_sectors: u32,
    sector_size: u32,
    sectors_per_cluster: u32,
    reserved_sectors: u32,
    fat_count: u32,
    sectors_per_fat: u32,
    root_cluster: u32,
    cluster_count: u32,
    data_start_lba: u64,
    read_only: bool,
    volume_label: [u8; 11],
}

impl<'a> Fat32Volume<'a> {
    pub fn mount(
        device: &'a mut dyn BlockDevice,
        partition_lba: u64,
        read_only: bool,
    ) -> Result<Self, Fat32Error> {
        let info = device.identify()?;
        let partition_sectors = info
            .block_count
            .checked_sub(partition_lba)
            .ok_or(Fat32Error::InvalidGeometry)?;
        Self::mount_bounded(device, partition_lba, partition_sectors, read_only)
    }

    pub fn mount_bounded(
        device: &'a mut dyn BlockDevice,
        partition_lba: u64,
        partition_sectors: u64,
        read_only: bool,
    ) -> Result<Self, Fat32Error> {
        let info = device.identify()?;
        if info.block_size != 512
            || info.block_count == 0
            || partition_lba >= info.block_count
            || partition_sectors == 0
        {
            return Err(Fat32Error::InvalidGeometry);
        }
        let device_end = partition_lba
            .checked_add(partition_sectors)
            .filter(|end| *end <= info.block_count)
            .ok_or(Fat32Error::InvalidGeometry)?;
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
        let mut volume_label = [0u8; 11];
        volume_label.copy_from_slice(&boot[71..82]);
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
            .filter(|end| *end <= device_end && total_sectors as u64 <= partition_sectors)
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
        let mut volume = Self {
            device,
            partition_lba,
            total_sectors,
            sector_size: bytes_per_sector,
            sectors_per_cluster,
            reserved_sectors: reserved,
            fat_count,
            sectors_per_fat,
            root_cluster,
            cluster_count,
            data_start_lba,
            read_only,
            volume_label,
        };
        if volume.read_fat(root_cluster)? == 0 {
            return Err(Fat32Error::CorruptFat);
        }
        Ok(volume)
    }

    pub fn free_cluster_count(&mut self) -> Result<u32, Fat32Error> {
        let mut free = 0u32;
        let entries_per_sector = self.sector_size as usize / 4;
        let last_cluster = self.cluster_count + 1;
        let fat_sectors = (last_cluster as usize + 1).div_ceil(entries_per_sector);
        for sector_index in 0..fat_sectors {
            let mut sector = [0u8; 512];
            let lba = self
                .partition_lba
                .checked_add(self.reserved_sectors as u64)
                .and_then(|base| base.checked_add(sector_index as u64))
                .ok_or(Fat32Error::InvalidGeometry)?;
            self.device.read_blocks(lba, &mut sector)?;
            let first_cluster = sector_index * entries_per_sector;
            for entry_index in 0..entries_per_sector {
                let cluster = first_cluster + entry_index;
                if (2..=last_cluster as usize).contains(&cluster) {
                    let offset = entry_index * 4;
                    if read_u32(&sector, offset).ok_or(Fat32Error::CorruptFat)? & 0x0fff_ffff == 0 {
                        free = free.saturating_add(1);
                    }
                }
            }
        }
        Ok(free)
    }

    pub fn cluster_count(&self) -> u32 {
        self.cluster_count
    }

    pub const fn sector_size(&self) -> u32 {
        self.sector_size
    }

    pub const fn sectors_per_cluster(&self) -> u32 {
        self.sectors_per_cluster
    }

    pub const fn total_sectors(&self) -> u32 {
        self.total_sectors
    }

    pub const fn volume_label(&self) -> &[u8; 11] {
        &self.volume_label
    }

    pub fn list_directory(&mut self, path: &str) -> Result<[Option<Fat32Entry>; 64], Fat32Error> {
        let mut entries = [None; 64];
        let cluster = self.resolve_directory(path)?;
        self.collect_directory(cluster, &mut entries, 0)?;
        Ok(entries)
    }

    pub fn metadata(&mut self, path: &str) -> Result<Fat32Entry, Fat32Error> {
        if path == "/" {
            return Ok(Fat32Entry {
                name: [0; FAT32_MAX_NAME],
                name_len: 0,
                short_name: [0; 11],
                directory: true,
                size: 0,
                cluster: self.root_cluster,
            });
        }
        self.find_directory_entry(path)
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

    pub fn read_file_range(
        &mut self,
        path: &str,
        offset: u64,
        output: &mut [u8],
    ) -> Result<usize, Fat32Error> {
        let (mut cluster, size, directory) = self.find_entry(path)?;
        if directory {
            return Err(Fat32Error::DirectoryExpected);
        }
        let offset = usize::try_from(offset).map_err(|_| Fat32Error::InvalidBuffer)?;
        if offset >= size as usize || output.is_empty() {
            return Ok(0);
        }
        let cluster_bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
        let mut skip_clusters = offset / cluster_bytes;
        while skip_clusters > 0 {
            cluster = self.read_fat(cluster)?;
            if cluster < 2 || cluster >= 0x0fff_ff8 {
                return Err(Fat32Error::CorruptFat);
            }
            skip_clusters -= 1;
        }
        let mut remaining = (size as usize - offset).min(output.len());
        let mut cluster_offset = offset % cluster_bytes;
        let mut copied = 0usize;
        let mut visited = 0u32;
        while remaining > 0 {
            if cluster < 2 || cluster > self.cluster_count + 1 || visited > self.cluster_count {
                return Err(Fat32Error::CorruptFat);
            }
            let mut buffer = [0u8; 32768];
            if cluster_bytes > buffer.len() {
                return Err(Fat32Error::InvalidBuffer);
            }
            self.read_cluster(cluster, &mut buffer[..cluster_bytes])?;
            let take = remaining.min(cluster_bytes - cluster_offset);
            output[copied..copied + take]
                .copy_from_slice(&buffer[cluster_offset..cluster_offset + take]);
            copied += take;
            remaining -= take;
            cluster_offset = 0;
            visited += 1;
            if remaining > 0 {
                cluster = self.read_fat(cluster)?;
            }
        }
        Ok(copied)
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
            let parent_cluster = self.resolve_directory(parent)?;
            let cluster = if data.is_empty() {
                0
            } else {
                self.write_cluster_chain(data)?
            };
            if let Err(error) =
                self.add_directory_entry(parent_cluster, name, false, cluster, data.len() as u32)
            {
                if cluster >= 2 {
                    let _ = self.free_cluster_chain(cluster);
                }
                return Err(error);
            }
            Ok(())
        })();
        self.flush_after_mutation(result)
    }

    pub fn delete_file(&mut self, path: &str) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let result = (|| {
            let entry = self.find_directory_entry(path)?;
            let cluster = entry.cluster;
            let directory = entry.directory;
            if directory {
                return Err(Fat32Error::DirectoryExpected);
            }
            let (parent, _) = split_path(path)?;
            let parent_cluster = self.resolve_directory(parent)?;
            self.mark_directory_entry_deleted(parent_cluster, &entry.short_name)?;
            if cluster >= 2 {
                self.free_cluster_chain(cluster)?;
            }
            Ok(())
        })();
        self.flush_after_mutation(result)
    }

    pub fn write_file(&mut self, path: &str, data: &[u8]) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let result = (|| {
            if data.len() > u32::MAX as usize {
                return Err(Fat32Error::InvalidBuffer);
            }
            let (old_cluster, _, directory) = self.find_entry(path)?;
            if directory {
                return Err(Fat32Error::DirectoryExpected);
            }
            let new_cluster = if data.is_empty() {
                0
            } else {
                self.write_cluster_chain(data)?
            };
            if let Err(error) = self.update_directory_entry(path, new_cluster, data.len() as u32) {
                if new_cluster >= 2 {
                    let _ = self.free_cluster_chain(new_cluster);
                }
                return Err(error);
            }
            self.device.flush()?;
            if old_cluster >= 2 {
                self.free_cluster_chain(old_cluster)?;
                self.device.flush()?;
            }
            Ok(())
        })();
        result
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let result = (|| {
            let old_entry = self.find_directory_entry(from)?;
            self.ensure_path_absent(to)?;
            let (from_parent, _) = split_path(from)?;
            let (to_parent, to_name) = split_path(to)?;
            if !from_parent.eq_ignore_ascii_case(to_parent) {
                return Err(Fat32Error::InvalidName);
            }
            let parent = self.resolve_directory(from_parent)?;
            self.add_directory_entry(
                parent,
                to_name,
                old_entry.directory,
                old_entry.cluster,
                old_entry.size,
            )?;
            self.mark_directory_entry_deleted(parent, &old_entry.short_name)?;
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
            let parent_cluster = self.resolve_directory(parent)?;
            let cluster = self.allocate_cluster()?;
            if let Err(error) = self.initialize_directory_cluster(cluster, parent_cluster) {
                let _ = self.free_cluster_chain(cluster);
                return Err(error);
            }
            if let Err(error) = self.add_directory_entry(parent_cluster, name, true, cluster, 0) {
                let _ = self.free_cluster_chain(cluster);
                return Err(error);
            }
            Ok(())
        })();
        self.flush_after_mutation(result)
    }

    pub fn delete_directory(&mut self, path: &str) -> Result<(), Fat32Error> {
        if self.read_only {
            return Err(Fat32Error::ReadOnly);
        }
        let result = (|| {
            let (cluster, _, directory) = self.find_entry(path)?;
            if !directory {
                return Err(Fat32Error::DirectoryExpected);
            }
            let mut entries = [None; 64];
            self.collect_directory(cluster, &mut entries, 0)?;
            if entries.iter().any(Option::is_some) {
                return Err(Fat32Error::NotEmpty);
            }
            let (parent, _) = split_path(path)?;
            let parent_cluster = self.resolve_directory(parent)?;
            let entry = self.find_directory_entry(path)?;
            self.mark_directory_entry_deleted(parent_cluster, &entry.short_name)?;
            self.free_cluster_chain(cluster)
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
        let mut lfn = LfnState::new();
        let mut current = cluster;
        let mut visited = 0u32;
        loop {
            if current >= 0x0fff_ff8 {
                break;
            }
            if current < 2 || current > self.cluster_count + 1 || visited > self.cluster_count {
                return Err(Fat32Error::CorruptFat);
            }
            visited += 1;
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
                    lfn.reset();
                    continue;
                }
                let attribute = entry[11];
                if attribute == 0x0f {
                    lfn.consume(entry);
                    continue;
                }
                if attribute & 0x08 != 0 {
                    lfn.reset();
                    continue;
                }
                let short_name = parse_83_name(entry);
                let long_name = lfn.decode(entry);
                lfn.reset();
                let (name, name_len) = if let Some(long_name) = long_name {
                    long_name
                } else {
                    let mut bytes = [0u8; FAT32_MAX_NAME];
                    let len = short_name.len;
                    bytes[..len].copy_from_slice(&short_name.bytes[..len]);
                    (bytes, len as u16)
                };
                if short_name.is_dot {
                    continue;
                }
                if output_index < entries.len() {
                    entries[output_index] = Some(Fat32Entry {
                        name,
                        name_len,
                        short_name: entry[..11].try_into().unwrap_or([0; 11]),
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
        if path
            .split('/')
            .any(|component| matches!(component, "." | ".."))
        {
            return Err(Fat32Error::InvalidName);
        }
        let mut cluster = self.root_cluster;
        for component in path[1..].split('/').filter(|part| !part.is_empty()) {
            let mut entries = [None; 64];
            self.collect_directory(cluster, &mut entries, 0)?;
            let mut found = None;
            for entry in entries.iter().flatten() {
                let long_name_matches = entry
                    .name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(component));
                let short_name = parse_83_name(&entry.short_name);
                let short_name_matches = core::str::from_utf8(&short_name.bytes[..short_name.len])
                    .is_ok_and(|name| name.eq_ignore_ascii_case(component));
                if (long_name_matches || short_name_matches) && entry.directory {
                    found = Some(entry.cluster);
                    break;
                }
            }
            cluster = found.ok_or(Fat32Error::NotFound)?;
        }
        Ok(cluster)
    }

    fn find_entry(&mut self, path: &str) -> Result<(u32, u32, bool), Fat32Error> {
        let entry = self.find_directory_entry(path)?;
        Ok((entry.cluster, entry.size, entry.directory))
    }

    fn find_directory_entry(&mut self, path: &str) -> Result<Fat32Entry, Fat32Error> {
        let (parent, name) = split_path(path)?;
        let parent_cluster = self.resolve_directory(parent)?;
        let mut entries = [None; 64];
        self.collect_directory(parent_cluster, &mut entries, 0)?;
        for entry in entries.iter().flatten() {
            let long_matches = entry
                .name()
                .is_some_and(|entry_name| entry_name.eq_ignore_ascii_case(name));
            let short = parse_83_name(&entry.short_name);
            let short_matches = core::str::from_utf8(&short.bytes[..short.len])
                .is_ok_and(|entry_name| entry_name.eq_ignore_ascii_case(name));
            if long_matches || short_matches {
                return Ok(*entry);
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
        let value = read_u32(&sector, fat_offset).ok_or(Fat32Error::CorruptFat)? & 0x0fff_ffff;
        if value == 0 || value >= 0x0fff_fff8 || value >= 2 && value <= self.cluster_count + 1 {
            Ok(value)
        } else {
            Err(Fat32Error::CorruptFat)
        }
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
        let result = (|| {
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
                    if let Err(error) = self.write_fat(current, next) {
                        let _ = self.free_cluster_chain(next);
                        return Err(error);
                    }
                    current = next;
                } else {
                    self.write_fat(current, 0x0fff_ffff)?;
                }
            }
            Ok(first)
        })();
        if result.is_err() {
            let _ = self.free_cluster_chain(first);
        }
        result
    }

    fn free_cluster_chain(&mut self, cluster: u32) -> Result<(), Fat32Error> {
        let mut current = cluster;
        let mut chain_length = 0u32;
        loop {
            if current >= 0x0fff_fff8 {
                break;
            }
            if current < 2 || current > self.cluster_count + 1 {
                return Err(Fat32Error::CorruptFat);
            }
            let next = self.read_fat(current)?;
            if next == 0 {
                return Err(Fat32Error::CorruptFat);
            }
            current = next;
            chain_length += 1;
            if chain_length > self.cluster_count {
                return Err(Fat32Error::CorruptFat);
            }
        }
        current = cluster;
        for _ in 0..chain_length {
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
        let (short, needs_lfn) = self.short_name_for(parent_cluster, name)?;
        let mut records = [[0u8; DIRECTORY_ENTRY_SIZE]; 21];
        let lfn_count = if needs_lfn {
            let (units, unit_count) = encode_lfn_name(name)?;
            let count = unit_count.div_ceil(13);
            let checksum = lfn_checksum(&short);
            for ordinal in (1..=count).rev() {
                let record = &mut records[count - ordinal];
                record[0] = ordinal as u8 | if ordinal == count { 0x40 } else { 0 };
                record[11] = 0x0f;
                record[12] = 0;
                record[13] = checksum;
                record[26..28].copy_from_slice(&0u16.to_le_bytes());
                let base = (ordinal - 1) * 13;
                let offsets = [1usize, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
                for (index, offset) in offsets.into_iter().enumerate() {
                    let unit_index = base + index;
                    let unit = if unit_index < unit_count {
                        units[unit_index]
                    } else if unit_index == unit_count && unit_count < FAT32_MAX_UTF16_NAME {
                        0
                    } else {
                        0xffff
                    };
                    record[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
                }
            }
            count
        } else {
            0
        };
        let short_record = &mut records[lfn_count];
        short_record[..11].copy_from_slice(&short);
        short_record[11] = if directory { 0x10 } else { 0x20 };
        short_record[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
        short_record[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        short_record[28..32].copy_from_slice(&size.to_le_bytes());
        self.write_directory_records(parent_cluster, &records[..lfn_count + 1])
    }

    fn short_name_for(
        &mut self,
        parent_cluster: u32,
        name: &str,
    ) -> Result<([u8; 11], bool), Fat32Error> {
        if let Some(short) = encode_83_name(name) {
            let parsed = parse_83_name(&{
                let mut entry = [0u8; DIRECTORY_ENTRY_SIZE];
                entry[..11].copy_from_slice(&short);
                entry
            });
            if parsed.bytes[..parsed.len] == *name.as_bytes() {
                return Ok((short, false));
            }
        }
        let mut stem = [b' '; 6];
        let mut stem_len = 0usize;
        let extension = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        let mut ext = [b' '; 3];
        let mut ext_len = 0usize;
        for byte in name
            .rsplit_once('.')
            .map(|(base, _)| base)
            .unwrap_or(name)
            .bytes()
        {
            if byte.is_ascii_alphanumeric() && stem_len < stem.len() {
                stem[stem_len] = byte.to_ascii_uppercase();
                stem_len += 1;
            }
        }
        for byte in extension.bytes() {
            if byte.is_ascii_alphanumeric() && ext_len < ext.len() {
                ext[ext_len] = byte.to_ascii_uppercase();
                ext_len += 1;
            }
        }
        if stem_len == 0 {
            stem[..4].copy_from_slice(b"FILE");
            stem_len = 4;
        }
        for suffix in 1..=999_999u32 {
            let mut digits = [0u8; 6];
            let mut digits_len = 0usize;
            let mut remaining = suffix;
            while remaining != 0 {
                digits[digits_len] = b'0' + (remaining % 10) as u8;
                digits_len += 1;
                remaining /= 10;
            }
            digits[..digits_len].reverse();
            let mut short = [b' '; 11];
            let prefix_len = stem_len.min(7usize.saturating_sub(digits_len));
            short[..prefix_len].copy_from_slice(&stem[..prefix_len]);
            short[prefix_len] = b'~';
            short[prefix_len + 1..prefix_len + 1 + digits_len]
                .copy_from_slice(&digits[..digits_len]);
            short[8..8 + ext_len].copy_from_slice(&ext[..ext_len]);
            if !self.short_name_exists(parent_cluster, &short)? {
                return Ok((short, true));
            }
        }
        Err(Fat32Error::CapacityReached)
    }

    fn short_name_exists(
        &mut self,
        parent_cluster: u32,
        short_name: &[u8; 11],
    ) -> Result<bool, Fat32Error> {
        let mut current = parent_cluster;
        let mut visited = 0u32;
        loop {
            if current < 2 || current > self.cluster_count + 1 || visited >= self.cluster_count {
                return Err(Fat32Error::CorruptFat);
            }
            visited += 1;
            let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
            let mut buffer = [0u8; 32768];
            self.read_cluster(current, &mut buffer[..bytes])?;
            for entry in buffer[..bytes].chunks_exact(DIRECTORY_ENTRY_SIZE) {
                if entry[0] == 0 {
                    return Ok(false);
                }
                if entry[0] != 0xe5 && entry[11] != 0x0f && entry[..11] == short_name[..] {
                    return Ok(true);
                }
            }
            current = self.read_fat(current)?;
            if current >= 0x0fff_ff8 {
                return Ok(false);
            }
        }
    }

    fn write_directory_records(
        &mut self,
        parent_cluster: u32,
        records: &[[u8; DIRECTORY_ENTRY_SIZE]],
    ) -> Result<(), Fat32Error> {
        let mut slots = [[0u32; 2]; 21];
        let mut found = 0usize;
        let mut current = parent_cluster;
        let mut visited = 0u32;
        let mut end_seen = false;
        loop {
            if current < 2 || current > self.cluster_count + 1 || visited >= self.cluster_count {
                return Err(Fat32Error::CorruptFat);
            }
            visited += 1;
            let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
            let mut buffer = [0u8; 32768];
            self.read_cluster(current, &mut buffer[..bytes])?;
            for offset in (0..bytes).step_by(DIRECTORY_ENTRY_SIZE) {
                let marker = buffer[offset];
                end_seen |= marker == 0;
                if marker == 0xe5 || end_seen {
                    slots[found] = [current, offset as u32];
                    found += 1;
                    if found == records.len() {
                        for (index, (slot, record)) in
                            slots[..found].iter().zip(records).enumerate()
                        {
                            if let Err(error) =
                                self.write_directory_slot(slot[0], slot[1] as usize, record)
                            {
                                for written in &slots[..=index] {
                                    let mut deleted = [0u8; DIRECTORY_ENTRY_SIZE];
                                    deleted[0] = 0xe5;
                                    let _ = self.write_directory_slot(
                                        written[0],
                                        written[1] as usize,
                                        &deleted,
                                    );
                                }
                                return Err(error);
                            }
                        }
                        return Ok(());
                    }
                } else {
                    found = 0;
                }
            }
            let next = self.read_fat(current)?;
            if next >= 0x0fff_ff8 {
                if found == 0 {
                    let new_cluster = self.allocate_cluster()?;
                    if let Err(error) = self.zero_cluster(new_cluster) {
                        let _ = self.free_cluster_chain(new_cluster);
                        return Err(error);
                    }
                    if let Err(error) = self.write_fat(current, new_cluster) {
                        let _ = self.free_cluster_chain(new_cluster);
                        return Err(error);
                    }
                    current = new_cluster;
                    continue;
                }
                let new_cluster = self.allocate_cluster()?;
                if let Err(error) = self.zero_cluster(new_cluster) {
                    let _ = self.free_cluster_chain(new_cluster);
                    return Err(error);
                }
                if let Err(error) = self.write_fat(current, new_cluster) {
                    let _ = self.free_cluster_chain(new_cluster);
                    return Err(error);
                }
                current = new_cluster;
            } else {
                current = next;
            }
        }
    }

    fn write_directory_slot(
        &mut self,
        cluster: u32,
        offset: usize,
        entry: &[u8; DIRECTORY_ENTRY_SIZE],
    ) -> Result<(), Fat32Error> {
        let byte_offset = offset;
        let sector_index = byte_offset / self.sector_size as usize;
        let sector_offset = byte_offset % self.sector_size as usize;
        let lba = self
            .cluster_lba(cluster)?
            .checked_add(sector_index as u64)
            .ok_or(Fat32Error::InvalidGeometry)?;
        let mut sector = [0u8; 512];
        self.device.read_blocks(lba, &mut sector)?;
        sector[sector_offset..sector_offset + DIRECTORY_ENTRY_SIZE].copy_from_slice(entry);
        self.device.write_blocks(lba, &sector)?;
        Ok(())
    }

    fn mark_directory_entry_deleted(
        &mut self,
        parent_cluster: u32,
        short_name: &[u8; 11],
    ) -> Result<(), Fat32Error> {
        let mut current = parent_cluster;
        let mut visited = 0u32;
        let mut lfn_slots = [[0u32; 2]; 20];
        let mut lfn_count = 0usize;
        let mut lfn_expected = 0u8;
        let mut lfn_checksum_value = 0u8;
        loop {
            if current >= 0x0fff_fff8 {
                break;
            }
            if current < 2 || current > self.cluster_count + 1 || visited > self.cluster_count {
                return Err(Fat32Error::CorruptFat);
            }
            visited += 1;
            let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
            let mut buffer = [0u8; 32768];
            if bytes > buffer.len() {
                return Err(Fat32Error::InvalidBuffer);
            }
            self.read_cluster(current, &mut buffer[..bytes])?;
            for offset in (0..bytes).step_by(DIRECTORY_ENTRY_SIZE) {
                let entry = &mut buffer[offset..offset + DIRECTORY_ENTRY_SIZE];
                if entry[0] == 0 {
                    return Err(Fat32Error::NotFound);
                }
                if entry[0] == 0xe5 {
                    lfn_count = 0;
                    lfn_expected = 0;
                    continue;
                }
                if entry[11] == 0x0f {
                    let ordinal = entry[0] & 0x1f;
                    if entry[0] & 0x40 != 0 {
                        lfn_count = 0;
                        lfn_expected = ordinal;
                        lfn_checksum_value = entry[13];
                    }
                    if ordinal == lfn_expected
                        && lfn_count < lfn_slots.len()
                        && entry[12] == 0
                        && read_u16(entry, 26) == Some(0)
                        && entry[13] == lfn_checksum_value
                    {
                        lfn_slots[lfn_count] = [current, offset as u32];
                        lfn_count += 1;
                        lfn_expected = lfn_expected.saturating_sub(1);
                    } else {
                        lfn_count = 0;
                        lfn_expected = 0;
                    }
                    continue;
                }
                if &entry[..11] == short_name {
                    entry[0] = 0xe5;
                    let lba = self.cluster_lba(current)?;
                    for sector in 0..self.sectors_per_cluster as usize {
                        let start = sector * self.sector_size as usize;
                        self.device.write_blocks(
                            lba + sector as u64,
                            &buffer[start..start + self.sector_size as usize],
                        )?;
                    }
                    if lfn_expected == 0
                        && lfn_count > 0
                        && lfn_checksum(short_name) == lfn_checksum_value
                    {
                        for slot in &lfn_slots[..lfn_count] {
                            let mut deleted = [0u8; DIRECTORY_ENTRY_SIZE];
                            deleted[0] = 0xe5;
                            self.write_directory_slot(slot[0], slot[1] as usize, &deleted)?;
                        }
                    }
                    return Ok(());
                }
                lfn_count = 0;
                lfn_expected = 0;
            }
            current = self.read_fat(current)?;
        }
        Err(Fat32Error::NotFound)
    }

    fn update_directory_entry(
        &mut self,
        path: &str,
        cluster: u32,
        size: u32,
    ) -> Result<(), Fat32Error> {
        let (parent, _) = split_path(path)?;
        let short = self.find_directory_entry(path)?.short_name;
        let parent_cluster = self.resolve_directory(parent)?;
        let mut current = parent_cluster;
        let mut visited = 0u32;
        loop {
            if current >= 0x0fff_fff8 {
                return Err(Fat32Error::NotFound);
            }
            if current < 2 || current > self.cluster_count + 1 || visited > self.cluster_count {
                return Err(Fat32Error::CorruptFat);
            }
            visited += 1;
            let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
            let mut buffer = [0u8; 32768];
            if bytes > buffer.len() {
                return Err(Fat32Error::InvalidBuffer);
            }
            self.read_cluster(current, &mut buffer[..bytes])?;
            for entry in buffer[..bytes].chunks_exact_mut(DIRECTORY_ENTRY_SIZE) {
                if entry[0] == 0x00 {
                    return Err(Fat32Error::NotFound);
                }
                if entry[0] != 0xe5 && entry[..11] == short {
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
            current = self.read_fat(current)?;
        }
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

    fn zero_cluster(&mut self, cluster: u32) -> Result<(), Fat32Error> {
        let bytes = self.sectors_per_cluster as usize * self.sector_size as usize;
        let zeroes = [0u8; 32768];
        if bytes > zeroes.len() {
            return Err(Fat32Error::InvalidBuffer);
        }
        let lba = self.cluster_lba(cluster)?;
        for sector in 0..self.sectors_per_cluster as usize {
            let start = sector * self.sector_size as usize;
            self.device.write_blocks(
                lba + sector as u64,
                &zeroes[start..start + self.sector_size as usize],
            )?;
        }
        Ok(())
    }
}

fn split_path(path: &str) -> Result<(&str, &str), Fat32Error> {
    if path
        .split('/')
        .any(|component| matches!(component, "." | ".."))
    {
        return Err(Fat32Error::InvalidName);
    }
    if !path.starts_with('/') || path.len() < 2 {
        return Err(Fat32Error::InvalidName);
    }
    let path = path.trim_end_matches('/');
    let index = path.rfind('/').ok_or(Fat32Error::InvalidName)?;
    let parent = if index == 0 { "/" } else { &path[..index] };
    let name = &path[index + 1..];
    if name.is_empty()
        || name.len() > FAT32_MAX_NAME
        || name.encode_utf16().count() > FAT32_MAX_UTF16_NAME
        || name.contains(['/', '\\'])
        || name.ends_with(' ')
        || name.ends_with('.')
    {
        return Err(Fat32Error::InvalidName);
    }
    Ok((parent, name))
}

fn encode_lfn_name(name: &str) -> Result<([u16; FAT32_MAX_UTF16_NAME], usize), Fat32Error> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with([' ', '.'])
        || name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
    {
        return Err(Fat32Error::InvalidName);
    }
    let mut units = [0u16; FAT32_MAX_UTF16_NAME];
    let mut length = 0usize;
    for unit in name.encode_utf16() {
        if length == units.len() {
            return Err(Fat32Error::InvalidName);
        }
        units[length] = unit;
        length += 1;
    }
    if length == 0 {
        return Err(Fat32Error::InvalidName);
    }
    Ok((units, length))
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

struct LfnState {
    units: [u16; FAT32_MAX_UTF16_NAME + 5],
    expected_ordinal: u8,
    entry_count: u8,
    checksum: u8,
    valid: bool,
}

impl LfnState {
    const fn new() -> Self {
        Self {
            units: [0xffff; FAT32_MAX_UTF16_NAME + 5],
            expected_ordinal: 0,
            entry_count: 0,
            checksum: 0,
            valid: false,
        }
    }

    fn reset(&mut self) {
        self.expected_ordinal = 0;
        self.entry_count = 0;
        self.checksum = 0;
        self.valid = false;
    }

    fn consume(&mut self, entry: &[u8]) {
        if entry.len() != DIRECTORY_ENTRY_SIZE {
            self.reset();
            return;
        }
        let ordinal_flags = entry[0];
        let ordinal = ordinal_flags & 0x1f;
        let is_last = ordinal_flags & 0x40 != 0;
        if ordinal_flags & 0xa0 != 0 || !(1..=20).contains(&ordinal) {
            self.reset();
            return;
        }
        if is_last {
            self.reset();
            self.valid = true;
            self.expected_ordinal = ordinal;
            self.entry_count = ordinal;
            self.checksum = entry[13];
        }
        if !self.valid
            || self.expected_ordinal != ordinal
            || entry[11] != 0x0f
            || entry[12] != 0
            || entry[13] != self.checksum
            || read_u16(entry, 26) != Some(0)
        {
            self.reset();
            return;
        }
        let base = (ordinal as usize - 1) * 13;
        let offsets = [1usize, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
        for (index, offset) in offsets.into_iter().enumerate() {
            self.units[base + index] = read_u16(entry, offset).unwrap_or(0xffff);
        }
        self.expected_ordinal -= 1;
    }

    fn decode(&self, short_entry: &[u8]) -> Option<([u8; FAT32_MAX_NAME], u16)> {
        if !self.valid
            || self.expected_ordinal != 0
            || self.entry_count == 0
            || short_entry.len() < 11
            || lfn_checksum(&short_entry[..11]) != self.checksum
        {
            return None;
        }
        let stored_units = self.entry_count as usize * 13;
        let terminator = self.units[..stored_units]
            .iter()
            .position(|unit| *unit == 0);
        if terminator.is_some_and(|position| position >= FAT32_MAX_UTF16_NAME) {
            return None;
        }
        let unit_count = terminator.unwrap_or(stored_units.min(FAT32_MAX_UTF16_NAME));
        if unit_count == 0 || unit_count > FAT32_MAX_UTF16_NAME {
            return None;
        }
        if let Some(terminator) = terminator {
            if self.units[terminator + 1..stored_units]
                .iter()
                .any(|unit| *unit != 0xffff)
            {
                return None;
            }
        } else if self.units[unit_count..stored_units]
            .iter()
            .any(|unit| *unit != 0xffff)
        {
            return None;
        }

        let mut output = [0u8; FAT32_MAX_NAME];
        let mut byte_count = 0usize;
        let mut index = 0usize;
        while index < unit_count {
            let first = self.units[index];
            if first == 0 || first == 0xffff {
                return None;
            }
            let scalar = if (0xd800..=0xdbff).contains(&first) {
                let second = *self.units.get(index + 1)?;
                if !(0xdc00..=0xdfff).contains(&second) {
                    return None;
                }
                index += 1;
                0x1_0000 + (((first as u32 - 0xd800) << 10) | (second as u32 - 0xdc00))
            } else if (0xdc00..=0xdfff).contains(&first) {
                return None;
            } else {
                first as u32
            };
            let character = char::from_u32(scalar)?;
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                return None;
            }
            let mut encoded = [0u8; 4];
            let encoded = character.encode_utf8(&mut encoded).as_bytes();
            let end = byte_count.checked_add(encoded.len())?;
            if end > output.len() {
                return None;
            }
            output[byte_count..end].copy_from_slice(encoded);
            byte_count = end;
            index += 1;
        }
        Some((output, u16::try_from(byte_count).ok()?))
    }
}

fn lfn_checksum(short_name: &[u8]) -> u8 {
    short_name.iter().fold(0u8, |checksum, byte| {
        checksum.rotate_right(1).wrapping_add(*byte)
    })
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
    use crate::storage::vfs::{Fat32VfsFilesystem, VfsFilesystem};

    struct MemoryDisk {
        bytes: Vec<u8>,
        flush_count: usize,
        writes_until_failure: Option<usize>,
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
            if self.writes_until_failure == Some(0) {
                self.writes_until_failure = None;
                return Err(DeviceError::IoFailure);
            }
            if let Some(remaining) = &mut self.writes_until_failure {
                *remaining -= 1;
            }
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
            writes_until_failure: None,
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
            .any(|entry| entry.name() == Some("hello.txt")));
        let mut output = [0u8; 32];
        assert_eq!(volume.read_file("/hello.txt", &mut output).unwrap(), 11);
        assert_eq!(&output[..11], b"Hello NepOS");
        volume.delete_file("/hello.txt").unwrap();
        assert_eq!(volume.find_entry("/hello.txt"), Err(Fat32Error::NotFound));
    }

    #[test]
    fn ranged_reads_and_empty_directory_deletion_use_disk_metadata() {
        let mut disk = make_fat32_disk();
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        volume.create_directory("/docs").unwrap();
        volume
            .create_file("/docs/readme.txt", &[0x5a; 900])
            .unwrap();
        assert_eq!(volume.delete_directory("/docs"), Err(Fat32Error::NotEmpty));
        let mut range = [0u8; 16];
        assert_eq!(
            volume
                .read_file_range("/docs/readme.txt", 510, &mut range)
                .unwrap(),
            range.len()
        );
        assert_eq!(range, [0x5a; 16]);
        volume.delete_file("/docs/readme.txt").unwrap();
        volume.delete_directory("/docs").unwrap();
        assert_eq!(volume.find_entry("/docs"), Err(Fat32Error::NotFound));
    }

    #[test]
    fn mount_rejects_an_unallocated_root_cluster() {
        let mut disk = make_fat32_disk();
        disk.bytes[512 + 8..512 + 12].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(
            Fat32Volume::mount(&mut disk, 0, true).err(),
            Some(Fat32Error::CorruptFat)
        );
    }

    #[test]
    fn disk_backed_fat32_vfs_supports_file_and_directory_lifecycle() {
        let mut disk = make_fat32_disk();
        disk.bytes.resize(16_384 * 512, 0);
        let mut filesystem = Fat32VfsFilesystem::new(&mut disk, 7, 0);
        let info = filesystem.mount(7, false).unwrap();
        assert_eq!(info.capacity_bytes, 8192 * 512);
        assert!(info.capacity_bytes > info.free_bytes);
        filesystem.mkdir("/users", None).unwrap();
        filesystem
            .create("/users/profile.txt", None, false)
            .unwrap();

        let (handle, metadata) = filesystem.open("/users/profile.txt", true).unwrap();
        assert_eq!(metadata.kind, crate::storage::vfs::FileType::File);
        let payload = b"persisted through the VFS";
        assert_eq!(filesystem.write(handle, 0, payload), Ok(payload.len()));
        filesystem.close(handle).unwrap();

        let (handle, _) = filesystem.open("/users/profile.txt", false).unwrap();
        let mut output = [0; 64];
        let bytes_read = filesystem.read(handle, 0, &mut output).unwrap();
        assert_eq!(&output[..bytes_read], payload);
        filesystem.close(handle).unwrap();
        let (items, count) = filesystem.list("/users").unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            core::str::from_utf8(&items[0].unwrap()[..11]).unwrap(),
            "profile.txt"
        );

        filesystem
            .rename("/users/profile.txt", "/users/renamed.txt")
            .unwrap();
        filesystem.remove("/users/renamed.txt").unwrap();
        filesystem.remove("/users").unwrap();
        filesystem.unmount().unwrap();

        let mut remounted = Fat32Volume::mount(&mut disk, 0, true).unwrap();
        assert_eq!(
            remounted
                .list_directory("/")
                .unwrap()
                .iter()
                .flatten()
                .count(),
            0
        );
    }

    #[test]
    fn vfs_directory_listing_preserves_utf8_names_beyond_old_limit() {
        let mut disk = make_fat32_disk();
        let name = "é".repeat(40);
        let path = std::format!("/{name}");
        let mut filesystem = Fat32VfsFilesystem::new(&mut disk, 9, 0);
        filesystem.mount(9, false).unwrap();
        filesystem.create(&path, None, false).unwrap();
        let (entries, count) = filesystem.list("/").unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            core::str::from_utf8(&entries[0].unwrap()[..name.len()]).unwrap(),
            name
        );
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

    #[test]
    fn bounded_mount_rejects_a_volume_larger_than_its_partition() {
        let mut disk = make_fat32_disk();
        assert_eq!(
            Fat32Volume::mount_bounded(&mut disk, 0, 8191, true).err(),
            Some(Fat32Error::InvalidGeometry)
        );
    }

    #[test]
    fn unicode_long_names_round_trip_and_support_rename_and_delete() {
        let mut disk = make_fat32_disk();
        let name = "/Résumé 📁 note.txt";
        let renamed = "/renamed 世界.txt";
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            volume
                .create_directory("/A very long Unicode directory 字")
                .unwrap();
            let alias = parse_83_name(
                &volume
                    .find_directory_entry("/A very long Unicode directory 字")
                    .unwrap()
                    .short_name,
            );
            let short_directory = core::str::from_utf8(&alias.bytes[..alias.len])
                .unwrap()
                .to_string();
            volume
                .create_file(&format!("/{short_directory}/child.txt"), b"short alias")
                .unwrap();
            volume
                .delete_file("/A very long Unicode directory 字/child.txt")
                .unwrap();
            volume
                .delete_directory("/A very long Unicode directory 字")
                .unwrap();
            volume.create_file(name, b"unicode file").unwrap();
            assert_eq!(volume.metadata(name).unwrap().name(), Some(&name[1..]));
            volume.rename(name, renamed).unwrap();
            let mut output = [0; 32];
            let length = volume.read_file(renamed, &mut output).unwrap();
            assert_eq!(&output[..length], b"unicode file");
            volume.delete_file(renamed).unwrap();
            assert_eq!(volume.metadata(renamed), Err(Fat32Error::NotFound));
            assert_eq!(
                volume.create_file("/dir/../escape.txt", b"blocked"),
                Err(Fat32Error::InvalidName)
            );
        }
        let mut remounted = Fat32Volume::mount(&mut disk, 0, true).unwrap();
        assert!(remounted
            .list_directory("/")
            .unwrap()
            .iter()
            .all(Option::is_none));
    }

    #[test]
    fn maximum_length_name_expands_directory_and_survives_remount() {
        let mut disk = make_fat32_disk();
        let name = std::format!("/{}", "a".repeat(FAT32_MAX_UTF16_NAME));
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            volume.create_file(&name, b"max-name").unwrap();
            assert_eq!(volume.metadata(&name).unwrap().name_len, 255);
            assert!(volume.read_fat(volume.root_cluster).unwrap() < 0x0fff_ff8);
        }
        let mut remounted = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        let mut output = [0; 16];
        let length = remounted.read_file(&name, &mut output).unwrap();
        assert_eq!(&output[..length], b"max-name");
    }

    #[test]
    fn malformed_lfn_checksum_and_ordinal_fall_back_to_the_short_name() {
        for corrupt_ordinal in [false, true] {
            let mut disk = make_fat32_disk();
            let name = "/A mixed-case résumé filename.txt";
            {
                let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
                volume.create_file(name, b"fallback").unwrap();
            }
            let lfn = 65 * 512;
            if corrupt_ordinal {
                disk.bytes[lfn] = 0x61;
            } else {
                disk.bytes[lfn + 13] ^= 1;
            }
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            let entries = volume.list_directory("/").unwrap();
            let fallback = entries.iter().flatten().next().unwrap().name().unwrap();
            assert_ne!(fallback, &name[1..]);
            let mut output = [0; 16];
            let length = volume
                .read_file(&format!("/{fallback}"), &mut output)
                .unwrap();
            assert_eq!(&output[..length], b"fallback");
        }
    }

    #[test]
    fn failed_file_creation_releases_its_data_clusters() {
        let mut disk = make_fat32_disk();
        let free_before = {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            volume.free_cluster_count().unwrap()
        };
        disk.writes_until_failure = Some(3);
        {
            let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
            assert_eq!(
                volume.create_file("/failed long name.txt", b"allocated data"),
                Err(Fat32Error::Device(DeviceError::IoFailure))
            );
        }
        let mut volume = Fat32Volume::mount(&mut disk, 0, false).unwrap();
        assert_eq!(volume.free_cluster_count().unwrap(), free_before);
        assert_eq!(
            volume.metadata("/failed long name.txt"),
            Err(Fat32Error::NotFound)
        );
    }
}
