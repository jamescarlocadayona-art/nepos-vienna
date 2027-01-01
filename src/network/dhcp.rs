use super::ipv4::Ipv4Address;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DhcpState {
    Init,
    Selecting,
    Requesting,
    Bound,
    Renewing,
    Expired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DhcpError {
    InvalidOption,
    InvalidLease,
    StateTransition,
    ClockMovedBackwards,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DhcpLease {
    pub address: Ipv4Address,
    pub subnet_mask: Ipv4Address,
    pub gateway: Ipv4Address,
    pub dns_server: Ipv4Address,
    pub expires_at_ms: u64,
}

pub struct DhcpClient {
    state: DhcpState,
    lease: Option<DhcpLease>,
    last_now_ms: u64,
}

impl DhcpClient {
    pub const fn new() -> Self {
        Self {
            state: DhcpState::Init,
            lease: None,
            last_now_ms: 0,
        }
    }

    pub const fn state(&self) -> DhcpState {
        self.state
    }

    pub fn lease(&self) -> Option<DhcpLease> {
        self.lease
    }

    pub fn discover(&mut self, now_ms: u64) -> Result<(), DhcpError> {
        self.check_time(now_ms)?;
        match self.state {
            DhcpState::Init | DhcpState::Expired => {
                self.state = DhcpState::Selecting;
                Ok(())
            }
            _ => Err(DhcpError::StateTransition),
        }
    }

    pub fn configure(&mut self, lease: DhcpLease, now_ms: u64) -> Result<(), DhcpError> {
        self.check_time(now_ms)?;
        if lease.expires_at_ms <= now_ms
            || lease.address.0 == [0; 4]
            || lease.subnet_mask.0 == [0; 4]
        {
            return Err(DhcpError::InvalidLease);
        }
        self.lease = Some(lease);
        self.state = DhcpState::Bound;
        Ok(())
    }

    pub fn renew(&mut self, now_ms: u64) -> Result<(), DhcpError> {
        self.check_time(now_ms)?;
        match self.state {
            DhcpState::Bound => {
                self.state = DhcpState::Renewing;
                Ok(())
            }
            _ => Err(DhcpError::StateTransition),
        }
    }

    pub fn expire_if_needed(&mut self, now_ms: u64) -> Result<(), DhcpError> {
        self.check_time(now_ms)?;
        if self
            .lease
            .is_some_and(|lease| lease.expires_at_ms <= now_ms)
        {
            self.lease = None;
            self.state = DhcpState::Expired;
        }
        Ok(())
    }

    fn check_time(&mut self, now_ms: u64) -> Result<(), DhcpError> {
        if now_ms < self.last_now_ms {
            return Err(DhcpError::ClockMovedBackwards);
        }
        self.last_now_ms = now_ms;
        Ok(())
    }
}

impl Default for DhcpClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dhcp_lease_state_and_expiration_are_checked() {
        let mut client = DhcpClient::new();
        client.discover(10).unwrap();
        assert_eq!(client.state(), DhcpState::Selecting);
        let lease = DhcpLease {
            address: Ipv4Address::new(192, 168, 1, 20),
            subnet_mask: Ipv4Address::new(255, 255, 255, 0),
            gateway: Ipv4Address::new(192, 168, 1, 1),
            dns_server: Ipv4Address::new(1, 1, 1, 1),
            expires_at_ms: 100,
        };
        client.configure(lease, 20).unwrap();
        client.renew(30).unwrap();
        assert_eq!(client.state(), DhcpState::Renewing);
        client.expire_if_needed(100).unwrap();
        assert_eq!(client.state(), DhcpState::Expired);
        assert!(client.lease().is_none());
    }
}
