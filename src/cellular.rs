use core::fmt;

use zeroize::Zeroize;

use crate::security::{AccountId, AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

pub const MAX_APN_BYTES: usize = 100;
pub const MAX_SECRET_BYTES: usize = 64;
pub const MAX_MESSAGE_BYTES: usize = 280;
pub const MAX_PHONE_BYTES: usize = 24;
pub const MAX_OPERATOR_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellularError {
    CapacityReached,
    InvalidInput,
    ModemNotFound,
    SimNotFound,
    ProfileNotFound,
    MessageNotFound,
    Unsupported,
    NotRegistered,
    VoiceUnsupported,
    SmsUnsupported,
    InvalidState,
    NotAuthorized,
    IdentifierExhausted,
    OutputTooSmall,
    EncodingUnsupported,
    Security(SecurityError),
}

impl From<SecurityError> for CellularError {
    fn from(error: SecurityError) -> Self {
        Self::Security(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModemTransport {
    AtCommand,
    UsbCdc,
    Mbim,
    Qmi,
    ModemManager,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkTechnology {
    Unknown,
    Gsm,
    Umts,
    Lte,
    Nr5g,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModemState {
    Detected,
    Disabled,
    Searching,
    Registered,
    Connected,
    Error,
    Disconnected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModemDescriptor {
    pub id: u32,
    pub vendor_id: u16,
    pub product_id: u16,
    pub transport: ModemTransport,
    pub voice_supported: bool,
    pub sms_supported: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModemStatus {
    pub descriptor: ModemDescriptor,
    pub state: ModemState,
    pub technology: NetworkTechnology,
    pub signal_percent: Option<u8>,
    pub roaming: bool,
    pub operator: [u8; MAX_OPERATOR_BYTES],
    pub operator_len: u8,
}

pub struct CellularManager<const MODEMS: usize> {
    modems: [Option<ModemStatus>; MODEMS],
    len: usize,
}

pub trait ModemBackend {
    fn descriptor(&self) -> ModemDescriptor;
    fn set_radio(&mut self, enabled: bool) -> Result<(), CellularError>;
    fn poll_status(&mut self) -> Result<ModemStatus, CellularError>;
    fn configure_network(
        &mut self,
        technology: NetworkTechnology,
        automatic_operator_selection: bool,
    ) -> Result<(), CellularError>;
    fn connect_data(
        &mut self,
        apn: &str,
        username: &[u8],
        password: &[u8],
        authentication: ApnAuthentication,
        ip_family: IpFamily,
    ) -> Result<(), CellularError>;
    fn disconnect_data(&mut self) -> Result<(), CellularError>;
}

impl<const MODEMS: usize> CellularManager<MODEMS> {
    pub const fn new() -> Self {
        Self {
            modems: [None; MODEMS],
            len: 0,
        }
    }

    /// Register only after a real bus or modem backend has identified the device.
    pub(crate) fn register_detected(
        &mut self,
        descriptor: ModemDescriptor,
    ) -> Result<(), CellularError> {
        if descriptor.id == 0
            || self.modems[..self.len]
                .iter()
                .flatten()
                .any(|modem| modem.descriptor.id == descriptor.id)
        {
            return Err(CellularError::InvalidInput);
        }
        if self.len == MODEMS {
            return Err(CellularError::CapacityReached);
        }
        self.modems[self.len] = Some(ModemStatus {
            descriptor,
            state: ModemState::Detected,
            technology: NetworkTechnology::Unknown,
            signal_percent: None,
            roaming: false,
            operator: [0; MAX_OPERATOR_BYTES],
            operator_len: 0,
        });
        self.len += 1;
        Ok(())
    }

    pub(crate) fn remove(&mut self, id: u32) -> Result<(), CellularError> {
        let index = self.index(id).ok_or(CellularError::ModemNotFound)?;
        for move_index in index..self.len - 1 {
            self.modems[move_index] = self.modems[move_index + 1];
        }
        self.len -= 1;
        self.modems[self.len] = None;
        Ok(())
    }

    pub(crate) fn set_radio(&mut self, id: u32, enabled: bool) -> Result<(), CellularError> {
        let status = self.status_mut(id)?;
        status.state = if enabled {
            ModemState::Searching
        } else {
            ModemState::Disabled
        };
        if !enabled {
            status.technology = NetworkTechnology::Unknown;
            status.signal_percent = None;
            status.roaming = false;
            status.operator.fill(0);
            status.operator_len = 0;
        }
        Ok(())
    }

    /// Apply a state snapshot reported by a modem backend; unsupported technologies stay Unknown.
    pub(crate) fn update_network(
        &mut self,
        id: u32,
        state: ModemState,
        technology: NetworkTechnology,
        signal_percent: Option<u8>,
        roaming: bool,
        operator: Option<&str>,
    ) -> Result<(), CellularError> {
        if signal_percent.is_some_and(|signal| signal > 100) {
            return Err(CellularError::InvalidInput);
        }
        if matches!(
            state,
            ModemState::Disabled | ModemState::Disconnected | ModemState::Error
        ) && (technology != NetworkTechnology::Unknown || signal_percent.is_some())
        {
            return Err(CellularError::InvalidState);
        }
        let mut operator_bytes = [0; MAX_OPERATOR_BYTES];
        let mut operator_len = if let Some(operator) = operator {
            if operator.len() > MAX_OPERATOR_BYTES || operator.as_bytes().contains(&0) {
                return Err(CellularError::InvalidInput);
            }
            operator_bytes[..operator.len()].copy_from_slice(operator.as_bytes());
            operator.len() as u8
        } else {
            0
        };
        if state != ModemState::Registered && state != ModemState::Connected {
            operator_bytes.fill(0);
            operator_len = 0;
            if roaming {
                return Err(CellularError::InvalidState);
            }
        }
        let status = self.status_mut(id)?;
        status.state = state;
        status.technology = technology;
        status.signal_percent = signal_percent;
        status.roaming = roaming;
        status.operator = operator_bytes;
        status.operator_len = operator_len;
        Ok(())
    }

    pub fn configure_network(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl ModemBackend,
        id: u32,
        technology: NetworkTechnology,
        automatic_operator_selection: bool,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        if self.status(id).is_none() || backend.descriptor().id != id {
            return Err(CellularError::ModemNotFound);
        }
        backend.configure_network(technology, automatic_operator_selection)
    }

    pub(crate) fn status(&self, id: u32) -> Option<ModemStatus> {
        self.modems[..self.len]
            .iter()
            .flatten()
            .find(|modem| modem.descriptor.id == id)
            .copied()
    }

    pub(crate) fn devices(&self) -> impl Iterator<Item = ModemStatus> + '_ {
        self.modems[..self.len].iter().flatten().copied()
    }

    pub fn has_voice_capable_modem(&self) -> bool {
        self.devices().any(|modem| modem.descriptor.voice_supported)
    }

    pub fn has_sms_capable_modem(&self) -> bool {
        self.devices().any(|modem| modem.descriptor.sms_supported)
    }

    pub fn status_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u32,
    ) -> Result<ModemStatus, CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        self.status(id).ok_or(CellularError::ModemNotFound)
    }

    pub fn devices_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<impl Iterator<Item = ModemStatus> + '_, CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        Ok(self.devices())
    }

    pub fn set_radio_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl ModemBackend,
        id: u32,
        enabled: bool,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        if backend.descriptor().id != id {
            return Err(CellularError::ModemNotFound);
        }
        backend.set_radio(enabled)?;
        self.set_radio(id, enabled)
    }

    fn index(&self, id: u32) -> Option<usize> {
        self.modems[..self.len]
            .iter()
            .position(|modem| modem.is_some_and(|modem| modem.descriptor.id == id))
    }

    fn status_mut(&mut self, id: u32) -> Result<&mut ModemStatus, CellularError> {
        self.modems[..self.len]
            .iter_mut()
            .flatten()
            .find(|modem| modem.descriptor.id == id)
            .ok_or(CellularError::ModemNotFound)
    }
}

impl<const MODEMS: usize> Default for CellularManager<MODEMS> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SimState {
    Absent,
    Locked,
    Ready,
    Error,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct SimStatus {
    pub slot: u8,
    pub state: SimState,
    pub pin_retries_remaining: Option<u8>,
    pub puk_retries_remaining: Option<u8>,
    pub multi_sim: bool,
    identifier: [u8; 24],
    identifier_len: u8,
}

impl fmt::Debug for SimStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SimStatus")
            .field("slot", &self.slot)
            .field("state", &self.state)
            .field("pin_retries_remaining", &self.pin_retries_remaining)
            .field("puk_retries_remaining", &self.puk_retries_remaining)
            .field("multi_sim", &self.multi_sim)
            .field("identifier", &"[REDACTED]")
            .finish()
    }
}

pub trait SimUnlockBackend {
    fn unlock_pin(&mut self, slot: u8, pin: &[u8]) -> Result<(), CellularError>;
    fn unlock_puk(&mut self, slot: u8, puk: &[u8], new_pin: &[u8]) -> Result<(), CellularError>;
}

pub struct SimManager<const SLOTS: usize> {
    slots: [Option<SimStatus>; SLOTS],
    len: usize,
    preferred_slot: Option<u8>,
}

impl<const SLOTS: usize> SimManager<SLOTS> {
    pub const fn new() -> Self {
        Self {
            slots: [None; SLOTS],
            len: 0,
            preferred_slot: None,
        }
    }

    pub(crate) fn update_slot(
        &mut self,
        slot: u8,
        state: SimState,
        pin_retries_remaining: Option<u8>,
        puk_retries_remaining: Option<u8>,
        multi_sim: bool,
        identifier: Option<&[u8]>,
    ) -> Result<(), CellularError> {
        if slot == 0
            || identifier.is_some_and(|value| {
                value.len() > 24 || value.iter().any(|byte| !byte.is_ascii_digit())
            })
        {
            return Err(CellularError::InvalidInput);
        }
        let index = if let Some(index) = self.slots[..self.len]
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.slot == slot))
        {
            index
        } else {
            if self.len == SLOTS {
                return Err(CellularError::CapacityReached);
            }
            let index = self.len;
            self.len += 1;
            index
        };
        let identifier = if state == SimState::Absent {
            ([0; 24], 0)
        } else if let Some(value) = identifier {
            let mut bytes = [0; 24];
            bytes[..value.len()].copy_from_slice(value);
            (bytes, value.len() as u8)
        } else {
            self.slots[index].map_or(([0; 24], 0), |entry| {
                (entry.identifier, entry.identifier_len)
            })
        };
        self.slots[index] = Some(SimStatus {
            slot,
            state,
            pin_retries_remaining,
            puk_retries_remaining,
            multi_sim,
            identifier: identifier.0,
            identifier_len: identifier.1,
        });
        if state == SimState::Absent && self.preferred_slot == Some(slot) {
            self.preferred_slot = None;
        }
        Ok(())
    }

    pub fn identifier(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        slot: u8,
    ) -> Result<Option<([u8; 24], u8)>, CellularError> {
        accounts.authorize(principal, Capability::ReadSimIdentity)?;
        let sim = self
            .slots
            .iter()
            .flatten()
            .find(|entry| entry.slot == slot)
            .ok_or(CellularError::SimNotFound)?;
        Ok((sim.identifier_len > 0).then_some((sim.identifier, sim.identifier_len)))
    }

    fn unlock_pin(
        &mut self,
        backend: &mut impl SimUnlockBackend,
        slot: u8,
        pin: &[u8],
    ) -> Result<(), CellularError> {
        if !valid_pin(pin) {
            return Err(CellularError::InvalidInput);
        }
        let sim = self.slot_mut(slot)?;
        if sim.state != SimState::Locked {
            return Err(CellularError::InvalidState);
        }
        backend.unlock_pin(slot, pin)?;
        sim.state = SimState::Ready;
        sim.pin_retries_remaining = None;
        Ok(())
    }

    fn unlock_puk(
        &mut self,
        backend: &mut impl SimUnlockBackend,
        slot: u8,
        puk: &[u8],
        new_pin: &[u8],
    ) -> Result<(), CellularError> {
        if puk.len() != 8 || !puk.iter().all(u8::is_ascii_digit) || !valid_pin(new_pin) {
            return Err(CellularError::InvalidInput);
        }
        let sim = self.slot_mut(slot)?;
        if sim.state != SimState::Locked {
            return Err(CellularError::InvalidState);
        }
        backend.unlock_puk(slot, puk, new_pin)?;
        sim.state = SimState::Ready;
        sim.pin_retries_remaining = None;
        sim.puk_retries_remaining = None;
        Ok(())
    }

    fn set_preferred(&mut self, slot: u8) -> Result<(), CellularError> {
        if !self
            .slots
            .iter()
            .flatten()
            .any(|sim| sim.slot == slot && sim.state == SimState::Ready)
        {
            return Err(CellularError::SimNotFound);
        }
        self.preferred_slot = Some(slot);
        Ok(())
    }

    pub fn set_preferred_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        slot: u8,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        self.set_preferred(slot)
    }

    pub fn unlock_pin_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl SimUnlockBackend,
        slot: u8,
        pin: &[u8],
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        self.unlock_pin(backend, slot, pin)
    }

    pub fn unlock_puk_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl SimUnlockBackend,
        slot: u8,
        puk: &[u8],
        new_pin: &[u8],
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        self.unlock_puk(backend, slot, puk, new_pin)
    }

    pub const fn preferred_slot(&self) -> Option<u8> {
        self.preferred_slot
    }

    pub(crate) fn status(&self, slot: u8) -> Option<SimStatus> {
        self.slots
            .iter()
            .flatten()
            .find(|sim| sim.slot == slot)
            .copied()
    }

    pub fn status_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        slot: u8,
    ) -> Result<SimStatus, CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        self.status(slot).ok_or(CellularError::SimNotFound)
    }

    fn slot_mut(&mut self, slot: u8) -> Result<&mut SimStatus, CellularError> {
        self.slots[..self.len]
            .iter_mut()
            .flatten()
            .find(|sim| sim.slot == slot)
            .ok_or(CellularError::SimNotFound)
    }
}

