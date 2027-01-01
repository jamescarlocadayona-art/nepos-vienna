#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MacAddress([u8; 6]);

impl MacAddress {
    pub const fn from_bytes(bytes: [u8; 6]) -> Self {
        Self(bytes)
    }

    pub const fn zero() -> Self {
        Self([0; 6])
    }

    pub const fn new(bytes: [u8; 6]) -> Option<Self> {
        if bytes[0] == 0
            && bytes[1] == 0
            && bytes[2] == 0
            && bytes[3] == 0
            && bytes[4] == 0
            && bytes[5] == 0
        {
            None
        } else {
            Some(Self(bytes))
        }
    }

    pub const fn bytes(self) -> [u8; 6] {
        self.0
    }

    pub const fn is_broadcast(self) -> bool {
        self.0[0] == 0xff
            && self.0[1] == 0xff
            && self.0[2] == 0xff
            && self.0[3] == 0xff
            && self.0[4] == 0xff
            && self.0[5] == 0xff
    }

    pub const fn is_multicast(self) -> bool {
        self.0[0] & 1 != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EtherType {
    Ipv4,
    Arp,
    Ipv6,
    Unknown(u16),
}

impl EtherType {
    pub const fn from_u16(value: u16) -> Self {
        match value {
            0x0800 => Self::Ipv4,
            0x0806 => Self::Arp,
            0x86dd => Self::Ipv6,
            other => Self::Unknown(other),
        }
    }

    pub const fn to_u16(self) -> u16 {
        match self {
            Self::Ipv4 => 0x0800,
            Self::Arp => 0x0806,
            Self::Ipv6 => 0x86dd,
            Self::Unknown(value) => value,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EthernetError {
    FrameTooShort,
    InvalidLength,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EthernetFrame<'a> {
    pub destination: MacAddress,
    pub source: MacAddress,
    pub ether_type: EtherType,
    pub payload: &'a [u8],
}

impl<'a> EthernetFrame<'a> {
    pub fn parse(frame: &'a [u8]) -> Result<Self, EthernetError> {
        if frame.len() < 14 {
            return Err(EthernetError::FrameTooShort);
        }
        let mut destination = [0u8; 6];
        let mut source = [0u8; 6];
        destination.copy_from_slice(&frame[0..6]);
        source.copy_from_slice(&frame[6..12]);
        let ether_type = u16::from_be_bytes([frame[12], frame[13]]);
        Ok(Self {
            destination: MacAddress::from_bytes(destination),
            source: MacAddress::from_bytes(source),
            ether_type: EtherType::from_u16(ether_type),
            payload: &frame[14..],
        })
    }

    pub fn encode(
        destination: MacAddress,
        source: MacAddress,
        ether_type: EtherType,
        payload: &[u8],
        output: &mut [u8],
    ) -> Result<usize, EthernetError> {
        if output.len()
            < payload
                .len()
                .checked_add(14)
                .ok_or(EthernetError::InvalidLength)?
        {
            return Err(EthernetError::InvalidLength);
        }
        output[0..6].copy_from_slice(&destination.bytes());
        output[6..12].copy_from_slice(&source.bytes());
        output[12..14].copy_from_slice(&ether_type.to_u16().to_be_bytes());
        output[14..14 + payload.len()].copy_from_slice(payload);
        Ok(14 + payload.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_encodes_checked_ethernet_frames() {
        let destination = MacAddress::new([0, 1, 2, 3, 4, 5]).unwrap();
        let source = MacAddress::new([6, 7, 8, 9, 10, 11]).unwrap();
        let mut frame = [0u8; 32];
        let len = EthernetFrame::encode(
            destination,
            source,
            EtherType::Ipv4,
            &[0xaa; 18],
            &mut frame,
        )
        .unwrap();
        assert_eq!(len, 32);
        let parsed = EthernetFrame::parse(&frame).unwrap();
        assert_eq!(parsed.destination, destination);
        assert_eq!(parsed.source, source);
        assert_eq!(parsed.ether_type, EtherType::Ipv4);
        assert_eq!(parsed.payload.len(), 18);
        assert_eq!(
            EthernetFrame::parse(&frame[..13]),
            Err(EthernetError::FrameTooShort)
        );
    }

    #[test]
    fn identifies_broadcast_and_multicast() {
        assert!(MacAddress::new([0xff; 6]).unwrap().is_broadcast());
        assert!(MacAddress::new([1, 2, 3, 4, 5, 6]).unwrap().is_multicast());
    }
}
