#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IcmpType {
    EchoReply,
    DestinationUnreachable,
    EchoRequest,
    TimeExceeded,
    Unknown(u8),
}

impl IcmpType {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::EchoReply,
            3 => Self::DestinationUnreachable,
            8 => Self::EchoRequest,
            11 => Self::TimeExceeded,
            other => Self::Unknown(other),
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            Self::EchoReply => 0,
            Self::DestinationUnreachable => 3,
            Self::EchoRequest => 8,
            Self::TimeExceeded => 11,
            Self::Unknown(value) => value,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IcmpError {
    PacketTooShort,
    InvalidChecksum,
    InvalidEcho,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IcmpPacket {
    pub kind: IcmpType,
    pub code: u8,
    pub identifier: u16,
    pub sequence: u16,
}

impl IcmpPacket {
    pub fn parse(packet: &[u8]) -> Result<Self, IcmpError> {
        if packet.len() < 8 {
            return Err(IcmpError::PacketTooShort);
        }
        let kind = IcmpType::from_u8(packet[0]);
        if kind == IcmpType::Unknown(packet[0]) {
            return Ok(Self {
                kind,
                code: packet[1],
                identifier: 0,
                sequence: 0,
            });
        }
        if kind == IcmpType::EchoRequest || kind == IcmpType::EchoReply {
            if packet[1] != 0 {
                return Err(IcmpError::InvalidEcho);
            }
            Ok(Self {
                kind,
                code: packet[1],
                identifier: u16::from_be_bytes([packet[4], packet[5]]),
                sequence: u16::from_be_bytes([packet[6], packet[7]]),
            })
        } else {
            Ok(Self {
                kind,
                code: packet[1],
                identifier: 0,
                sequence: 0,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_echo_and_rejects_short_packets() {
        let packet = [8, 0, 0, 0, 0x12, 0x34, 0, 1];
        let parsed = IcmpPacket::parse(&packet).unwrap();
        assert_eq!(parsed.kind, IcmpType::EchoRequest);
        assert_eq!(parsed.identifier, 0x1234);
        assert_eq!(parsed.sequence, 1);
        assert_eq!(
            IcmpPacket::parse(&packet[..7]),
            Err(IcmpError::PacketTooShort)
        );
    }
}