impl<const SLOTS: usize> Default for SimManager<SLOTS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const SLOTS: usize> Drop for SimManager<SLOTS> {
    fn drop(&mut self) {
        for sim in self.slots.iter_mut().flatten() {
            sim.identifier.zeroize();
            sim.identifier_len = 0;
        }
    }
}

fn valid_pin(pin: &[u8]) -> bool {
    (4..=8).contains(&pin.len()) && pin.iter().all(u8::is_ascii_digit)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApnAuthentication {
    None,
    Pap,
    Chap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IpFamily {
    Ipv4,
    Ipv6,
    Ipv4v6,
}

pub struct SecretBytes {
    bytes: [u8; MAX_SECRET_BYTES],
    len: u8,
}

impl SecretBytes {
    pub fn new(value: &[u8]) -> Result<Self, CellularError> {
        if value.len() > MAX_SECRET_BYTES || value.contains(&0) {
            return Err(CellularError::InvalidInput);
        }
        let mut bytes = [0; MAX_SECRET_BYTES];
        bytes[..value.len()].copy_from_slice(value);
        Ok(Self {
            bytes,
            len: value.len() as u8,
        })
    }

    fn expose_to_backend(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretBytes([REDACTED])")
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.bytes.zeroize();
        self.len = 0;
    }
}

pub struct ApnProfile {
    pub id: u32,
    pub sim_slot: u8,
    apn: [u8; MAX_APN_BYTES],
    apn_len: u8,
    pub authentication: ApnAuthentication,
    pub ip_family: IpFamily,
    username: SecretBytes,
    password: SecretBytes,
    pub is_default: bool,
}

impl fmt::Debug for ApnProfile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApnProfile")
            .field("id", &self.id)
            .field("sim_slot", &self.sim_slot)
            .field("apn_len", &self.apn_len)
            .field("authentication", &self.authentication)
            .field("ip_family", &self.ip_family)
            .field("username", &self.username)
            .field("password", &self.password)
            .field("is_default", &self.is_default)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApnSummary {
    pub id: u32,
    pub sim_slot: u8,
    pub apn: [u8; MAX_APN_BYTES],
    pub apn_len: u8,
    pub authentication: ApnAuthentication,
    pub ip_family: IpFamily,
    pub has_credentials: bool,
    pub is_default: bool,
}

pub struct ApnManager<const PROFILES: usize> {
    profiles: [Option<ApnProfile>; PROFILES],
    len: usize,
    next_id: u32,
}

impl<const PROFILES: usize> ApnManager<PROFILES> {
    pub const fn new() -> Self {
        Self {
            profiles: [const { None }; PROFILES],
            len: 0,
            next_id: 1,
        }
    }

    pub fn add(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        sim_slot: u8,
        apn: &str,
        username: &[u8],
        password: &[u8],
        authentication: ApnAuthentication,
        ip_family: IpFamily,
        is_default: bool,
    ) -> Result<u32, CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        if sim_slot == 0
            || apn.is_empty()
            || apn.len() > MAX_APN_BYTES
            || apn
                .bytes()
                .any(|byte| !(byte.is_ascii_alphanumeric() || b".-_".contains(&byte)))
            || self.len == PROFILES
            || username.len() > MAX_SECRET_BYTES
            || password.len() > MAX_SECRET_BYTES
        {
            return Err(if self.len == PROFILES {
                CellularError::CapacityReached
            } else {
                CellularError::InvalidInput
            });
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or(CellularError::IdentifierExhausted)?;
        let username = SecretBytes::new(username)?;
        let password = SecretBytes::new(password)?;
        let mut profile = ApnProfile {
            id,
            sim_slot,
            apn: [0; MAX_APN_BYTES],
            apn_len: apn.len() as u8,
            authentication,
            ip_family,
            username,
            password,
            is_default: false,
        };
        profile.apn[..apn.len()].copy_from_slice(apn.as_bytes());
        if is_default {
            for existing in self.profiles[..self.len].iter_mut().flatten() {
                if existing.sim_slot == sim_slot {
                    existing.is_default = false;
                }
            }
        }
        self.profiles[self.len] = Some(profile);
        self.len += 1;
        if is_default {
            self.profiles[self.len - 1].as_mut().unwrap().is_default = true;
        }
        Ok(id)
    }

    pub fn set_default(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u32,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        let slot = self.profiles[..self.len]
            .iter()
            .flatten()
            .find(|profile| profile.id == id)
            .map(|profile| profile.sim_slot)
            .ok_or(CellularError::ProfileNotFound)?;
        for profile in self.profiles[..self.len].iter_mut().flatten() {
            if profile.sim_slot == slot {
                profile.is_default = profile.id == id;
            }
        }
        Ok(())
    }

    pub fn remove(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u32,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        let index = self.profiles[..self.len]
            .iter()
            .position(|profile| profile.as_ref().is_some_and(|profile| profile.id == id))
            .ok_or(CellularError::ProfileNotFound)?;
        self.profiles[index] = None;
        for move_index in index..self.len - 1 {
            self.profiles[move_index] = self.profiles[move_index + 1].take();
        }
        self.len -= 1;
        self.profiles[self.len] = None;
        Ok(())
    }

    pub(crate) fn summaries(&self) -> impl Iterator<Item = ApnSummary> + '_ {
        self.profiles[..self.len]
            .iter()
            .flatten()
            .map(|profile| ApnSummary {
                id: profile.id,
                sim_slot: profile.sim_slot,
                apn: profile.apn,
                apn_len: profile.apn_len,
                authentication: profile.authentication,
                ip_family: profile.ip_family,
                has_credentials: profile.username.len != 0 || profile.password.len != 0,
                is_default: profile.is_default,
            })
    }

    pub fn summaries_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<impl Iterator<Item = ApnSummary> + '_, CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        Ok(self.summaries())
    }

    pub fn with_default_profile<R>(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        sim_slot: u8,
        use_profile: impl FnOnce(ApnSummary, &[u8], &[u8]) -> R,
    ) -> Result<R, CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        let profile = self.profiles[..self.len]
            .iter()
            .flatten()
            .find(|profile| profile.sim_slot == sim_slot && profile.is_default)
            .ok_or(CellularError::ProfileNotFound)?;
        Ok(use_profile(
            ApnSummary {
                id: profile.id,
                sim_slot: profile.sim_slot,
                apn: profile.apn,
                apn_len: profile.apn_len,
                authentication: profile.authentication,
                ip_family: profile.ip_family,
                has_credentials: profile.username.len != 0 || profile.password.len != 0,
                is_default: profile.is_default,
            },
            profile.username.expose_to_backend(),
            profile.password.expose_to_backend(),
        ))
    }
}

