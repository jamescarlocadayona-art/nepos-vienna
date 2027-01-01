use super::ipv4::Ipv4Address;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SocketKind {
    Tcp,
    Udp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SocketError {
    CapacityReached,
    NotFound,
    InvalidAddress,
    AddressInUse,
    PermissionDenied,
    WouldBlock,
    NotConnected,
    BufferTooSmall,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SocketAddress {
    pub address: Ipv4Address,
    pub port: u16,
}

impl SocketAddress {
    pub const fn new(address: Ipv4Address, port: u16) -> Self {
        Self { address, port }
    }

    pub const fn loopback(port: u16) -> Self {
        Self {
            address: Ipv4Address::loopback(),
            port,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SocketHandle(u32);

impl SocketHandle {
    pub const fn new(value: u32) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SocketEntry {
    handle: SocketHandle,
    kind: SocketKind,
    local: SocketAddress,
    remote: Option<SocketAddress>,
    connected: bool,
}

pub struct SocketTable<const LIMIT: usize> {
    sockets: [Option<SocketEntry>; LIMIT],
    next_handle: u32,
}

impl<const LIMIT: usize> SocketTable<LIMIT> {
    pub const fn new() -> Self {
        Self {
            sockets: [None; LIMIT],
            next_handle: 1,
        }
    }

    pub fn create(&mut self, kind: SocketKind) -> Result<SocketHandle, SocketError> {
        let slot = self
            .sockets
            .iter()
            .position(Option::is_none)
            .ok_or(SocketError::CapacityReached)?;
        let handle = SocketHandle(self.next_handle);
        self.next_handle = self
            .next_handle
            .checked_add(1)
            .ok_or(SocketError::CapacityReached)?;
        self.sockets[slot] = Some(SocketEntry {
            handle,
            kind,
            local: SocketAddress::new(Ipv4Address::unspecified(), 0),
            remote: None,
            connected: false,
        });
        Ok(handle)
    }

    pub fn bind(
        &mut self,
        handle: SocketHandle,
        address: SocketAddress,
    ) -> Result<(), SocketError> {
        if address.port == 0 {
            return Err(SocketError::InvalidAddress);
        }
        if self
            .sockets
            .iter()
            .flatten()
            .any(|other| other.handle != handle && other.local == address)
        {
            return Err(SocketError::AddressInUse);
        }
        let index = self
            .sockets
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.handle == handle))
            .ok_or(SocketError::NotFound)?;
        self.sockets[index].as_mut().unwrap().local = address;
        Ok(())
    }

    pub fn bind_filtered(
        &mut self,
        handle: SocketHandle,
        address: SocketAddress,
        firewall: &super::firewall::FirewallTable<64>,
        enabled: bool,
    ) -> Result<(), SocketError> {
        if firewall.enabled_decide(
            enabled,
            super::firewall::FirewallDirection::Inbound,
            address,
            address.port,
        ) == super::firewall::FirewallAction::Deny
        {
            return Err(SocketError::PermissionDenied);
        }
        self.bind(handle, address)
    }

    pub fn connect(
        &mut self,
        handle: SocketHandle,
        address: SocketAddress,
    ) -> Result<(), SocketError> {
        let entry = self
            .sockets
            .iter_mut()
            .flatten()
            .find(|entry| entry.handle == handle)
            .ok_or(SocketError::NotFound)?;
        if address.port == 0 {
            return Err(SocketError::InvalidAddress);
        }
        entry.remote = Some(address);
        entry.connected = true;
        Ok(())
    }

    pub fn connect_filtered(
        &mut self,
        handle: SocketHandle,
        address: SocketAddress,
        firewall: &super::firewall::FirewallTable<64>,
        enabled: bool,
    ) -> Result<(), SocketError> {
        if firewall.enabled_decide(
            enabled,
            super::firewall::FirewallDirection::Outbound,
            address,
            address.port,
        ) == super::firewall::FirewallAction::Deny
        {
            return Err(SocketError::PermissionDenied);
        }
        self.connect(handle, address)
    }

    pub fn close(&mut self, handle: SocketHandle) -> Result<(), SocketError> {
        let slot = self
            .sockets
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.handle == handle))
            .ok_or(SocketError::NotFound)?;
        self.sockets[slot] = None;
        Ok(())
    }

    pub fn local(&self, handle: SocketHandle) -> Result<SocketAddress, SocketError> {
        self.sockets
            .iter()
            .flatten()
            .find(|entry| entry.handle == handle)
            .map(|entry| entry.local)
            .ok_or(SocketError::NotFound)
    }

    pub fn remote(&self, handle: SocketHandle) -> Result<SocketAddress, SocketError> {
        self.sockets
            .iter()
            .flatten()
            .find(|entry| entry.handle == handle)
            .and_then(|entry| entry.remote)
            .ok_or(SocketError::NotConnected)
    }
}

impl<const LIMIT: usize> Default for SocketTable<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_create_bind_connect_and_close() {
        let mut sockets = SocketTable::<4>::new();
        let handle = sockets.create(SocketKind::Udp).unwrap();
        let address = SocketAddress::loopback(5353);
        sockets.bind(handle, address).unwrap();
        assert_eq!(sockets.local(handle), Ok(address));
        let remote = SocketAddress::loopback(53);
        sockets.connect(handle, remote).unwrap();
        assert_eq!(sockets.remote(handle), Ok(remote));
        sockets.close(handle).unwrap();
        assert_eq!(sockets.local(handle), Err(SocketError::NotFound));
    }

    #[test]
    fn socket_rejects_duplicate_bind_and_zero_port() {
        let mut sockets = SocketTable::<2>::new();
        let first = sockets.create(SocketKind::Tcp).unwrap();
        let second = sockets.create(SocketKind::Tcp).unwrap();
        let address = SocketAddress::loopback(8080);
        sockets.bind(first, address).unwrap();
        assert_eq!(
            sockets.bind(second, address),
            Err(SocketError::AddressInUse)
        );
        assert_eq!(
            sockets.bind(second, SocketAddress::loopback(0)),
            Err(SocketError::InvalidAddress)
        );
    }
}
