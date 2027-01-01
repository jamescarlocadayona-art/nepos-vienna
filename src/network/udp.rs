#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UdpError {
    PacketTooShort,
    InvalidLength,
    InvalidChecksum,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UdpPacket<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    pub length: usize,
    pub payload: &'a [u8],
}

impl<'a> UdpPacket<'a> {
    pub fn parse(packet: &'a [u8]) -> Result<Self, UdpError> {
        if packet.len() < 8 {
            return Err(UdpError::PacketTooShort);
        }
        let length = u16::from_be_bytes([packet[4], packet[5]]) as usize;
        if length < 8 || length > packet.len() {
            return Err(UdpError::InvalidLength);
        }
        Ok(Self {
            source_port: u16::from_be_bytes([packet[0], packet[1]]),
            destination_port: u16::from_be_bytes([packet[2], packet[3]]),
            length,
            payload: &packet[8..length],
        })
    }

    pub fn encode(
        source_port: u16,
        destination_port: u16,
        payload: &[u8],
        output: &mut [u8],
    ) -> Result<usize, UdpError> {
        let length = payload
            .len()
            .checked_add(8)
            .ok_or(UdpError::InvalidLength)?;
        if length > u16::MAX as usize || output.len() < length {
            return Err(UdpError::InvalidLength);
        }
        output[0..2].copy_from_slice(&source_port.to_be_bytes());
        output[2..4].copy_from_slice(&destination_port.to_be_bytes());
        output[4..6].copy_from_slice(&(length as u16).to_be_bytes());
        output[6..8].copy_from_slice(&0u16.to_be_bytes());
        output[8..length].copy_from_slice(payload);
        Ok(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn udp_encodes_and_parses_datagrams() {
        let mut bytes = [0u8; 16];
        let len = UdpPacket::encode(53, 50000, b"test", &mut bytes).unwrap();
        let packet = UdpPacket::parse(&bytes[..len]).unwrap();
        assert_eq!(packet.source_port, 53);
        assert_eq!(packet.destination_port, 50000);
        assert_eq!(packet.payload, b"test");
    }
}