impl<const PROFILES: usize> Default for ApnManager<PROFILES> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DataUsage {
    pub received_bytes: u64,
    pub transmitted_bytes: u64,
    pub warning_limit_bytes: Option<u64>,
    pub roaming_allowed: bool,
}

pub struct MobileDataManager {
    enabled: bool,
    connected: bool,
    connected_roaming: bool,
    usage: DataUsage,
}

impl MobileDataManager {
    pub const fn new() -> Self {
        Self {
            enabled: false,
            connected: false,
            connected_roaming: false,
            usage: DataUsage {
                received_bytes: 0,
                transmitted_bytes: 0,
                warning_limit_bytes: None,
                roaming_allowed: false,
            },
        }
    }

    pub fn set_enabled(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        enabled: bool,
        backend: &mut impl ModemBackend,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        if !enabled && self.connected {
            backend.disconnect_data()?;
            self.connected = false;
            self.connected_roaming = false;
        }
        self.enabled = enabled;
        Ok(())
    }

    pub(crate) fn report_connection(
        &mut self,
        enabled: bool,
        registered: bool,
        roaming: bool,
    ) -> Result<(), CellularError> {
        if enabled && (!self.enabled || !registered || (roaming && !self.usage.roaming_allowed)) {
            return Err(CellularError::NotRegistered);
        }
        self.connected = enabled;
        self.connected_roaming = enabled && roaming;
        Ok(())
    }

