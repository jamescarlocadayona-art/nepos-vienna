#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv6Address(pub [u8; 16]);

impl Ipv6Address {
    pub const fn unspecified() -> Self {
        Self([0; 16])
    }

    pub const fn loopback() -> Self {
        let mut bytes = [0u8; 16];
        bytes[15] = 1;
        Self(bytes)
    }

    pub fn is_loopback(self) -> bool {
        self.0[..15].iter().all(|byte| *byte == 0) && self.0[15] == 1
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ipv6Error {
    PacketTooShort,
    InvalidVersion,
    PayloadTooLong,
    UnsupportedExtension,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv6Header {
    pub source: Ipv6Address,
    pub destination: Ipv6Address,
    pub next_header: u8,
    pub hop_limit: u8,
    pub payload_len: usize,
}

impl Ipv6Header {
    pub fn parse(packet: &[u8]) -> Result<Self, Ipv6Error> {
        if packet.len() < 40 {
            return Err(Ipv6Error::PacketTooShort);
        }
        if packet[0] >> 4 != 6 {
            return Err(Ipv6Error::InvalidVersion);
        }
        let payload_len = u16::from_be_bytes([packet[4], packet[5]]) as usize;
        if payload_len > 65535 || 40 + payload_len > packet.len() {
            return Err(Ipv6Error::PayloadTooLong);
        }
        let next_header = packet[6];
        if matches!(next_header, 0 | 43 | 44 | 60) {
            return Err(Ipv6Error::UnsupportedExtension);
        }
        let mut source = [0u8; 16];
        let mut destination = [0u8; 16];
        source.copy_from_slice(&packet[8..24]);
        destination.copy_from_slice(&packet[24..40]);
        Ok(Self {
            source: Ipv6Address(source),
            destination: Ipv6Address(destination),
            next_header,
            hop_limit: packet[7],
            payload_len,
        })
    }

    pub fn payload<'a>(&self, packet: &'a [u8]) -> &'a [u8] {
        &packet[40..40 + self.payload_len]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ipv6_headers() {
        let mut packet = [0u8; 48];
        packet[0] = 0x60;
        packet[4..6].copy_from_slice(&8u16.to_be_bytes());
        packet[6] = 17;
        packet[7] = 64;
        packet[23] = 1;
        packet[39] = 1;
        let header = Ipv6Header::parse(&packet).unwrap();
        assert_eq!(header.next_header, 17);
        assert_eq!(header.payload_len, 8);
        packet[0] = 0x40;
        assert_eq!(Ipv6Header::parse(&packet), Err(Ipv6Error::InvalidVersion));
    }
}
