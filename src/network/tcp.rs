#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TcpState {
    Closed,
    Listen,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    LastAck,
    TimeWait,
    Closing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TcpError {
    PacketTooShort,
    InvalidHeaderLength,
    InvalidLength,
    InvalidStateTransition,
    ResourceLimit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpPacket {
    pub source_port: u16,
    pub destination_port: u16,
    pub sequence: u32,
    pub acknowledgment: u32,
    pub header_len: usize,
    pub syn: bool,
    pub ack: bool,
    pub fin: bool,
    pub rst: bool,
    pub window: u16,
}

impl TcpPacket {
    pub fn parse(packet: &[u8]) -> Result<Self, TcpError> {
        if packet.len() < 20 {
            return Err(TcpError::PacketTooShort);
        }
        let header_len = (packet[12] >> 4) as usize * 4;
        if header_len < 20 || header_len > packet.len() {
            return Err(TcpError::InvalidHeaderLength);
        }
        let flags = packet[13];
        Ok(Self {
            source_port: u16::from_be_bytes([packet[0], packet[1]]),
            destination_port: u16::from_be_bytes([packet[2], packet[3]]),
            sequence: u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]),
            acknowledgment: u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]),
            header_len,
            syn: flags & 0x02 != 0,
            ack: flags & 0x10 != 0,
            fin: flags & 0x01 != 0,
            rst: flags & 0x04 != 0,
            window: u16::from_be_bytes([packet[14], packet[15]]),
        })
    }

    pub fn payload<'a>(&self, packet: &'a [u8]) -> &'a [u8] {
        &packet[self.header_len..]
    }
}

impl TcpState {
    pub const fn on_syn(self, has_ack: bool) -> Result<Self, TcpError> {
        match (self, has_ack) {
            (Self::Listen, false) => Ok(Self::SynReceived),
            (Self::SynSent, true) => Ok(Self::Established),
            _ => Err(TcpError::InvalidStateTransition),
        }
    }

    pub const fn on_fin(self) -> Result<Self, TcpError> {
        match self {
            Self::Established => Ok(Self::CloseWait),
            Self::FinWait1 => Ok(Self::Closing),
            _ => Err(TcpError::InvalidStateTransition),
        }
    }

    pub const fn on_ack(self) -> Result<Self, TcpError> {
        match self {
            Self::SynReceived => Ok(Self::Established),
            Self::FinWait1 => Ok(Self::FinWait2),
            Self::CloseWait => Ok(Self::LastAck),
            Self::LastAck => Ok(Self::Closed),
            _ => Ok(self),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcp_parses_flags_and_tracks_core_states() {
        let mut packet = [0u8; 20];
        packet[0..2].copy_from_slice(&80u16.to_be_bytes());
        packet[2..4].copy_from_slice(&443u16.to_be_bytes());
        packet[4..8].copy_from_slice(&100u32.to_be_bytes());
        packet[8..12].copy_from_slice(&200u32.to_be_bytes());
        packet[12] = 0x50;
        packet[13] = 0x12;
        packet[14..16].copy_from_slice(&4096u16.to_be_bytes());
        let parsed = TcpPacket::parse(&packet).unwrap();
        assert_eq!(parsed.source_port, 80);
        assert_eq!(parsed.destination_port, 443);
        assert_eq!(parsed.sequence, 100);
        assert!(parsed.syn);
        assert!(parsed.ack);
        assert_eq!(TcpState::Listen.on_syn(false), Ok(TcpState::SynReceived));
        assert_eq!(TcpState::SynReceived.on_ack(), Ok(TcpState::Established));
    }

    #[test]
    fn tcp_rejects_truncated_and_bad_headers() {
        assert_eq!(TcpPacket::parse(&[0u8; 19]), Err(TcpError::PacketTooShort));
        let mut packet = [0u8; 20];
        packet[12] = 0x40;
        assert_eq!(
            TcpPacket::parse(&packet),
            Err(TcpError::InvalidHeaderLength)
        );
    }
}