    pub fn connect<const PROFILES: usize>(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl ModemBackend,
        apns: &ApnManager<PROFILES>,
        sim_slot: u8,
        modem: ModemStatus,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        if !self.enabled
            || backend.descriptor() != modem.descriptor
            || !matches!(modem.state, ModemState::Registered | ModemState::Connected)
            || (modem.roaming && !self.usage.roaming_allowed)
        {
            return Err(CellularError::NotRegistered);
        }
        apns.with_default_profile(
            accounts,
            principal,
            sim_slot,
            |profile, username, password| {
                let apn = core::str::from_utf8(&profile.apn[..profile.apn_len as usize])
                    .map_err(|_| CellularError::InvalidInput)?;
                backend.connect_data(
                    apn,
                    username,
                    password,
                    profile.authentication,
                    profile.ip_family,
                )
            },
        )??;
        self.connected = true;
        self.connected_roaming = modem.roaming;
        Ok(())
    }

    pub fn disconnect(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl ModemBackend,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        backend.disconnect_data()?;
        self.connected = false;
        self.connected_roaming = false;
        Ok(())
    }

    pub(crate) fn report_usage(&mut self, received: u64, transmitted: u64) {
        self.usage.received_bytes = self.usage.received_bytes.saturating_add(received);
        self.usage.transmitted_bytes = self.usage.transmitted_bytes.saturating_add(transmitted);
    }

    pub fn configure_limits(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl ModemBackend,
        warning_limit_bytes: Option<u64>,
        roaming_allowed: bool,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        if warning_limit_bytes == Some(0) {
            return Err(CellularError::InvalidInput);
        }
        if self.connected && self.connected_roaming && !roaming_allowed {
            backend.disconnect_data()?;
            self.connected = false;
            self.connected_roaming = false;
        }
        self.usage.warning_limit_bytes = warning_limit_bytes;
        self.usage.roaming_allowed = roaming_allowed;
        Ok(())
    }

    pub(crate) const fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) const fn connected(&self) -> bool {
        self.connected
    }

    pub(crate) const fn usage(&self) -> DataUsage {
        self.usage
    }

    pub fn usage_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<DataUsage, CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        Ok(self.usage)
    }

    pub fn warning_reached(&self) -> bool {
        self.usage.warning_limit_bytes.is_some_and(|limit| {
            self.usage
                .received_bytes
                .saturating_add(self.usage.transmitted_bytes)
                >= limit
        })
    }
}

