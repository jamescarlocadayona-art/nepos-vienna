#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv4Address(pub [u8; 4]);

impl Ipv4Address {
    pub const fn new(a: u8, b: u8, c: u8, d: u8) -> Self {
        Self([a, b, c, d])
    }

    pub const fn loopback() -> Self {
        Self([127, 0, 0, 1])
    }

    pub const fn unspecified() -> Self {
        Self([0, 0, 0, 0])
    }

    pub const fn is_loopback(self) -> bool {
        self.0[0] == 127
    }

    pub const fn is_broadcast(self) -> bool {
        self.0[0] == 255 && self.0[1] == 255 && self.0[2] == 255 && self.0[3] == 255
    }

    pub fn same_subnet(self, other: Self, mask: Ipv4Address) -> bool {
        self.0
            .iter()
            .zip(other.0)
            .zip(mask.0)
            .all(|((a, b), m)| a & m == b & m)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ipv4Error {
    PacketTooShort,
    InvalidVersion,
    InvalidHeaderLength,
    Truncated,
    InvalidChecksum,
    UnsupportedFragment,
    InvalidTotalLength,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv4Header {
    pub source: Ipv4Address,
    pub destination: Ipv4Address,
    pub protocol: u8,
    pub ttl: u8,
    pub identification: u16,
    pub fragment_offset: u16,
    pub header_len: usize,
    pub total_len: usize,
}

impl Ipv4Header {
    pub fn parse(packet: &[u8]) -> Result<Self, Ipv4Error> {
        if packet.len() < 20 {
            return Err(Ipv4Error::PacketTooShort);
        }
        if packet[0] >> 4 != 4 {
            return Err(Ipv4Error::InvalidVersion);
        }
        let header_len = (packet[0] & 0x0f) as usize * 4;
        if header_len < 20 {
            return Err(Ipv4Error::InvalidHeaderLength);
        }
        if packet.len() < header_len {
            return Err(Ipv4Error::Truncated);
        }
        let total_len = u16::from_be_bytes([packet[2], packet[3]]) as usize;
        if total_len < header_len || total_len > packet.len() {
            return Err(Ipv4Error::InvalidTotalLength);
        }
        let flags_fragment = u16::from_be_bytes([packet[6], packet[7]]);
        if flags_fragment & 0x1fff != 0 {
            return Err(Ipv4Error::UnsupportedFragment);
        }
        if internet_checksum(packet, header_len) != 0 {
            return Err(Ipv4Error::InvalidChecksum);
        }
        let mut source = [0u8; 4];
        let mut destination = [0u8; 4];
        source.copy_from_slice(&packet[12..16]);
        destination.copy_from_slice(&packet[16..20]);
        Ok(Self {
            source: Ipv4Address(source),
            destination: Ipv4Address(destination),
            protocol: packet[9],
            ttl: packet[8],
            identification: u16::from_be_bytes([packet[4], packet[5]]),
            fragment_offset: flags_fragment & 0x1fff,
            header_len,
            total_len,
        })
    }

    pub fn payload<'a>(&self, packet: &'a [u8]) -> &'a [u8] {
        &packet[self.header_len..self.total_len]
    }
}

pub fn internet_checksum(packet: &[u8], len: usize) -> u16 {
    let mut sum = 0u32;
    let mut index = 0usize;
    while index + 1 < len && index + 1 < packet.len() {
        sum += u16::from_be_bytes([packet[index], packet[index + 1]]) as u32;
        index += 2;
    }
    if index < len && index < packet.len() {
        sum += (packet[index] as u32) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet() -> [u8; 20] {
        let mut packet = [0u8; 20];
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&20u16.to_be_bytes());
        packet[8] = 64;
        packet[9] = 17;
        packet[12..16].copy_from_slice(&[127, 0, 0, 1]);
        packet[16..20].copy_from_slice(&[127, 0, 0, 1]);
        let checksum = internet_checksum(&packet, 20);
        packet[10..12].copy_from_slice(&checksum.to_be_bytes());
        packet
    }

    #[test]
    fn parses_valid_ipv4_and_rejects_malformed() {
        let packet = packet();
        let header = Ipv4Header::parse(&packet).unwrap();
        assert_eq!(header.source, Ipv4Address::loopback());
        assert_eq!(header.total_len, 20);
        let mut bad = packet;
        bad[19] ^= 1;
        assert!(matches!(
            Ipv4Header::parse(&bad),
            Err(Ipv4Error::InvalidChecksum)
        ));
    }

    #[test]
    fn checks_loopback_and_subnets() {
        assert!(Ipv4Address::loopback().is_loopback());
        assert!(Ipv4Address::new(192, 168, 1, 10).same_subnet(
            Ipv4Address::new(192, 168, 1, 20),
            Ipv4Address::new(255, 255, 255, 0)
        ));
    }
}
