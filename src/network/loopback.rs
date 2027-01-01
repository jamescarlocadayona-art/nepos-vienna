use super::device::{LinkState, NetworkDevice, NetworkDeviceError, NetworkDeviceInfo};
use super::ethernet::MacAddress;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoopbackError {
    PacketTooLarge,
    QueueEmpty,
}

pub struct LoopbackDevice {
    packets: [Option<([u8; 1514], usize)>; 8],
    initialized: bool,
}

impl LoopbackDevice {
    pub const fn new() -> Self {
        Self {
            packets: [None; 8],
            initialized: false,
        }
    }

    pub fn queued(&self) -> usize {
        self.packets.iter().flatten().count()
    }
}

impl NetworkDevice for LoopbackDevice {
    fn identify(&mut self) -> Result<NetworkDeviceInfo, NetworkDeviceError> {
        let mut name = [0u8; 16];
        name[..2].copy_from_slice(b"lo");
        Ok(NetworkDeviceInfo {
            name,
            name_len: 2,
            mac: MacAddress::zero(),
            mtu: 65535,
            link: LinkState::Up,
        })
    }

    fn initialize(&mut self) -> Result<(), NetworkDeviceError> {
        self.initialized = true;
        Ok(())
    }

    fn transmit(&mut self, frame: &[u8]) -> Result<(), NetworkDeviceError> {
        if !self.initialized {
            return Err(NetworkDeviceError::NotInitialized);
        }
        if frame.len() > 1514 {
            return Err(NetworkDeviceError::BufferTooSmall);
        }
        let slot = self
            .packets
            .iter()
            .position(Option::is_none)
            .ok_or(NetworkDeviceError::TransmitFailed)?;
        let mut bytes = [0u8; 1514];
        bytes[..frame.len()].copy_from_slice(frame);
        self.packets[slot] = Some((bytes, frame.len()));
        Ok(())
    }

    fn receive(&mut self, output: &mut [u8]) -> Result<usize, NetworkDeviceError> {
        if !self.initialized {
            return Err(NetworkDeviceError::NotInitialized);
        }
        let slot = self
            .packets
            .iter()
            .position(Option::is_some)
            .ok_or(NetworkDeviceError::TransmitFailed)?;
        let packet = self.packets[slot].take().unwrap();
        if output.len() < packet.1 {
            return Err(NetworkDeviceError::BufferTooSmall);
        }
        output[..packet.1].copy_from_slice(&packet.0[..packet.1]);
        Ok(packet.1)
    }

    fn poll_status(&mut self) -> Result<LinkState, NetworkDeviceError> {
        if self.initialized {
            Ok(LinkState::Up)
        } else {
            Ok(LinkState::Down)
        }
    }

    fn shutdown(&mut self) -> Result<(), NetworkDeviceError> {
        self.initialized = false;
        self.packets = [None; 8];
        Ok(())
    }
}

impl Default for LoopbackDevice {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_transmits_and_receives_packets() {
        let mut device = LoopbackDevice::new();
        device.initialize().unwrap();
        device.transmit(b"ping").unwrap();
        let mut output = [0u8; 8];
        assert_eq!(device.receive(&mut output).unwrap(), 4);
        assert_eq!(&output[..4], b"ping");
        assert_eq!(device.queued(), 0);
    }
}