impl Default for MobileDataManager {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsEncoding {
    Gsm7,
    Ucs2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EncodedSms {
    pub encoding: SmsEncoding,
    pub bytes_written: usize,
    pub units: usize,
}

pub fn encode_sms(text: &str, output: &mut [u8]) -> Result<EncodedSms, CellularError> {
    if text.is_empty()
        || text
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\r'))
    {
        return Err(CellularError::InvalidInput);
    }
    let mut septets = [0u8; 160];
    let mut septet_count = 0;
    let mut can_encode_gsm = true;
    for character in text.chars() {
        if let Some(septet) = gsm7_code(character) {
            if septet_count == septets.len() {
                can_encode_gsm = false;
                break;
            }
            septets[septet_count] = septet;
            septet_count += 1;
        } else {
            can_encode_gsm = false;
            break;
        }
    }
    if can_encode_gsm {
        let required = septet_count.saturating_mul(7).div_ceil(8);
        if required > output.len() {
            return Err(CellularError::OutputTooSmall);
        }
        output[..required].fill(0);
        for (index, septet) in septets[..septet_count].iter().copied().enumerate() {
            let bit_offset = index * 7;
            let byte_index = bit_offset / 8;
            let shift = bit_offset % 8;
            output[byte_index] |= septet << shift;
            if shift > 1 {
                output[byte_index + 1] |= septet >> (8 - shift);
            }
        }
        return Ok(EncodedSms {
            encoding: SmsEncoding::Gsm7,
            bytes_written: required,
            units: septet_count,
        });
    }

    if text.chars().any(|character| character as u32 > 0xffff) {
        return Err(CellularError::EncodingUnsupported);
    }
    let utf16_units = text.encode_utf16().count();
    let required = utf16_units
        .checked_mul(2)
        .ok_or(CellularError::OutputTooSmall)?;
    if required > 140 || required > output.len() {
        return Err(CellularError::OutputTooSmall);
    }
    for (index, unit) in text.encode_utf16().enumerate() {
        let [high, low] = unit.to_be_bytes();
        output[index * 2] = high;
        output[index * 2 + 1] = low;
    }
    Ok(EncodedSms {
        encoding: SmsEncoding::Ucs2,
        bytes_written: required,
        units: utf16_units,
    })
}

fn gsm7_code(character: char) -> Option<u8> {
    const GSM7: [char; 128] = [
        '@', '£', '$', '¥', 'è', 'é', 'ù', 'ì', 'ò', 'Ç', '\n', 'Ø', 'ø', '\r', 'Å', 'å', 'Δ', '_',
        'Φ', 'Γ', 'Λ', 'Ω', 'Π', 'Ψ', 'Σ', 'Θ', 'Ξ', '\u{1b}', 'Æ', 'æ', 'ß', 'É', ' ', '!', '"',
        '#', '¤', '%', '&', '\'', '(', ')', '*', '+', ',', '-', '.', '/', '0', '1', '2', '3', '4',
        '5', '6', '7', '8', '9', ':', ';', '<', '=', '>', '?', '¡', 'A', 'B', 'C', 'D', 'E', 'F',
        'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X',
        'Y', 'Z', 'Ä', 'Ö', 'Ñ', 'Ü', '§', '¿', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j',
        'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', 'ä', 'ö',
        'ñ', 'ü', 'à',
    ];
    GSM7.iter()
        .position(|candidate| *candidate == character)
        .map(|code| code as u8)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageDirection {
    Incoming,
    Outgoing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryStatus {
    Draft,
    Queued,
    Sent,
    Delivered,
    Failed,
    Received,
}

#[derive(Eq, PartialEq)]
pub struct MessageRecord {
    pub id: u64,
    pub owner: AccountId,
    pub sim_slot: u8,
    pub direction: MessageDirection,
    pub status: DeliveryStatus,
    pub timestamp_ms: u64,
    phone: [u8; MAX_PHONE_BYTES],
    phone_len: u8,
    body: [u8; MAX_MESSAGE_BYTES],
    body_len: u16,
}

impl Drop for MessageRecord {
    fn drop(&mut self) {
        self.phone.zeroize();
        self.body.zeroize();
        self.phone_len = 0;
        self.body_len = 0;
    }
}

impl fmt::Debug for MessageRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MessageRecord")
            .field("id", &self.id)
            .field("owner", &self.owner)
            .field("sim_slot", &self.sim_slot)
            .field("direction", &self.direction)
            .field("status", &self.status)
            .field("timestamp_ms", &self.timestamp_ms)
            .field("phone", &"[REDACTED]")
            .field("body", &"[REDACTED]")
            .finish()
    }
}

impl MessageRecord {
    pub fn phone_number(&self) -> Result<&str, core::str::Utf8Error> {
        core::str::from_utf8(&self.phone[..self.phone_len as usize])
    }

    pub fn body(&self) -> Result<&str, core::str::Utf8Error> {
        core::str::from_utf8(&self.body[..self.body_len as usize])
    }
}

pub struct MessageStore<const MESSAGES: usize> {
    entries: [Option<MessageRecord>; MESSAGES],
    len: usize,
    next_id: u64,
}

impl<const MESSAGES: usize> MessageStore<MESSAGES> {
    pub const fn new() -> Self {
        Self {
            entries: [const { None }; MESSAGES],
            len: 0,
            next_id: 1,
        }
    }

    fn add(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        sim_slot: u8,
        direction: MessageDirection,
        status: DeliveryStatus,
        timestamp_ms: u64,
        phone_number: &str,
        body: &str,
    ) -> Result<u64, CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        if MESSAGES == 0
            || sim_slot == 0
            || phone_number.is_empty()
            || phone_number.len() > MAX_PHONE_BYTES
            || !valid_phone(phone_number)
            || body.len() > MAX_MESSAGE_BYTES
            || body.contains('\0')
        {
            return Err(CellularError::InvalidInput);
        }
        if self.len == MESSAGES {
            return Err(CellularError::CapacityReached);
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or(CellularError::IdentifierExhausted)?;
        let mut phone = [0; MAX_PHONE_BYTES];
        phone[..phone_number.len()].copy_from_slice(phone_number.as_bytes());
        let mut message = [0; MAX_MESSAGE_BYTES];
        message[..body.len()].copy_from_slice(body.as_bytes());
        self.entries[self.len] = Some(MessageRecord {
            id,
            owner: principal.account_id(),
            sim_slot,
            direction,
            status,
            timestamp_ms,
            phone,
            phone_len: phone_number.len() as u8,
            body: message,
            body_len: body.len() as u16,
        });
        self.len += 1;
        Ok(id)
    }

    pub fn messages_for(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<impl Iterator<Item = &MessageRecord> + '_, CellularError> {
        accounts.authorize(principal, Capability::ReadPrivateMessages)?;
        let owner = principal.account_id();
        Ok(self.entries[..self.len]
            .iter()
            .flatten()
            .filter(move |message| message.owner == owner))
    }

    pub fn delete(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u64,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ReadPrivateMessages)?;
        let index = self.entries[..self.len]
            .iter()
            .position(|entry| {
                entry
                    .as_ref()
                    .is_some_and(|entry| entry.id == id && entry.owner == principal.account_id())
            })
            .ok_or(CellularError::MessageNotFound)?;
        drop(self.entries[index].take());
        for move_index in index..self.len - 1 {
            self.entries[move_index] = self.entries[move_index + 1].take();
        }
        self.len -= 1;
        self.entries[self.len] = None;
        Ok(())
    }

