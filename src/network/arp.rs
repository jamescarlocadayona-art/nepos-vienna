use super::{ethernet::MacAddress, ipv4::Ipv4Address};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArpTableError {
    PacketTooShort,
    UnsupportedHardware,
    UnsupportedProtocol,
    InvalidOperation,
    CacheCapacityReached,
    NotFound,
    InvalidAddress,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArpPacket {
    pub operation: u16,
    pub sender_mac: MacAddress,
    pub sender_ip: Ipv4Address,
    pub target_mac: MacAddress,
    pub target_ip: Ipv4Address,
}

impl ArpPacket {
    pub fn parse(packet: &[u8]) -> Result<Self, ArpTableError> {
        if packet.len() < 28 {
            return Err(ArpTableError::PacketTooShort);
        }
        if u16::from_be_bytes([packet[0], packet[1]]) != 1 {
            return Err(ArpTableError::UnsupportedHardware);
        }
        if u16::from_be_bytes([packet[2], packet[3]]) != 0x0800 {
            return Err(ArpTableError::UnsupportedProtocol);
        }
        if packet[4] != 6 || packet[5] != 4 {
            return Err(ArpTableError::InvalidAddress);
        }
        let operation = u16::from_be_bytes([packet[6], packet[7]]);
        if operation != 1 && operation != 2 {
            return Err(ArpTableError::InvalidOperation);
        }
        let mut sender_mac = [0u8; 6];
        let mut target_mac = [0u8; 6];
        let mut sender_ip = [0u8; 4];
        let mut target_ip = [0u8; 4];
        sender_mac.copy_from_slice(&packet[8..14]);
        sender_ip.copy_from_slice(&packet[14..18]);
        target_mac.copy_from_slice(&packet[18..24]);
        target_ip.copy_from_slice(&packet[24..28]);
        Ok(Self {
            operation,
            sender_mac: MacAddress::from_bytes(sender_mac),
            sender_ip: Ipv4Address(sender_ip),
            target_mac: MacAddress::from_bytes(target_mac),
            target_ip: Ipv4Address(target_ip),
        })
    }

    pub fn encode(&self, output: &mut [u8]) -> Result<usize, ArpTableError> {
        if output.len() < 28 {
            return Err(ArpTableError::InvalidAddress);
        }
        output[..2].copy_from_slice(&1u16.to_be_bytes());
        output[2..4].copy_from_slice(&0x0800u16.to_be_bytes());
        output[4..6].copy_from_slice(&[6, 4]);
        output[6..8].copy_from_slice(&self.operation.to_be_bytes());
        output[8..14].copy_from_slice(&self.sender_mac.bytes());
        output[14..18].copy_from_slice(&self.sender_ip.0);
        output[18..24].copy_from_slice(&self.target_mac.bytes());
        output[24..28].copy_from_slice(&self.target_ip.0);
        Ok(28)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ArpEntry {
    ip: Ipv4Address,
    mac: MacAddress,
    expires_at_ms: u64,
}

pub struct ArpTable<const LIMIT: usize> {
    entries: [Option<ArpEntry>; LIMIT],
}

impl<const LIMIT: usize> ArpTable<LIMIT> {
    pub const fn new() -> Self {
        Self {
            entries: [None; LIMIT],
        }
    }

    pub fn update(
        &mut self,
        ip: Ipv4Address,
        mac: MacAddress,
        expires_at_ms: u64,
    ) -> Result<(), ArpTableError> {
        if mac.bytes() == [0; 6] || ip.0 == [0; 4] {
            return Err(ArpTableError::InvalidAddress);
        }
        if let Some(entry) = self
            .entries
            .iter_mut()
            .flatten()
            .find(|entry| entry.ip == ip)
        {
            *entry = ArpEntry {
                ip,
                mac,
                expires_at_ms,
            };
            return Ok(());
        }
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(ArpTableError::CacheCapacityReached)?;
        self.entries[slot] = Some(ArpEntry {
            ip,
            mac,
            expires_at_ms,
        });
        Ok(())
    }

    pub fn resolve(&mut self, ip: Ipv4Address, now_ms: u64) -> Option<MacAddress> {
        for entry in &mut self.entries {
            if entry.is_some_and(|entry| entry.expires_at_ms <= now_ms) {
                *entry = None;
            }
        }
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.ip == ip)
            .map(|entry| entry.mac)
    }
}

impl<const LIMIT: usize> Default for ArpTable<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arp_encodes_parses_and_expires() {
        let mac = MacAddress::new([1, 2, 3, 4, 5, 6]).unwrap();
        let packet = ArpPacket {
            operation: 1,
            sender_mac: mac,
            sender_ip: Ipv4Address::new(192, 168, 1, 10),
            target_mac: MacAddress::zero(),
            target_ip: Ipv4Address::new(192, 168, 1, 1),
        };
        let mut bytes = [0u8; 28];
        packet.encode(&mut bytes).unwrap();
        let parsed = ArpPacket::parse(&bytes).unwrap();
        assert_eq!(parsed.operation, 1);
        let mut table = ArpTable::<2>::new();
        table.update(parsed.sender_ip, mac, 100).unwrap();
        assert_eq!(table.resolve(parsed.sender_ip, 99), Some(mac));
        assert_eq!(table.resolve(parsed.sender_ip, 100), None);
    }
}
