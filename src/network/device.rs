use super::ethernet::MacAddress;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkState {
    Unknown,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkDeviceError {
    NotInitialized,
    Unsupported,
    Timeout,
    BufferTooSmall,
    InvalidPacket,
    TransmitFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetworkDeviceInfo {
    pub name: [u8; 16],
    pub name_len: u8,
    pub mac: MacAddress,
    pub mtu: u16,
    pub link: LinkState,
}

pub trait NetworkDevice {
    fn identify(&mut self) -> Result<NetworkDeviceInfo, NetworkDeviceError>;
    fn initialize(&mut self) -> Result<(), NetworkDeviceError>;
    fn transmit(&mut self, frame: &[u8]) -> Result<(), NetworkDeviceError>;
    fn receive(&mut self, output: &mut [u8]) -> Result<usize, NetworkDeviceError>;
    fn poll_status(&mut self) -> Result<LinkState, NetworkDeviceError>;
    fn shutdown(&mut self) -> Result<(), NetworkDeviceError>;
}