    fn update_status(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u64,
        status: DeliveryStatus,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        let message = self.entries[..self.len]
            .iter_mut()
            .flatten()
            .find(|message| message.id == id && message.owner == principal.account_id())
            .ok_or(CellularError::MessageNotFound)?;
        message.status = status;
        Ok(())
    }
}

impl<const MESSAGES: usize> Default for MessageStore<MESSAGES> {
    fn default() -> Self {
        Self::new()
    }
}

pub trait SmsBackend {
    fn modem_id(&self) -> u32;
    fn send_sms(
        &mut self,
        sim_slot: u8,
        phone_number: &str,
        encoding: SmsEncoding,
        payload: &[u8],
    ) -> Result<DeliveryStatus, CellularError>;
}

pub struct MessagingService;

impl MessagingService {
    pub fn send<const MESSAGES: usize>(
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        modem: ModemStatus,
        sim: SimStatus,
        backend: &mut impl SmsBackend,
        messages: &mut MessageStore<MESSAGES>,
        timestamp_ms: u64,
        phone_number: &str,
        body: &str,
    ) -> Result<u64, CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        if !modem.descriptor.sms_supported {
            return Err(CellularError::SmsUnsupported);
        }
        if backend.modem_id() != modem.descriptor.id
            || !matches!(modem.state, ModemState::Registered | ModemState::Connected)
        {
            return Err(CellularError::NotRegistered);
        }
        if sim.state != SimState::Ready {
            return Err(CellularError::InvalidState);
        }
        let mut payload = [0; 140];
        let encoded = encode_sms(body, &mut payload)?;
        let id = messages.add(
            accounts,
            principal,
            sim.slot,
            MessageDirection::Outgoing,
            DeliveryStatus::Queued,
            timestamp_ms,
            phone_number,
            body,
        )?;
        let delivery = backend.send_sms(
            sim.slot,
            phone_number,
            encoded.encoding,
            &payload[..encoded.bytes_written],
        );
        match delivery {
            Ok(status @ (DeliveryStatus::Sent | DeliveryStatus::Delivered)) => {
                messages.update_status(accounts, principal, id, status)?;
                Ok(id)
            }
            Ok(_) => {
                messages.update_status(accounts, principal, id, DeliveryStatus::Failed)?;
                Err(CellularError::InvalidState)
            }
            Err(error) => {
                messages.update_status(accounts, principal, id, DeliveryStatus::Failed)?;
                Err(error)
            }
        }
    }
}

fn valid_phone(phone: &str) -> bool {
    let mut bytes = phone.bytes();
    let first = bytes.next();
    let Some(first) = first else {
        return false;
    };
    if first != b'+' && !first.is_ascii_digit() {
        return false;
    }
    let mut has_digit = first.is_ascii_digit();
    for byte in bytes {
        if byte.is_ascii_digit() {
            has_digit = true;
        } else if !matches!(byte, b' ' | b'-' | b'(' | b')') {
            return false;
        }
    }
    has_digit
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallState {
    Idle,
    Dialing,
    Ringing,
    Active,
    Held,
}

pub trait VoiceCallBackend {
    fn modem_id(&self) -> u32;
    fn dial(&mut self, number: &str) -> Result<(), CellularError>;
    fn answer(&mut self) -> Result<(), CellularError>;
    fn reject(&mut self) -> Result<(), CellularError>;
    fn hang_up(&mut self) -> Result<(), CellularError>;
    fn hold(&mut self, held: bool) -> Result<(), CellularError>;
}

pub struct CallManager {
    state: CallState,
    started_at_ms: Option<u64>,
    modem_id: Option<u32>,
}

impl CallManager {
    pub const fn new() -> Self {
        Self {
            state: CallState::Idle,
            started_at_ms: None,
            modem_id: None,
        }
    }

    pub(crate) fn dial(
        &mut self,
        modem: ModemStatus,
        backend: &mut impl VoiceCallBackend,
        number: &str,
    ) -> Result<(), CellularError> {
        if !modem.descriptor.voice_supported {
            return Err(CellularError::VoiceUnsupported);
        }
        if backend.modem_id() != modem.descriptor.id
            || !matches!(modem.state, ModemState::Registered | ModemState::Connected)
        {
            return Err(CellularError::NotRegistered);
        }
        if self.state != CallState::Idle || !valid_phone(number) || number.len() > MAX_PHONE_BYTES {
            return Err(CellularError::InvalidState);
        }
        backend.dial(number)?;
        self.state = CallState::Dialing;
        self.modem_id = Some(modem.descriptor.id);
        Ok(())
    }

    pub fn dial_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        modem: ModemStatus,
        backend: &mut impl VoiceCallBackend,
        number: &str,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageCalls)?;
        self.dial(modem, backend, number)
    }

    pub(crate) fn incoming(
        &mut self,
        modem: ModemStatus,
        backend: &impl VoiceCallBackend,
    ) -> Result<(), CellularError> {
        if !modem.descriptor.voice_supported {
            return Err(CellularError::VoiceUnsupported);
        }
        if self.state != CallState::Idle
            || backend.modem_id() != modem.descriptor.id
            || !matches!(modem.state, ModemState::Registered | ModemState::Connected)
        {
            return Err(CellularError::InvalidState);
        }
        self.modem_id = Some(modem.descriptor.id);
        self.state = CallState::Ringing;
        Ok(())
    }

    pub(crate) fn report_connected(
        &mut self,
        modem_id: u32,
        now_ms: u64,
    ) -> Result<(), CellularError> {
        if self.state != CallState::Dialing || self.modem_id != Some(modem_id) {
            return Err(CellularError::InvalidState);
        }
        self.state = CallState::Active;
        self.started_at_ms = Some(now_ms);
        Ok(())
    }

    pub fn answer_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl VoiceCallBackend,
        now_ms: u64,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageCalls)?;
        self.ensure_backend(backend)?;
        self.answer(backend, now_ms)
    }

    pub fn reject_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl VoiceCallBackend,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageCalls)?;
        self.ensure_backend(backend)?;
        self.reject(backend)
    }

    pub fn end_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl VoiceCallBackend,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageCalls)?;
        self.ensure_backend(backend)?;
        self.end(backend)
    }

    pub fn set_held_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        backend: &mut impl VoiceCallBackend,
        held: bool,
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageCalls)?;
        self.ensure_backend(backend)?;
        self.set_held(backend, held)
    }

    fn ensure_backend(&self, backend: &impl VoiceCallBackend) -> Result<(), CellularError> {
        if self.modem_id == Some(backend.modem_id()) {
            Ok(())
        } else {
            Err(CellularError::ModemNotFound)
        }
    }

    fn answer(
        &mut self,
        backend: &mut impl VoiceCallBackend,
        now_ms: u64,
    ) -> Result<(), CellularError> {
        if self.state != CallState::Ringing {
            return Err(CellularError::InvalidState);
        }
        backend.answer()?;
        self.state = CallState::Active;
        self.started_at_ms = Some(now_ms);
        Ok(())
    }

    fn reject(&mut self, backend: &mut impl VoiceCallBackend) -> Result<(), CellularError> {
        if self.state != CallState::Ringing {
            return Err(CellularError::InvalidState);
        }
        backend.reject()?;
        self.state = CallState::Idle;
        self.modem_id = None;
        Ok(())
    }

    fn end(&mut self, backend: &mut impl VoiceCallBackend) -> Result<(), CellularError> {
        if !matches!(
            self.state,
            CallState::Dialing | CallState::Ringing | CallState::Active | CallState::Held
        ) {
            return Err(CellularError::InvalidState);
        }
        backend.hang_up()?;
        self.state = CallState::Idle;
        self.started_at_ms = None;
        self.modem_id = None;
        Ok(())
    }

    fn set_held(
        &mut self,
        backend: &mut impl VoiceCallBackend,
        held: bool,
    ) -> Result<(), CellularError> {
        if self.state
            != if held {
                CallState::Active
            } else {
                CallState::Held
            }
        {
            return Err(CellularError::InvalidState);
        }
        backend.hold(held)?;
        self.state = if held {
            CallState::Held
        } else {
            CallState::Active
        };
        Ok(())
    }

    pub(crate) fn state(&self) -> CallState {
        self.state
    }

    pub fn state_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<CallState, CellularError> {
        accounts.authorize(principal, Capability::ManageCalls)?;
        Ok(self.state)
    }

    pub(crate) fn duration_seconds(&self, now_ms: u64) -> Option<u64> {
        self.started_at_ms
            .map(|started_at| now_ms.saturating_sub(started_at) / 1000)
    }

    pub fn duration_seconds_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        now_ms: u64,
    ) -> Result<Option<u64>, CellularError> {
        accounts.authorize(principal, Capability::ManageCalls)?;
        Ok(self.duration_seconds(now_ms))
    }
}

