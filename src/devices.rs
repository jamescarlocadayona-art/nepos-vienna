#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceError {
    NotInitialized,
    AlreadyInitialized,
    Unsupported,
    Timeout,
    InvalidBuffer,
    OutOfRange,
    IoFailure,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageInfo {
    pub block_size: u32,
    pub block_count: u64,
    pub removable: bool,
}

impl StorageInfo {
    pub fn capacity_bytes(self) -> Option<u64> {
        (self.block_size as u64).checked_mul(self.block_count)
    }
}

pub trait BlockDevice {
    fn identify(&mut self) -> Result<StorageInfo, DeviceError>;
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), DeviceError>;
    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), DeviceError>;
    fn flush(&mut self) -> Result<(), DeviceError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputEvent {
    Key {
        code: u16,
        pressed: bool,
    },
    Pointer {
        delta_x: i16,
        delta_y: i16,
        buttons: u8,
    },
}

pub trait InputDevice {
    fn poll_event(&mut self) -> Result<Option<InputEvent>, DeviceError>;
}

pub trait Ps2Controller: InputDevice {
    fn initialize(&mut self) -> Result<(), DeviceError>;
}

pub trait UsbHostController {
    fn initialize(&mut self) -> Result<(), DeviceError>;
    fn poll_event(&mut self) -> Result<Option<InputEvent>, DeviceError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_capacity_uses_checked_arithmetic() {
        assert_eq!(
            StorageInfo {
                block_size: 512,
                block_count: 8,
                removable: false
            }
            .capacity_bytes(),
            Some(4096)
        );
        assert_eq!(
            StorageInfo {
                block_size: u32::MAX,
                block_count: u64::MAX,
                removable: false
            }
            .capacity_bytes(),
            None
        );
    }
}
