use super::ipv4::Ipv4Address;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsType {
    A,
    Cname,
    Aaaa,
    Mx,
    Unknown(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsError {
    PacketTooShort,
    InvalidHeader,
    UnsupportedQuery,
    CacheCapacityReached,
    NotFound,
    InvalidName,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DnsHeader {
    pub id: u16,
    pub query: bool,
    pub authoritative: bool,
    pub truncated: bool,
    pub question_count: u16,
    pub answer_count: u16,
}

impl DnsHeader {
    pub fn parse(packet: &[u8]) -> Result<Self, DnsError> {
        if packet.len() < 12 {
            return Err(DnsError::PacketTooShort);
        }
        let flags = u16::from_be_bytes([packet[2], packet[3]]);
        if flags & 0x7800 != 0 {
            return Err(DnsError::InvalidHeader);
        }
        Ok(Self {
            id: u16::from_be_bytes([packet[0], packet[1]]),
            query: flags & 0x8000 == 0,
            authoritative: flags & 0x0400 != 0,
            truncated: flags & 0x0200 != 0,
            question_count: u16::from_be_bytes([packet[4], packet[5]]),
            answer_count: u16::from_be_bytes([packet[6], packet[7]]),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DnsCacheEntry {
    name_hash: u64,
    address: Ipv4Address,
    expires_at_ms: u64,
}

pub struct DnsResolver<const LIMIT: usize> {
    cache: [Option<DnsCacheEntry>; LIMIT],
}

impl<const LIMIT: usize> DnsResolver<LIMIT> {
    pub const fn new() -> Self {
        Self {
            cache: [None; LIMIT],
        }
    }

    pub fn cache_address(
        &mut self,
        name: &str,
        address: Ipv4Address,
        expires_at_ms: u64,
    ) -> Result<(), DnsError> {
        if name.is_empty() || name.len() > 253 {
            return Err(DnsError::InvalidName);
        }
        let hash = fnv1a(name.as_bytes());
        if let Some(entry) = self
            .cache
            .iter_mut()
            .flatten()
            .find(|entry| entry.name_hash == hash)
        {
            *entry = DnsCacheEntry {
                name_hash: hash,
                address,
                expires_at_ms,
            };
            return Ok(());
        }
        let slot = self
            .cache
            .iter()
            .position(Option::is_none)
            .ok_or(DnsError::CacheCapacityReached)?;
        self.cache[slot] = Some(DnsCacheEntry {
            name_hash: hash,
            address,
            expires_at_ms,
        });
        Ok(())
    }

    pub fn resolve(&mut self, name: &str, now_ms: u64) -> Result<Ipv4Address, DnsError> {
        for entry in &mut self.cache {
            if entry.is_some_and(|entry| entry.expires_at_ms <= now_ms) {
                *entry = None;
            }
        }
        let hash = fnv1a(name.as_bytes());
        self.cache
            .iter()
            .flatten()
            .find(|entry| entry.name_hash == hash)
            .map(|entry| entry.address)
            .ok_or(DnsError::NotFound)
    }
}

impl<const LIMIT: usize> Default for DnsResolver<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dns_header_and_caches_addresses() {
        let mut packet = [0u8; 12];
        packet[0..2].copy_from_slice(&1u16.to_be_bytes());
        packet[2..4].copy_from_slice(&0x8580u16.to_be_bytes());
        packet[4..6].copy_from_slice(&1u16.to_be_bytes());
        packet[6..8].copy_from_slice(&1u16.to_be_bytes());
        let header = DnsHeader::parse(&packet).unwrap();
        assert!(!header.query);
        assert!(header.authoritative);
        let mut resolver = DnsResolver::<2>::new();
        let address = Ipv4Address::new(1, 1, 1, 1);
        resolver.cache_address("nepos.local", address, 100).unwrap();
        assert_eq!(resolver.resolve("nepos.local", 99), Ok(address));
        assert_eq!(
            resolver.resolve("nepos.local", 100),
            Err(DnsError::NotFound)
        );
    }
}