impl Default for CallManager {
    fn default() -> Self {
        Self::new()
    }
}

pub struct VoicemailSettings {
    number: SecretBytes,
    configured: bool,
}

impl VoicemailSettings {
    pub const fn new() -> Self {
        Self {
            number: SecretBytes {
                bytes: [0; MAX_SECRET_BYTES],
                len: 0,
            },
            configured: false,
        }
    }

    pub fn configure(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        number: &[u8],
    ) -> Result<(), CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        if number.len() > MAX_PHONE_BYTES
            || core::str::from_utf8(number).map_or(true, |number| !valid_phone(number))
        {
            return Err(CellularError::InvalidInput);
        }
        self.number = SecretBytes::new(number)?;
        self.configured = true;
        Ok(())
    }

    pub const fn configured(&self) -> bool {
        self.configured
    }

    pub fn with_number<R>(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        use_number: impl FnOnce(&[u8]) -> R,
    ) -> Result<Option<R>, CellularError> {
        accounts.authorize(principal, Capability::ManageNetwork)?;
        Ok(self
            .configured
            .then(|| use_number(self.number.expose_to_backend())))
    }
}

impl Default for VoicemailSettings {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CellularQuickSettings {
    pub modem_available: bool,
    pub radio_enabled: bool,
    pub mobile_data_enabled: bool,
    pub connected: bool,
    pub sim_ready: bool,
    pub signal_percent: Option<u8>,
    pub technology: NetworkTechnology,
    pub roaming: bool,
    pub operator: [u8; MAX_OPERATOR_BYTES],
    pub operator_len: u8,
    pub received_bytes: u64,
    pub transmitted_bytes: u64,
}

impl CellularQuickSettings {
    pub fn unavailable() -> Self {
        Self {
            modem_available: false,
            radio_enabled: false,
            mobile_data_enabled: false,
            connected: false,
            sim_ready: false,
            signal_percent: None,
            technology: NetworkTechnology::Unknown,
            roaming: false,
            operator: [0; MAX_OPERATOR_BYTES],
            operator_len: 0,
            received_bytes: 0,
            transmitted_bytes: 0,
        }
    }

    pub(crate) fn snapshot(
        modem: Option<ModemStatus>,
        sim: Option<SimStatus>,
        data: &MobileDataManager,
    ) -> Self {
        let Some(modem) = modem else {
            return Self::unavailable();
        };
        Self {
            modem_available: true,
            radio_enabled: matches!(
                modem.state,
                ModemState::Searching | ModemState::Registered | ModemState::Connected
            ),
            mobile_data_enabled: data.enabled(),
            connected: data.connected(),
            sim_ready: sim.is_some_and(|sim| sim.state == SimState::Ready),
            signal_percent: modem.signal_percent,
            technology: modem.technology,
            roaming: modem.roaming,
            operator: modem.operator,
            operator_len: modem.operator_len,
            received_bytes: data.usage().received_bytes,
            transmitted_bytes: data.usage().transmitted_bytes,
        }
    }

