use zeroize::Zeroize;

use crate::security::{AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

use super::ipv4::Ipv4Address;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectivityState {
    NetworkUnavailable,
    ConnectedNoInternet,
    CaptivePortal,
    AuthenticationRequired,
    Authenticated,
    InternetAvailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptivePortalStatus {
    NotDetected,
    Detected,
    Opening,
    LoginRequired,
    Authenticating,
    Authenticated,
    Failed,
    Expired,
    Closed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptivePortalAuth {
    Browser,
    Voucher,
    UsernamePassword,
    TermsAcceptance,
    GuestRegistration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TlsStatus {
    Unknown,
    Verified,
    Failed,
    Intercepted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortalBrowserStatus {
    Available,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbeEvidence {
    pub gateway_reachable: bool,
    pub dns_working: bool,
    pub dns_redirected: bool,
    pub http_response_received: bool,
    pub http_redirected: bool,
    pub http_redirect_location_present: bool,
    pub tls_status: TlsStatus,
}

impl ProbeEvidence {
    pub const fn evaluate(self) -> ConnectivityState {
        if !self.gateway_reachable || !self.dns_working {
            return ConnectivityState::NetworkUnavailable;
        }
        if self.http_redirected
            && self.http_redirect_location_present
            && matches!(
                self.tls_status,
                TlsStatus::Failed | TlsStatus::Intercepted | TlsStatus::Unknown
            )
        {
            return ConnectivityState::CaptivePortal;
        }
        if self.http_response_received
            && matches!(self.tls_status, TlsStatus::Verified)
            && !self.http_redirected
        {
            return ConnectivityState::InternetAvailable;
        }
        if self.dns_redirected {
            return ConnectivityState::CaptivePortal;
        }
        ConnectivityState::ConnectedNoInternet
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkAccessError {
    InvalidUrl,
    CrossHostRedirectRequiresConfirmation,
    BrowserUnavailable,
    BrowserNotConfirmed,
    SessionNotFound,
    SessionExpired,
    CredentialsTooLong,
    CredentialsRejected,
    ProfileCapacityReached,
    ProfileNotFound,
    NotAuthorized,
    ClockMovedBackwards,
    InvalidProxy,
}

impl From<SecurityError> for NetworkAccessError {
    fn from(_: SecurityError) -> Self {
        Self::NotAuthorized
    }
}

#[derive(Eq, PartialEq)]
pub struct CredentialBuffer {
    bytes: [u8; 128],
    len: u8,
}

impl CredentialBuffer {
    pub fn new(value: &[u8]) -> Result<Self, NetworkAccessError> {
        if value.len() > 128 {
            return Err(NetworkAccessError::CredentialsTooLong);
        }
        if value
            .iter()
            .any(|byte| *byte == 0 || *byte == b'\n' || *byte == b'\r')
        {
            return Err(NetworkAccessError::CredentialsRejected);
        }
        let mut bytes = [0u8; 128];
        bytes[..value.len()].copy_from_slice(value);
        Ok(Self {
            bytes,
            len: value.len() as u8,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    pub fn clear(&mut self) {
        self.bytes.zeroize();
        self.len = 0;
    }
}

impl Drop for CredentialBuffer {
    fn drop(&mut self) {
        self.bytes.zeroize();
        self.len = 0;
    }
}

impl core::fmt::Debug for CredentialBuffer {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("CredentialBuffer([REDACTED])")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CaptivePortalSession {
    pub id: u64,
    pub original_host_len: u8,
    pub portal_url_len: u16,
    pub original_host: [u8; 128],
    pub portal_url: [u8; 256],
    pub status: CaptivePortalStatus,
    pub expires_at_ms: Option<u64>,
}

impl CaptivePortalSession {
    pub fn original_host(&self) -> Option<&str> {
        core::str::from_utf8(&self.original_host[..self.original_host_len as usize]).ok()
    }

    pub fn portal_url(&self) -> Option<&str> {
        core::str::from_utf8(&self.portal_url[..self.portal_url_len as usize]).ok()
    }
}

pub struct NetworkAccessManager<const PROFILES: usize = 8, const SESSIONS: usize = 4> {
    state: ConnectivityState,
    last_state: ConnectivityState,
    portal_status: CaptivePortalStatus,
    sessions: [Option<CaptivePortalSession>; SESSIONS],
    session_count: usize,
    next_session_id: u64,
    last_now_ms: u64,
}

impl<const PROFILES: usize, const SESSIONS: usize> NetworkAccessManager<PROFILES, SESSIONS> {
    pub const fn new() -> Self {
        Self {
            state: ConnectivityState::NetworkUnavailable,
            last_state: ConnectivityState::NetworkUnavailable,
            portal_status: CaptivePortalStatus::NotDetected,
            sessions: [None; SESSIONS],
            session_count: 0,
            next_session_id: 1,
            last_now_ms: 0,
        }
    }

    pub const fn state(&self) -> ConnectivityState {
        self.state
    }

    pub const fn portal_status(&self) -> CaptivePortalStatus {
        self.portal_status
    }

    pub fn update_from_probe(
        &mut self,
        evidence: ProbeEvidence,
        now_ms: u64,
    ) -> Result<bool, NetworkAccessError> {
        self.check_time(now_ms)?;
        self.last_state = self.state;
        self.state = evidence.evaluate();
        if self.state == ConnectivityState::CaptivePortal
            || self.state == ConnectivityState::AuthenticationRequired
        {
            self.portal_status = CaptivePortalStatus::Detected;
        } else if self.state == ConnectivityState::InternetAvailable
            || self.state == ConnectivityState::Authenticated
        {
            self.portal_status = CaptivePortalStatus::Authenticated;
        } else if self.state == ConnectivityState::NetworkUnavailable {
            self.portal_status = CaptivePortalStatus::Closed;
        }
        Ok(self.last_state != self.state)
    }

    pub fn open_portal(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        original_host: &str,
        portal_url: &str,
        browser: PortalBrowserStatus,
        cross_host_confirmed: bool,
        now_ms: u64,
        expires_at_ms: Option<u64>,
    ) -> Result<CaptivePortalSession, NetworkAccessError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        self.check_time(now_ms)?;
        if browser != PortalBrowserStatus::Available {
            return Err(NetworkAccessError::BrowserUnavailable);
        }
        if original_host.is_empty()
            || original_host.len() > 128
            || portal_url.len() > 256
            || !valid_portal_url(portal_url)
        {
            return Err(NetworkAccessError::InvalidUrl);
        }
        let url_host = url_host(portal_url).ok_or(NetworkAccessError::InvalidUrl)?;
        if url_host != original_host && !cross_host_confirmed {
            return Err(NetworkAccessError::CrossHostRedirectRequiresConfirmation);
        }
        if self.session_count == SESSIONS {
            return Err(NetworkAccessError::SessionNotFound);
        }
        let id = self.next_session_id;
        self.next_session_id = self
            .next_session_id
            .checked_add(1)
            .ok_or(NetworkAccessError::SessionExpired)?;
        let mut original = [0u8; 128];
        let mut url = [0u8; 256];
        original[..original_host.len()].copy_from_slice(original_host.as_bytes());
        url[..portal_url.len()].copy_from_slice(portal_url.as_bytes());
        let session = CaptivePortalSession {
            id,
            original_host_len: original_host.len() as u8,
            portal_url_len: portal_url.len() as u16,
            original_host: original,
            portal_url: url,
            status: CaptivePortalStatus::Opening,
            expires_at_ms,
        };
        self.sessions[self.session_count] = Some(session);
        self.session_count += 1;
        self.portal_status = CaptivePortalStatus::Opening;
        Ok(session)
    }

    pub fn set_portal_status(
        &mut self,
        id: u64,
        status: CaptivePortalStatus,
        now_ms: u64,
    ) -> Result<(), NetworkAccessError> {
        self.check_time(now_ms)?;
        let session = self
            .sessions
            .iter_mut()
            .flatten()
            .find(|session| session.id == id)
            .ok_or(NetworkAccessError::SessionNotFound)?;
        if session
            .expires_at_ms
            .is_some_and(|expires| expires <= now_ms)
        {
            session.status = CaptivePortalStatus::Expired;
            self.portal_status = CaptivePortalStatus::Expired;
            return Err(NetworkAccessError::SessionExpired);
        }
        session.status = status;
        self.portal_status = status;
        if status == CaptivePortalStatus::Authenticated {
            self.state = ConnectivityState::Authenticated;
        }
        Ok(())
    }

    pub fn close_portal(&mut self, id: u64) -> Result<(), NetworkAccessError> {
        let index = self
            .sessions
            .iter()
            .position(|session| session.is_some_and(|session| session.id == id))
            .ok_or(NetworkAccessError::SessionNotFound)?;
        self.sessions[index] = None;
        for move_index in index..self.session_count - 1 {
            self.sessions[move_index] = self.sessions[move_index + 1];
        }
        self.session_count -= 1;
        self.sessions[self.session_count] = None;
        self.portal_status = CaptivePortalStatus::Closed;
        Ok(())
    }

    pub fn expire_sessions(&mut self, now_ms: u64) -> Result<usize, NetworkAccessError> {
        self.check_time(now_ms)?;
        let mut expired = 0usize;
        for session in &mut self.sessions {
            if session.is_some_and(|session| {
                session
                    .expires_at_ms
                    .is_some_and(|expires| expires <= now_ms)
            }) {
                if let Some(session) = session {
                    session.status = CaptivePortalStatus::Expired;
                }
                expired += 1;
            }
        }
        if expired > 0 {
            self.portal_status = CaptivePortalStatus::Expired;
        }
        Ok(expired)
    }

    fn check_time(&mut self, now_ms: u64) -> Result<(), NetworkAccessError> {
        if now_ms < self.last_now_ms {
            return Err(NetworkAccessError::ClockMovedBackwards);
        }
        self.last_now_ms = now_ms;
        Ok(())
    }
}

impl<const PROFILES: usize, const SESSIONS: usize> Default
    for NetworkAccessManager<PROFILES, SESSIONS>
{
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProxyMode {
    Disabled,
    Manual,
    PacUrl,
    System,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    pub proxy_host_len: u8,
    pub proxy_host: [u8; 128],
    pub proxy_port: u16,
}

impl ProxyConfig {
    pub const fn disabled() -> Self {
        Self {
            mode: ProxyMode::Disabled,
            proxy_host_len: 0,
            proxy_host: [0; 128],
            proxy_port: 0,
        }
    }

    pub fn manual(host: &str, port: u16) -> Result<Self, NetworkAccessError> {
        if host.is_empty() || host.len() > 128 || port == 0 || host.contains(['/', '\\', '@', '\0'])
        {
            return Err(NetworkAccessError::InvalidProxy);
        }
        let mut bytes = [0u8; 128];
        bytes[..host.len()].copy_from_slice(host.as_bytes());
        Ok(Self {
            mode: ProxyMode::Manual,
            proxy_host_len: host.len() as u8,
            proxy_host: bytes,
            proxy_port: port,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetworkProfile {
    pub id: u32,
    pub name_len: u8,
    pub name: [u8; 64],
    pub trusted: bool,
    pub has_saved_credentials: bool,
    pub static_ipv4: Option<Ipv4Address>,
    pub proxy: ProxyConfig,
}

impl NetworkProfile {
    pub fn name(&self) -> Option<&str> {
        core::str::from_utf8(&self.name[..self.name_len as usize]).ok()
    }
}

pub struct NetworkProfileStore<const LIMIT: usize> {
    profiles: [Option<NetworkProfile>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> NetworkProfileStore<LIMIT> {
    pub const fn new() -> Self {
        Self {
            profiles: [None; LIMIT],
            count: 0,
        }
    }

    pub fn save(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        profile: NetworkProfile,
    ) -> Result<(), NetworkAccessError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        if profile.name_len == 0 || profile.name_len > 64 {
            return Err(NetworkAccessError::InvalidUrl);
        }
        if let Some(existing) = self.profiles[..self.count]
            .iter_mut()
            .flatten()
            .find(|entry| entry.id == profile.id)
        {
            if profile.has_saved_credentials
                && existing.has_saved_credentials
                && profile.id != existing.id
            {
                return Err(NetworkAccessError::CredentialsRejected);
            }
            *existing = profile;
            return Ok(());
        }
        if self.count == LIMIT {
            return Err(NetworkAccessError::ProfileCapacityReached);
        }
        self.profiles[self.count] = Some(profile);
        self.count += 1;
        Ok(())
    }

    pub fn forget(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u32,
    ) -> Result<(), NetworkAccessError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        let index = self.profiles[..self.count]
            .iter()
            .position(|profile| profile.is_some_and(|profile| profile.id == id))
            .ok_or(NetworkAccessError::ProfileNotFound)?;
        self.profiles[index] = None;
        for move_index in index..self.count - 1 {
            self.profiles[move_index] = self.profiles[move_index + 1];
        }
        self.count -= 1;
        self.profiles[self.count] = None;
        Ok(())
    }

    pub fn profile(&self, id: u32) -> Option<NetworkProfile> {
        self.profiles[..self.count]
            .iter()
            .flatten()
            .find(|profile| profile.id == id)
            .copied()
    }

    pub fn profiles(&self) -> impl Iterator<Item = NetworkProfile> + '_ {
        self.profiles[..self.count].iter().flatten().copied()
    }
}

fn valid_portal_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url.contains('@')
        && !url.contains(['\0', '\n', '\r', '\\'])
}

fn url_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host_end = rest.find(['/', ':', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..host_end];
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_evidence_distinguishes_internet_and_captive_portal() {
        let internet = ProbeEvidence {
            gateway_reachable: true,
            dns_working: true,
            dns_redirected: false,
            http_response_received: true,
            http_redirected: false,
            http_redirect_location_present: false,
            tls_status: TlsStatus::Verified,
        };
        assert_eq!(internet.evaluate(), ConnectivityState::InternetAvailable);
        let portal = ProbeEvidence {
            gateway_reachable: true,
            dns_working: true,
            dns_redirected: false,
            http_response_received: true,
            http_redirected: true,
            http_redirect_location_present: true,
            tls_status: TlsStatus::Unknown,
        };
        assert_eq!(portal.evaluate(), ConnectivityState::CaptivePortal);
        let unavailable = ProbeEvidence {
            gateway_reachable: false,
            dns_working: false,
            dns_redirected: false,
            http_response_received: false,
            http_redirected: false,
            http_redirect_location_present: false,
            tls_status: TlsStatus::Failed,
        };
        assert_eq!(
            unavailable.evaluate(),
            ConnectivityState::NetworkUnavailable
        );
    }

    #[test]
    fn credential_is_redacted_and_zeroized() {
        let mut credential = CredentialBuffer::new(b"voucher").unwrap();
        assert_eq!(credential.as_bytes(), b"voucher");
        assert_eq!(format!("{credential:?}"), "CredentialBuffer([REDACTED])");
        credential.clear();
        assert_eq!(credential.as_bytes(), b"");
    }

    #[test]
    fn portal_url_is_validated_and_cross_host_redirect_is_guarded() {
        assert!(valid_portal_url("https://login.example.com/portal"));
        assert!(!valid_portal_url("javascript:alert(1)"));
        assert_eq!(
            url_host("http://login.example.com:8080/portal"),
            Some("login.example.com")
        );
    }

    #[test]
    fn proxy_configuration_rejects_credentials_and_invalid_hosts() {
        assert_eq!(
            ProxyConfig::manual("user@proxy.local", 8080),
            Err(NetworkAccessError::InvalidProxy)
        );
        assert_eq!(
            ProxyConfig::manual("proxy.local", 0),
            Err(NetworkAccessError::InvalidProxy)
        );
    }
}
