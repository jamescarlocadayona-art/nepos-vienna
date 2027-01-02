use crate::devices::{BlockDevice, StorageInfo};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockDeviceStatus {
    Present,
    Removed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockRegistryError {
    InvalidId,
    DuplicateId,
    CapacityReached,
    NotFound,
    OutOfRange,
    InvalidBuffer,
    ReadOnly,
    DeviceError(crate::devices::DeviceError),
}

impl From<crate::devices::DeviceError> for BlockRegistryError {
    fn from(error: crate::devices::DeviceError) -> Self {
        Self::DeviceError(error)
    }
}

#[derive(Clone, Copy)]
pub struct RegisteredBlockDevice {
    pub id: u32,
    pub status: BlockDeviceStatus,
    pub read_only: bool,
    pub info: StorageInfo,
}

pub struct BlockDeviceRegistry<const LIMIT: usize> {
    devices: [Option<(u32, &'static mut dyn BlockDevice)>; LIMIT],
    records: [Option<RegisteredBlockDevice>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> BlockDeviceRegistry<LIMIT> {
    pub const fn new() -> Self {
        Self {
            devices: [const { None }; LIMIT],
            records: [None; LIMIT],
            count: 0,
        }
    }

    pub fn register(
        &mut self,
        id: u32,
        device: &'static mut dyn BlockDevice,
    ) -> Result<StorageInfo, BlockRegistryError> {
        self.register_with_mode(id, device, false)
    }

    pub fn register_with_mode(
        &mut self,
        id: u32,
        device: &'static mut dyn BlockDevice,
        read_only: bool,
    ) -> Result<StorageInfo, BlockRegistryError> {
        if id == 0 {
            return Err(BlockRegistryError::InvalidId);
        }
        if self.records[..self.count]
            .iter()
            .flatten()
            .any(|entry| entry.id == id && entry.status == BlockDeviceStatus::Present)
        {
            return Err(BlockRegistryError::DuplicateId);
        }
        let index = self.records[..self.count]
            .iter()
            .position(|entry| {
                entry.is_none_or(|record| record.status == BlockDeviceStatus::Removed)
            })
            .or_else(|| (self.count < LIMIT).then_some(self.count))
            .ok_or(BlockRegistryError::CapacityReached)?;
        let info = device.identify()?;
        if info.block_size == 0 || info.block_count == 0 {
            return Err(BlockRegistryError::InvalidBuffer);
        }
        self.devices[index] = Some((id, device));
        self.records[index] = Some(RegisteredBlockDevice {
            id,
            status: BlockDeviceStatus::Present,
            read_only,
            info,
        });
        self.count = self.count.max(index + 1);
        Ok(info)
    }

    pub fn device(&self, id: u32) -> Option<RegisteredBlockDevice> {
        self.records[..self.count]
            .iter()
            .flatten()
            .find(|entry| entry.id == id)
            .copied()
    }

    pub fn devices(&self) -> impl Iterator<Item = RegisteredBlockDevice> + '_ {
        self.records[..self.count].iter().flatten().copied()
    }

    pub fn read(&mut self, id: u32, lba: u64, buffer: &mut [u8]) -> Result<(), BlockRegistryError> {
        let index = self.find(id)?;
        let info = self.records[index].unwrap().info;
        validate_transfer(info, lba, buffer.len())?;
        let device = &mut self.devices[index].as_mut().unwrap().1;
        (*device).read_blocks(lba, buffer)?;
        Ok(())
    }

    pub fn write(&mut self, id: u32, lba: u64, buffer: &[u8]) -> Result<(), BlockRegistryError> {
        let index = self.find(id)?;
        let record = self.records[index].unwrap();
        if record.read_only {
            return Err(BlockRegistryError::ReadOnly);
        }
        let info = record.info;
        validate_transfer(info, lba, buffer.len())?;
        let device = &mut self.devices[index].as_mut().unwrap().1;
        (*device).write_blocks(lba, buffer)?;
        Ok(())
    }

    pub fn flush(&mut self, id: u32) -> Result<(), BlockRegistryError> {
        let index = self.find(id)?;
        let device = &mut self.devices[index].as_mut().unwrap().1;
        (*device).flush()?;
        Ok(())
    }

    pub fn remove(&mut self, id: u32) -> Result<(), BlockRegistryError> {
        let index = self.find(id)?;
        self.devices[index].take();
        self.records[index] = self.records[index].map(|mut entry| {
            entry.status = BlockDeviceStatus::Removed;
            entry
        });
        Ok(())
    }

    fn find(&self, id: u32) -> Result<usize, BlockRegistryError> {
        self.records[..self.count]
            .iter()
            .position(|entry| {
                entry.is_some_and(|entry| {
                    entry.id == id && entry.status == BlockDeviceStatus::Present
                })
            })
            .ok_or(BlockRegistryError::NotFound)
    }
}

impl<const LIMIT: usize> Default for BlockDeviceRegistry<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_transfer(
    info: StorageInfo,
    lba: u64,
    buffer_len: usize,
) -> Result<(), BlockRegistryError> {
    if buffer_len == 0 || buffer_len % info.block_size as usize != 0 {
        return Err(BlockRegistryError::InvalidBuffer);
    }
    let sectors = (buffer_len / info.block_size as usize) as u64;
    let end = lba
        .checked_add(sectors)
        .ok_or(BlockRegistryError::OutOfRange)?;
    if lba >= info.block_count || end > info.block_count {
        return Err(BlockRegistryError::OutOfRange);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceError;

    struct MemoryBlock {
        bytes: Vec<u8>,
    }

    impl BlockDevice for MemoryBlock {
        fn identify(&mut self) -> Result<StorageInfo, DeviceError> {
            Ok(StorageInfo {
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
            Ok(())
        }
    }

    #[test]
    fn registry_rejects_out_of_range_and_removal() {
        let device = Box::leak(Box::new(MemoryBlock {
            bytes: vec![0; 4096],
        }));
        let mut registry = BlockDeviceRegistry::<2>::new();
        let info = registry.register(1, device).unwrap();
        assert_eq!(info.block_count, 8);
        let mut sector = [0u8; 512];
        assert_eq!(registry.read(1, 7, &mut sector), Ok(()));
        assert_eq!(
            registry.read(1, 8, &mut sector),
            Err(BlockRegistryError::OutOfRange)
        );
        assert_eq!(registry.remove(1), Ok(()));
        assert_eq!(
            registry.read(1, 0, &mut sector),
            Err(BlockRegistryError::NotFound)
        );
    }

    #[test]
    fn read_only_registration_allows_reads_and_rejects_writes() {
        let device = Box::leak(Box::new(MemoryBlock {
            bytes: vec![0x5a; 4096],
        }));
        let mut registry = BlockDeviceRegistry::<1>::new();
        registry.register_with_mode(1, device, true).unwrap();
        let mut sector = [0; 512];
        registry.read(1, 0, &mut sector).unwrap();
        assert_eq!(sector[0], 0x5a);
        assert_eq!(
            registry.write(1, 0, &[0; 512]),
            Err(BlockRegistryError::ReadOnly)
        );
    }

    #[test]
    fn writes_are_read_back_from_the_registered_device() {
        let device = Box::leak(Box::new(MemoryBlock {
            bytes: vec![0; 4096],
        }));
        let mut registry = BlockDeviceRegistry::<1>::new();
        registry.register(1, device).unwrap();
        let written = [0xa5; 512];
        registry.write(1, 3, &written).unwrap();
        registry.flush(1).unwrap();
        let mut read_back = [0; 512];
        registry.read(1, 3, &mut read_back).unwrap();
        assert_eq!(read_back, written);
    }

    #[test]
    fn rejects_transfer_length_and_lba_overflow_before_device_io() {
        let device = Box::leak(Box::new(MemoryBlock {
            bytes: vec![0; 4096],
        }));
        let mut registry = BlockDeviceRegistry::<1>::new();
        registry.register(1, device).unwrap();
        let mut invalid_buffer = [0; 511];
        assert_eq!(
            registry.read(1, 0, &mut invalid_buffer),
            Err(BlockRegistryError::InvalidBuffer)
        );
        let mut sector = [0; 512];
        assert_eq!(
            registry.read(1, u64::MAX, &mut sector),
            Err(BlockRegistryError::OutOfRange)
        );
    }

    #[test]
    fn removed_registry_slots_are_reused_for_device_reregistration() {
        let first = Box::leak(Box::new(MemoryBlock {
            bytes: vec![0; 4096],
        }));
        let second = Box::leak(Box::new(MemoryBlock {
            bytes: vec![0x5a; 4096],
        }));
        let mut registry = BlockDeviceRegistry::<1>::new();
        registry.register(1, first).unwrap();
        registry.remove(1).unwrap();
        registry.register(1, second).unwrap();
        let mut sector = [0; 512];
        registry.read(1, 0, &mut sector).unwrap();
        assert_eq!(sector[0], 0x5a);
    }
}