    pub fn snapshot_authorized(
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        modem: Option<ModemStatus>,
        sim: Option<SimStatus>,
        data: &MobileDataManager,
    ) -> Result<Self, CellularError> {
        accounts.authorize(principal, Capability::UseTelephony)?;
        Ok(Self::snapshot(modem, sim, data))
    }
}

pub fn authorize_telephony(
    accounts: &AccountStore,
    principal: &AuthenticatedPrincipal,
) -> Result<AccountId, CellularError> {
    accounts.authorize(principal, Capability::UseTelephony)?;
    Ok(principal.account_id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(id: u32, voice_supported: bool, sms_supported: bool) -> ModemDescriptor {
        ModemDescriptor {
            id,
            vendor_id: 0x1234,
            product_id: 0x5678,
            transport: ModemTransport::AtCommand,
            voice_supported,
            sms_supported,
        }
    }

    #[test]
    fn modem_presence_and_network_status_are_explicit() {
        let mut cellular = CellularManager::<2>::new();
        assert!(cellular.status(1).is_none());
        cellular
            .register_detected(descriptor(1, false, true))
            .unwrap();
        assert_eq!(cellular.status(1).unwrap().state, ModemState::Detected);
        cellular.set_radio(1, true).unwrap();
        cellular
            .update_network(
                1,
                ModemState::Registered,
                NetworkTechnology::Lte,
                Some(74),
                false,
                Some("Example Carrier"),
            )
            .unwrap();
        assert_eq!(cellular.status(1).unwrap().signal_percent, Some(74));
        cellular.remove(1).unwrap();
        assert!(cellular.status(1).is_none());
    }

    #[test]
    fn modem_rejects_impossible_signal_and_offline_registration_data() {
        let mut cellular = CellularManager::<1>::new();
        cellular
            .register_detected(descriptor(1, false, false))
            .unwrap();
        assert_eq!(
            cellular.update_network(
                1,
                ModemState::Registered,
                NetworkTechnology::Lte,
                Some(101),
                false,
                None,
            ),
            Err(CellularError::InvalidInput)
        );
        assert_eq!(
            cellular.update_network(
                1,
                ModemState::Disconnected,
                NetworkTechnology::Lte,
                Some(10),
                false,
                None,
            ),
            Err(CellularError::InvalidState)
        );
    }

    #[test]
    fn sim_unlock_is_never_retried_or_cached() {
        struct Backend {
            attempts: usize,
        }
        impl SimUnlockBackend for Backend {
            fn unlock_pin(&mut self, _slot: u8, _pin: &[u8]) -> Result<(), CellularError> {
                self.attempts += 1;
                Err(CellularError::InvalidInput)
            }
            fn unlock_puk(
                &mut self,
                _slot: u8,
                _puk: &[u8],
                _new_pin: &[u8],
            ) -> Result<(), CellularError> {
                self.attempts += 1;
                Ok(())
            }
        }

        let mut sims = SimManager::<1>::new();
        sims.update_slot(1, SimState::Locked, Some(3), Some(10), false, None)
            .unwrap();
        let mut backend = Backend { attempts: 0 };
        assert_eq!(
            sims.unlock_pin(&mut backend, 1, b"12"),
            Err(CellularError::InvalidInput)
        );
        assert_eq!(
            sims.unlock_pin(&mut backend, 1, b"1234"),
            Err(CellularError::InvalidInput)
        );
        assert_eq!(backend.attempts, 1);
        assert_eq!(sims.status(1).unwrap().state, SimState::Locked);
    }

    #[test]
    fn sim_identity_is_redacted_from_status_debug() {
        let mut sims = SimManager::<1>::new();
        sims.update_slot(
            1,
            SimState::Ready,
            None,
            None,
            false,
            Some(b"1234567890123456789"),
        )
        .unwrap();
        let status = sims.status(1).unwrap();
        assert!(!format!("{status:?}").contains("123456789"));
        sims.update_slot(1, SimState::Absent, None, None, false, None)
            .unwrap();
        assert_eq!(sims.status(1).unwrap().identifier_len, 0);
    }

    #[test]
    fn secrets_are_redacted_from_debug_output() {
        let secret = SecretBytes::new(b"private-apn-secret").unwrap();
        assert_eq!(format!("{secret:?}"), "SecretBytes([REDACTED])");
        assert!(!format!("{secret:?}").contains("private"));
    }

    #[test]
    fn sms_encoding_handles_gsm7_and_ucs2_with_bounds() {
        let mut output = [0; 140];
        let gsm = encode_sms("A£z", &mut output).unwrap();
        assert_eq!(gsm.encoding, SmsEncoding::Gsm7);
        assert_eq!(gsm.units, 3);
        assert_eq!(gsm.bytes_written, 3);
        let unicode = encode_sms("你好", &mut output).unwrap();
        assert_eq!(unicode.encoding, SmsEncoding::Ucs2);
        assert_eq!(&output[..4], &[0x4f, 0x60, 0x59, 0x7d]);
        assert_eq!(
            encode_sms(&"a".repeat(161), &mut output),
            Err(CellularError::OutputTooSmall)
        );
        assert_eq!(
            encode_sms("", &mut output),
            Err(CellularError::InvalidInput)
        );
        assert_eq!(
            encode_sms("😀", &mut output),
            Err(CellularError::EncodingUnsupported)
        );
    }

    #[test]
    fn data_manager_refuses_unapproved_roaming() {
        let mut data = MobileDataManager::new();
        assert!(!data.connected());
        assert_eq!(
            data.report_connection(true, true, true),
            Err(CellularError::NotRegistered)
        );
        data.usage.warning_limit_bytes = Some(100);
        data.report_usage(60, 40);
        assert!(data.warning_reached());
    }

    #[test]
    fn data_only_modem_cannot_start_a_voice_call() {
        struct Backend {
            id: u32,
        }
        impl VoiceCallBackend for Backend {
            fn modem_id(&self) -> u32 {
                self.id
            }
            fn dial(&mut self, _number: &str) -> Result<(), CellularError> {
                Ok(())
            }
            fn answer(&mut self) -> Result<(), CellularError> {
                Ok(())
            }
            fn reject(&mut self) -> Result<(), CellularError> {
                Ok(())
            }
            fn hang_up(&mut self) -> Result<(), CellularError> {
                Ok(())
            }
            fn hold(&mut self, _held: bool) -> Result<(), CellularError> {
                Ok(())
            }
        }

        let mut call = CallManager::new();
        let mut backend = Backend { id: 1 };
        let modem = ModemStatus {
            descriptor: descriptor(1, false, false),
            state: ModemState::Registered,
            technology: NetworkTechnology::Lte,
            signal_percent: Some(50),
            roaming: false,
            operator: [0; MAX_OPERATOR_BYTES],
            operator_len: 0,
        };
        assert_eq!(
            call.dial(modem, &mut backend, "+431234"),
            Err(CellularError::VoiceUnsupported)
        );
    }

    #[test]
    fn voice_call_transitions_are_backend_confirmed_and_time_bounded() {
        struct Backend {
            id: u32,
        }
        impl VoiceCallBackend for Backend {
            fn modem_id(&self) -> u32 {
                self.id
            }
            fn dial(&mut self, _number: &str) -> Result<(), CellularError> {
                Ok(())
            }
            fn answer(&mut self) -> Result<(), CellularError> {
                Ok(())
            }
            fn reject(&mut self) -> Result<(), CellularError> {
                Ok(())
            }
            fn hang_up(&mut self) -> Result<(), CellularError> {
                Ok(())
            }
            fn hold(&mut self, _held: bool) -> Result<(), CellularError> {
                Ok(())
            }
        }

        let modem = ModemStatus {
            descriptor: descriptor(9, true, false),
            state: ModemState::Registered,
            technology: NetworkTechnology::Umts,
            signal_percent: Some(61),
            roaming: false,
            operator: [0; MAX_OPERATOR_BYTES],
            operator_len: 0,
        };
        let mut backend = Backend { id: 9 };
        let mut incoming = CallManager::new();
        incoming.incoming(modem, &backend).unwrap();
        incoming.answer(&mut backend, 1_000).unwrap();
        assert_eq!(incoming.duration_seconds(4_000), Some(3));
        incoming.end(&mut backend).unwrap();
        assert_eq!(incoming.state(), CallState::Idle);

        let mut outgoing = CallManager::new();
        outgoing.dial(modem, &mut backend, "+431234").unwrap();
        outgoing.report_connected(9, 2_000).unwrap();
        assert_eq!(outgoing.state(), CallState::Active);
    }

    #[test]
    fn cellular_quick_settings_have_a_real_unavailable_state() {
        let state = CellularQuickSettings::unavailable();
        assert!(!state.modem_available);
        assert_eq!(state.technology, NetworkTechnology::Unknown);
        assert_eq!(state.signal_percent, None);
        assert_eq!(state.operator_len, 0);
    }
}
