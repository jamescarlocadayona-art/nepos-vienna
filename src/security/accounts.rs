use zeroize::Zeroize;

use super::credentials::{
    CredentialVerifier, CredentialWorkspace, PasswordBuffer, SecureRandomSource,
};

pub const MAX_ACCOUNTS: usize = 16;
const USERNAME_MAX_BYTES: usize = 32;
const DISPLAY_NAME_MAX_BYTES: usize = 48;
const MAX_FAILED_ATTEMPTS: u8 = 10;
const PERSISTENT_MAGIC: &[u8; 4] = b"NPAC";
const PERSISTENT_VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecurityError {
    InvalidUsername,
    InvalidDisplayName,
    InvalidPassword,
    AccountExists,
    AccountNotFound,
    AccountCapacityReached,
    SessionCapacityReached,
    IdentifierExhausted,
    BootstrapUnavailable,
    NotAuthorized,
    AuthenticationFailed,
    RateLimited,
    ClockMovedBackwards,
    LastAdministrator,
    EntropyUnavailable,
    WorkspaceTooSmall,
    CredentialEngineFailure,
    InvalidPersistentData,
    PersistentCapacityExceeded,
    StorageUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountId(pub(super) u64);

impl AccountId {
    pub const fn from_nonzero(value: u64) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    #[cfg(test)]
    pub(crate) const fn new(value: u64) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountRole {
    Administrator,
    StandardUser,
    Guest,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountState {
    Active,
    Disabled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Capability {
    ManageAccounts = 0,
    SetPermissions = 1,
    ChangeOwnPassword = 2,
    UseDesktop = 3,
    ConfigureSystem = 4,
    PowerControl = 5,
    ManageOwnProfile = 6,
    ManageServices = 7,
    ReadSystemLogs = 8,
    ManageAudio = 9,
    CaptureAudio = 10,
    ManageNetwork = 11,
    UseTelephony = 12,
    ReadPrivateMessages = 13,
    ManageCalls = 14,
    ReadSimIdentity = 15,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionSet(u32);

impl PermissionSet {
    pub const NONE: Self = Self(0);
    pub const ADMINISTRATOR: Self = Self(
        (1 << Capability::ManageAccounts as u8)
            | (1 << Capability::SetPermissions as u8)
            | (1 << Capability::ChangeOwnPassword as u8)
            | (1 << Capability::UseDesktop as u8)
            | (1 << Capability::ConfigureSystem as u8)
            | (1 << Capability::PowerControl as u8)
            | (1 << Capability::ManageOwnProfile as u8)
            | (1 << Capability::ManageServices as u8)
            | (1 << Capability::ReadSystemLogs as u8)
            | (1 << Capability::ManageAudio as u8)
            | (1 << Capability::CaptureAudio as u8)
            | (1 << Capability::ManageNetwork as u8)
            | (1 << Capability::UseTelephony as u8)
            | (1 << Capability::ReadPrivateMessages as u8)
            | (1 << Capability::ManageCalls as u8)
            | (1 << Capability::ReadSimIdentity as u8),
    );
    pub const STANDARD_USER: Self = Self(
        (1 << Capability::ChangeOwnPassword as u8)
            | (1 << Capability::UseDesktop as u8)
            | (1 << Capability::ManageOwnProfile as u8)
            | (1 << Capability::ManageAudio as u8)
            | (1 << Capability::ManageNetwork as u8),
    );
    pub const GUEST: Self =
        Self((1 << Capability::UseDesktop as u8) | (1 << Capability::ManageOwnProfile as u8));

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & Self::ADMINISTRATOR.0)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn allows(self, capability: Capability) -> bool {
        self.0 & (1 << capability as u8) != 0
    }

    fn for_role(role: AccountRole) -> Self {
        match role {
            AccountRole::Administrator => Self::ADMINISTRATOR,
            AccountRole::StandardUser => Self::STANDARD_USER,
            AccountRole::Guest => Self::GUEST,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthenticatedPrincipal {
    pub(super) account_id: AccountId,
    pub(super) credential_epoch: u64,
}

impl AuthenticatedPrincipal {
    pub const fn account_id(self) -> AccountId {
        self.account_id
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountSummary {
    pub id: AccountId,
    pub role: AccountRole,
    pub state: AccountState,
    pub permissions: PermissionSet,
    username: [u8; USERNAME_MAX_BYTES],
    username_len: u8,
    display_name: [u8; DISPLAY_NAME_MAX_BYTES],
    display_name_len: u8,
}

impl AccountSummary {
    pub fn username(&self) -> &str {
        core::str::from_utf8(&self.username[..self.username_len as usize]).unwrap_or_default()
    }

    pub fn display_name(&self) -> &str {
        core::str::from_utf8(&self.display_name[..self.display_name_len as usize])
            .unwrap_or_default()
    }
}

pub struct NewAccount<'a> {
    pub username: &'a str,
    pub display_name: &'a str,
    pub role: AccountRole,
    pub password: PasswordBuffer,
}

pub struct PasswordChange {
    pub old_password: Option<PasswordBuffer>,
    pub new_password: PasswordBuffer,
    /// Monotonic milliseconds supplied by a trusted clock source.
    pub now_ms: u64,
}

struct AccountRecord {
    id: AccountId,
    role: AccountRole,
    state: AccountState,
    permissions: PermissionSet,
    credential_epoch: u64,
    username: [u8; USERNAME_MAX_BYTES],
    username_len: u8,
    display_name: [u8; DISPLAY_NAME_MAX_BYTES],
    display_name_len: u8,
    verifier: CredentialVerifier,
    failed_attempts: u8,
    locked_until_ms: u64,
}

impl AccountRecord {
    fn summary(&self) -> AccountSummary {
        AccountSummary {
            id: self.id,
            role: self.role,
            state: self.state,
            permissions: self.permissions,
            username: self.username,
            username_len: self.username_len,
            display_name: self.display_name,
            display_name_len: self.display_name_len,
        }
    }
}

/// Bounded account registry. Credential snapshots contain verifiers, never plaintext passwords.
pub struct AccountStore {
    accounts: [Option<AccountRecord>; MAX_ACCOUNTS],
    next_id: u64,
    global_failed_attempts: u8,
    global_locked_until_ms: u64,
    last_now_ms: u64,
}

impl AccountStore {
    pub const fn new() -> Self {
        Self {
            accounts: [const { None }; MAX_ACCOUNTS],
            next_id: 1,
            global_failed_attempts: 0,
            global_locked_until_ms: 0,
            last_now_ms: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.accounts
            .iter()
            .filter(|account| account.is_some())
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn accounts(&self) -> impl Iterator<Item = AccountSummary> + '_ {
        self.accounts.iter().flatten().map(AccountRecord::summary)
    }

    pub fn encode_persistent(&self, output: &mut [u8]) -> Result<usize, SecurityError> {
        let mut writer = AccountWriter::new(output);
        writer.bytes(PERSISTENT_MAGIC)?;
        writer.u16(PERSISTENT_VERSION)?;
        writer.u8(u8::try_from(self.len()).map_err(|_| SecurityError::PersistentCapacityExceeded)?)?;
        for record in self.accounts.iter().flatten() {
            let (salt, digest) = record.verifier.persistent_parts();
            writer.u64(record.id.get())?;
            writer.u8(account_role_tag(record.role))?;
            writer.u8(account_state_tag(record.state))?;
            writer.u32(record.permissions.bits())?;
            writer.u64(record.credential_epoch)?;
            writer.text(&record.username[..record.username_len as usize])?;
            writer.text(&record.display_name[..record.display_name_len as usize])?;
            writer.bytes(salt)?;
            writer.bytes(digest)?;
        }
        Ok(writer.len())
    }

    pub fn decode_persistent(bytes: &[u8]) -> Result<Self, SecurityError> {
        let mut reader = AccountReader::new(bytes);
        if reader.bytes(4)? != PERSISTENT_MAGIC || reader.u16()? != PERSISTENT_VERSION {
            return Err(SecurityError::InvalidPersistentData);
        }
        let count = reader.u8()? as usize;
        if count > MAX_ACCOUNTS {
            return Err(SecurityError::InvalidPersistentData);
        }
        let mut store = Self::new();
        for _ in 0..count {
            let id = AccountId::from_nonzero(reader.u64()?)
                .ok_or(SecurityError::InvalidPersistentData)?;
            let role = account_role_from_tag(reader.u8()?)?;
            let state = account_state_from_tag(reader.u8()?)?;
            let permission_bits = reader.u32()?;
            let permissions = PermissionSet::from_bits(permission_bits);
            if permissions.bits() != permission_bits {
                return Err(SecurityError::InvalidPersistentData);
            }
            let credential_epoch = reader.u64()?;
            if credential_epoch == 0 {
                return Err(SecurityError::InvalidPersistentData);
            }
            let username = reader.text()?;
            let display_name = reader.text()?;
            let (username, username_len) =
                normalize_username(username).map_err(|_| SecurityError::InvalidPersistentData)?;
            let (display_name, display_name_len) = normalize_display_name(display_name)
                .map_err(|_| SecurityError::InvalidPersistentData)?;
            let salt = reader
                .bytes(16)?
                .try_into()
                .map_err(|_| SecurityError::InvalidPersistentData)?;
            let digest = reader
                .bytes(32)?
                .try_into()
                .map_err(|_| SecurityError::InvalidPersistentData)?;
            if store.accounts.iter().flatten().any(|existing| {
                existing.id == id
                    || (existing.username_len as usize == username_len
                        && existing.username[..username_len] == username[..username_len])
            }) {
                return Err(SecurityError::InvalidPersistentData);
            }
            let index = store
                .accounts
                .iter()
                .position(Option::is_none)
                .ok_or(SecurityError::InvalidPersistentData)?;
            store.accounts[index] = Some(AccountRecord {
                id,
                role,
                state,
                permissions,
                credential_epoch,
                username,
                username_len: username_len as u8,
                display_name,
                display_name_len: display_name_len as u8,
                verifier: CredentialVerifier::from_persistent_parts(salt, digest),
                failed_attempts: 0,
                locked_until_ms: 0,
            });
            store.next_id = store
                .next_id
                .max(id.get().checked_add(1).ok_or(SecurityError::InvalidPersistentData)?);
        }
        if !reader.is_empty() {
            return Err(SecurityError::InvalidPersistentData);
        }
        Ok(store)
    }

    pub fn account(&self, id: AccountId) -> Option<AccountSummary> {
        self.find_id(id).map(AccountRecord::summary)
    }

    /// Creates the first administrator in this store; callers must gate this on trusted setup.
    pub fn provision_first_admin(
        &mut self,
        username: &str,
        display_name: &str,
        password: PasswordBuffer,
        random: &mut impl SecureRandomSource,
        workspace: &mut CredentialWorkspace<'_>,
    ) -> Result<AccountId, SecurityError> {
        if !self.is_empty() {
            return Err(SecurityError::BootstrapUnavailable);
        }
        self.create_record(
            username,
            display_name,
            AccountRole::Administrator,
            password,
            random,
            workspace,
        )
    }

    pub fn create_account(
        &mut self,
        actor: &AuthenticatedPrincipal,
        new_account: NewAccount<'_>,
        random: &mut impl SecureRandomSource,
        workspace: &mut CredentialWorkspace<'_>,
    ) -> Result<AccountId, SecurityError> {
        self.require(actor, Capability::ManageAccounts)?;
        self.create_record(
            new_account.username,
            new_account.display_name,
            new_account.role,
            new_account.password,
            random,
            workspace,
        )
    }

    /// Verifies a username/password pair and applies account and global backoff.
    ///
    /// `now_ms` must come from a trusted monotonic clock.
    pub fn authenticate(
        &mut self,
        username: &str,
        password: PasswordBuffer,
        now_ms: u64,
        workspace: &mut CredentialWorkspace<'_>,
    ) -> Result<AuthenticatedPrincipal, SecurityError> {
        self.check_time(now_ms)?;
        if now_ms < self.global_locked_until_ms {
            return Err(SecurityError::RateLimited);
        }
        let normalized = normalize_username(username)?;
        let index = self.accounts.iter().position(|account| {
            account.as_ref().is_some_and(|record| {
                record.username_len as usize == normalized.1
                    && record.username[..normalized.1] == normalized.0[..normalized.1]
            })
        });
        let Some(index) = index else {
            self.note_global_failure(now_ms);
            return Err(SecurityError::AuthenticationFailed);
        };
        let record = self.accounts[index]
            .as_ref()
            .ok_or(SecurityError::AuthenticationFailed)?;
        if record.state != AccountState::Active || now_ms < record.locked_until_ms {
            self.note_global_failure(now_ms);
            return Err(SecurityError::AuthenticationFailed);
        }
        let principal = AuthenticatedPrincipal {
            account_id: record.id,
            credential_epoch: record.credential_epoch,
        };
        if !record
            .verifier
            .verify(password.as_bytes(), workspace)
            .map_err(|_| SecurityError::CredentialEngineFailure)?
        {
            let record = self.accounts[index]
                .as_mut()
                .ok_or(SecurityError::AuthenticationFailed)?;
            record.failed_attempts = record.failed_attempts.saturating_add(1);
            record.locked_until_ms = record
                .locked_until_ms
                .max(backoff_deadline(now_ms, record.failed_attempts));
            self.note_global_failure(now_ms);
            return Err(SecurityError::AuthenticationFailed);
        }
        let record = self.accounts[index]
            .as_mut()
            .ok_or(SecurityError::AuthenticationFailed)?;
        record.failed_attempts = 0;
        record.locked_until_ms = 0;
        self.global_failed_attempts = 0;
        self.global_locked_until_ms = 0;
        Ok(principal)
    }

    pub fn authorize(
        &self,
        principal: &AuthenticatedPrincipal,
        capability: Capability,
    ) -> Result<(), SecurityError> {
        self.require(principal, capability)
    }

    pub fn change_password(
        &mut self,
        actor: &AuthenticatedPrincipal,
        target: AccountId,
        change: PasswordChange,
        random: &mut impl SecureRandomSource,
        workspace: &mut CredentialWorkspace<'_>,
    ) -> Result<(), SecurityError> {
        let now_ms = change.now_ms;
        self.check_time(now_ms)?;
        if now_ms < self.global_locked_until_ms {
            return Err(SecurityError::RateLimited);
        }
        let can_manage = if actor.account_id == target {
            self.require(actor, Capability::ChangeOwnPassword)?;
            false
        } else {
            self.require(actor, Capability::ManageAccounts)?;
            true
        };
        let index = self
            .accounts
            .iter()
            .position(|account| account.as_ref().is_some_and(|record| record.id == target))
            .ok_or(SecurityError::AccountNotFound)?;
        let record = self.accounts[index]
            .as_ref()
            .ok_or(SecurityError::AccountNotFound)?;
        if !can_manage {
            if now_ms < record.locked_until_ms {
                return Err(SecurityError::RateLimited);
            }
            if !record
                .verifier
                .verify(
                    change
                        .old_password
                        .as_ref()
                        .map_or(&[], PasswordBuffer::as_bytes),
                    workspace,
                )
                .map_err(|_| SecurityError::CredentialEngineFailure)?
            {
                let record = self.accounts[index]
                    .as_mut()
                    .ok_or(SecurityError::AccountNotFound)?;
                record.failed_attempts = record.failed_attempts.saturating_add(1);
                record.locked_until_ms = record
                    .locked_until_ms
                    .max(backoff_deadline(now_ms, record.failed_attempts));
                self.note_global_failure(now_ms);
                return Err(SecurityError::AuthenticationFailed);
            }
        }
        let credential_epoch = record
            .credential_epoch
            .checked_add(1)
            .ok_or(SecurityError::IdentifierExhausted)?;
        let verifier =
            CredentialVerifier::create(change.new_password.as_bytes(), random, workspace)?;
        let record = self.accounts[index]
            .as_mut()
            .ok_or(SecurityError::AccountNotFound)?;
        record.verifier = verifier;
        record.credential_epoch = credential_epoch;
        record.failed_attempts = 0;
        record.locked_until_ms = 0;
        Ok(())
    }

    pub fn set_account_state(
        &mut self,
        actor: &AuthenticatedPrincipal,
        target: AccountId,
        state: AccountState,
    ) -> Result<(), SecurityError> {
        self.require(actor, Capability::ManageAccounts)?;
        let index = self.index_of(target)?;
        if state == AccountState::Disabled && self.is_last_active_admin(index) {
            return Err(SecurityError::LastAdministrator);
        }
        let record = self.accounts[index]
            .as_mut()
            .ok_or(SecurityError::AccountNotFound)?;
        if record.state != state {
            let credential_epoch = record
                .credential_epoch
                .checked_add(1)
                .ok_or(SecurityError::IdentifierExhausted)?;
            record.state = state;
            record.credential_epoch = credential_epoch;
        }
        Ok(())
    }

    pub fn set_role(
        &mut self,
        actor: &AuthenticatedPrincipal,
        target: AccountId,
        role: AccountRole,
    ) -> Result<(), SecurityError> {
        self.require(actor, Capability::ManageAccounts)?;
        let index = self.index_of(target)?;
        if self.accounts[index]
            .as_ref()
            .is_some_and(|record| record.role == AccountRole::Administrator)
            && role != AccountRole::Administrator
            && self.is_last_active_admin(index)
        {
            return Err(SecurityError::LastAdministrator);
        }
        let record = self.accounts[index]
            .as_mut()
            .ok_or(SecurityError::AccountNotFound)?;
        if record.role != role {
            let credential_epoch = record
                .credential_epoch
                .checked_add(1)
                .ok_or(SecurityError::IdentifierExhausted)?;
            record.role = role;
            record.permissions = PermissionSet::for_role(role);
            record.credential_epoch = credential_epoch;
        }
        Ok(())
    }

    pub fn set_permissions(
        &mut self,
        actor: &AuthenticatedPrincipal,
        target: AccountId,
        permissions: PermissionSet,
    ) -> Result<(), SecurityError> {
        self.require(actor, Capability::SetPermissions)?;
        let index = self.index_of(target)?;
        let record = self.accounts[index]
            .as_ref()
            .ok_or(SecurityError::AccountNotFound)?;
        if record.role == AccountRole::Administrator
            && record.state == AccountState::Active
            && !permissions.allows(Capability::ManageAccounts)
            && self.is_last_active_admin(index)
        {
            return Err(SecurityError::LastAdministrator);
        }
        let record = self.accounts[index]
            .as_mut()
            .ok_or(SecurityError::AccountNotFound)?;
        if record.permissions != permissions {
            let credential_epoch = record
                .credential_epoch
                .checked_add(1)
                .ok_or(SecurityError::IdentifierExhausted)?;
            record.permissions = permissions;
            record.credential_epoch = credential_epoch;
        }
        Ok(())
    }

    pub fn set_display_name(
        &mut self,
        actor: &AuthenticatedPrincipal,
        target: AccountId,
        display_name: &str,
    ) -> Result<(), SecurityError> {
        if self.find_id(target).is_none() {
            return Err(SecurityError::AccountNotFound);
        }
        if actor.account_id != target {
            self.require(actor, Capability::ManageAccounts)?;
        } else {
            self.require(actor, Capability::ManageOwnProfile)?;
        }
        let (display_name, length) = normalize_display_name(display_name)?;
        let record = self.accounts[self.index_of(target)?]
            .as_mut()
            .ok_or(SecurityError::AccountNotFound)?;
        record.display_name = display_name;
        record.display_name_len = length as u8;
        Ok(())
    }

    pub fn delete_account(
        &mut self,
        actor: &AuthenticatedPrincipal,
        target: AccountId,
    ) -> Result<(), SecurityError> {
        self.require(actor, Capability::ManageAccounts)?;
        let index = self.index_of(target)?;
        if self.is_last_active_admin(index) {
            return Err(SecurityError::LastAdministrator);
        }
        self.accounts[index] = None;
        Ok(())
    }

    fn create_record(
        &mut self,
        username: &str,
        display_name: &str,
        role: AccountRole,
        password: PasswordBuffer,
        random: &mut impl SecureRandomSource,
        workspace: &mut CredentialWorkspace<'_>,
    ) -> Result<AccountId, SecurityError> {
        let (username, username_len) = normalize_username(username)?;
        let (display_name, display_name_len) = normalize_display_name(display_name)?;
        if self.accounts.iter().flatten().any(|record| {
            record.username_len as usize == username_len
                && record.username[..username_len] == username[..username_len]
        }) {
            return Err(SecurityError::AccountExists);
        }
        let index = self
            .accounts
            .iter()
            .position(Option::is_none)
            .ok_or(SecurityError::AccountCapacityReached)?;
        let id = AccountId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(SecurityError::IdentifierExhausted)?;
        let verifier = CredentialVerifier::create(password.as_bytes(), random, workspace)?;
        self.accounts[index] = Some(AccountRecord {
            id,
            role,
            state: AccountState::Active,
            permissions: PermissionSet::for_role(role),
            credential_epoch: 1,
            username,
            username_len: username_len as u8,
            display_name,
            display_name_len: display_name_len as u8,
            verifier,
            failed_attempts: 0,
            locked_until_ms: 0,
        });
        Ok(id)
    }

    fn require(
        &self,
        principal: &AuthenticatedPrincipal,
        capability: Capability,
    ) -> Result<(), SecurityError> {
        let record = self
            .find_id(principal.account_id)
            .ok_or(SecurityError::NotAuthorized)?;
        if record.state != AccountState::Active
            || record.credential_epoch != principal.credential_epoch
            || !record.permissions.allows(capability)
        {
            return Err(SecurityError::NotAuthorized);
        }
        Ok(())
    }

    fn find_id(&self, id: AccountId) -> Option<&AccountRecord> {
        self.accounts
            .iter()
            .flatten()
            .find(|record| record.id == id)
    }

    fn index_of(&self, id: AccountId) -> Result<usize, SecurityError> {
        self.accounts
            .iter()
            .position(|account| account.as_ref().is_some_and(|record| record.id == id))
            .ok_or(SecurityError::AccountNotFound)
    }

    fn is_last_active_admin(&self, excluded_index: usize) -> bool {
        let Some(excluded) = self.accounts[excluded_index].as_ref() else {
            return false;
        };
        if excluded.role != AccountRole::Administrator
            || excluded.state != AccountState::Active
            || !excluded.permissions.allows(Capability::ManageAccounts)
        {
            return false;
        }
        !self
            .accounts
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != excluded_index)
            .filter_map(|(_, account)| account.as_ref())
            .any(|record| {
                record.role == AccountRole::Administrator
                    && record.state == AccountState::Active
                    && record.permissions.allows(Capability::ManageAccounts)
            })
    }

    fn check_time(&mut self, now_ms: u64) -> Result<(), SecurityError> {
        if now_ms < self.last_now_ms {
            return Err(SecurityError::ClockMovedBackwards);
        }
        self.last_now_ms = now_ms;
        Ok(())
    }

    fn note_global_failure(&mut self, now_ms: u64) {
        self.global_failed_attempts = self
            .global_failed_attempts
            .saturating_add(1)
            .min(MAX_FAILED_ATTEMPTS);
        self.global_locked_until_ms = self
            .global_locked_until_ms
            .max(backoff_deadline(now_ms, self.global_failed_attempts));
    }
}

impl Default for AccountStore {
    fn default() -> Self {
        Self::new()
    }
}

fn account_role_tag(role: AccountRole) -> u8 {
    match role {
        AccountRole::Administrator => 0,
        AccountRole::StandardUser => 1,
        AccountRole::Guest => 2,
    }
}

fn account_role_from_tag(value: u8) -> Result<AccountRole, SecurityError> {
    match value {
        0 => Ok(AccountRole::Administrator),
        1 => Ok(AccountRole::StandardUser),
        2 => Ok(AccountRole::Guest),
        _ => Err(SecurityError::InvalidPersistentData),
    }
}

fn account_state_tag(state: AccountState) -> u8 {
    match state {
        AccountState::Active => 0,
        AccountState::Disabled => 1,
    }
}

fn account_state_from_tag(value: u8) -> Result<AccountState, SecurityError> {
    match value {
        0 => Ok(AccountState::Active),
        1 => Ok(AccountState::Disabled),
        _ => Err(SecurityError::InvalidPersistentData),
    }
}

struct AccountWriter<'a> {
    output: &'a mut [u8],
    offset: usize,
}

impl<'a> AccountWriter<'a> {
    fn new(output: &'a mut [u8]) -> Self {
        Self { output, offset: 0 }
    }

    fn bytes(&mut self, value: &[u8]) -> Result<(), SecurityError> {
        let end = self
            .offset
            .checked_add(value.len())
            .filter(|end| *end <= self.output.len())
            .ok_or(SecurityError::PersistentCapacityExceeded)?;
        self.output[self.offset..end].copy_from_slice(value);
        self.offset = end;
        Ok(())
    }

    fn u8(&mut self, value: u8) -> Result<(), SecurityError> {
        self.bytes(&[value])
    }

    fn u16(&mut self, value: u16) -> Result<(), SecurityError> {
        self.bytes(&value.to_le_bytes())
    }

    fn u32(&mut self, value: u32) -> Result<(), SecurityError> {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> Result<(), SecurityError> {
        self.bytes(&value.to_le_bytes())
    }

    fn text(&mut self, value: &[u8]) -> Result<(), SecurityError> {
        self.u8(u8::try_from(value.len()).map_err(|_| SecurityError::PersistentCapacityExceeded)?)?;
        self.bytes(value)
    }

    fn len(&self) -> usize {
        self.offset
    }
}

struct AccountReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> AccountReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn bytes(&mut self, length: usize) -> Result<&'a [u8], SecurityError> {
        let end = self
            .offset
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(SecurityError::InvalidPersistentData)?;
        let result = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(result)
    }

    fn u8(&mut self) -> Result<u8, SecurityError> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, SecurityError> {
        Ok(u16::from_le_bytes(
            self.bytes(2)?
                .try_into()
                .map_err(|_| SecurityError::InvalidPersistentData)?,
        ))
    }

    fn u32(&mut self) -> Result<u32, SecurityError> {
        Ok(u32::from_le_bytes(
            self.bytes(4)?
                .try_into()
                .map_err(|_| SecurityError::InvalidPersistentData)?,
        ))
    }

    fn u64(&mut self) -> Result<u64, SecurityError> {
        Ok(u64::from_le_bytes(
            self.bytes(8)?
                .try_into()
                .map_err(|_| SecurityError::InvalidPersistentData)?,
        ))
    }

    fn text(&mut self) -> Result<&'a str, SecurityError> {
        let length = self.u8()? as usize;
        core::str::from_utf8(self.bytes(length)?)
            .map_err(|_| SecurityError::InvalidPersistentData)
    }

    fn is_empty(&self) -> bool {
        self.offset == self.bytes.len()
    }
}

fn normalize_username(username: &str) -> Result<([u8; USERNAME_MAX_BYTES], usize), SecurityError> {
    let bytes = username.as_bytes();
    if bytes.is_empty() || bytes.len() > USERNAME_MAX_BYTES {
        return Err(SecurityError::InvalidUsername);
    }
    let mut normalized = [0; USERNAME_MAX_BYTES];
    for (index, byte) in bytes.iter().copied().enumerate() {
        if !(byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')) {
            return Err(SecurityError::InvalidUsername);
        }
        normalized[index] = byte.to_ascii_lowercase();
    }
    Ok((normalized, bytes.len()))
}

fn normalize_display_name(
    display_name: &str,
) -> Result<([u8; DISPLAY_NAME_MAX_BYTES], usize), SecurityError> {
    let bytes = display_name.as_bytes();
    if bytes.is_empty()
        || bytes.len() > DISPLAY_NAME_MAX_BYTES
        || bytes.iter().any(|byte| !(0x20..=0x7e).contains(byte))
    {
        return Err(SecurityError::InvalidDisplayName);
    }
    let mut output = [0; DISPLAY_NAME_MAX_BYTES];
    output[..bytes.len()].copy_from_slice(bytes);
    Ok((output, bytes.len()))
}

fn backoff_deadline(now_ms: u64, attempts: u8) -> u64 {
    let exponent = attempts.saturating_sub(1).min(8) as u32;
    let delay = 1_000u64.saturating_mul(1u64 << exponent).min(300_000);
    now_ms.saturating_add(delay)
}

impl Drop for AccountStore {
    fn drop(&mut self) {
        self.global_failed_attempts.zeroize();
        self.global_locked_until_ms.zeroize();
        self.last_now_ms.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::{CredentialWorkspace, EntropyError};
    use crate::services::{
        ConfigKey, ConfigScope, ConfigStore, ConfigValue, LogLevel, LogStore, ManagedService,
        NotificationCenter, NotificationPreferences, NotificationPriority, RestartPolicy,
        ServiceDescriptor, ServiceError, ServiceId, ServiceManager, StartupMode,
    };
    use argon2::Block;

    struct TestEntropy(u8);

    fn password(bytes: &[u8]) -> PasswordBuffer {
        PasswordBuffer::from_bytes(bytes).unwrap()
    }

    // SAFETY: This deterministic implementation is confined to tests and never used in a kernel.
    unsafe impl SecureRandomSource for TestEntropy {
        fn fill_bytes(&mut self, output: &mut [u8]) -> Result<(), EntropyError> {
            for byte in output {
                self.0 = self.0.wrapping_add(1);
                *byte = self.0;
            }
            Ok(())
        }
    }

    const TEST_SERVICE_ID: ServiceId = ServiceId::new(1).unwrap();
    static TEST_SERVICE_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
        id: TEST_SERVICE_ID,
        name: "authorization-test",
        description: "authorization test service",
        startup: StartupMode::Manual,
        dependencies: &[],
        restart: RestartPolicy::NEVER,
        critical: false,
    };

    struct AuthorizationTestService;

    impl ManagedService for AuthorizationTestService {
        fn descriptor(&self) -> &'static ServiceDescriptor {
            &TEST_SERVICE_DESCRIPTOR
        }
        fn initialize(&self) -> Result<(), ServiceError> {
            Ok(())
        }
        fn start(&self) -> Result<(), ServiceError> {
            Ok(())
        }
        fn stop(&self) -> Result<(), ServiceError> {
            Ok(())
        }
    }

    static AUTHORIZATION_TEST_SERVICE: AuthorizationTestService = AuthorizationTestService;

    #[test]
    fn cellular_permissions_are_not_granted_by_default_to_standard_users() {
        assert!(!PermissionSet::STANDARD_USER.allows(Capability::UseTelephony));
        assert!(!PermissionSet::STANDARD_USER.allows(Capability::ReadPrivateMessages));
        assert!(!PermissionSet::STANDARD_USER.allows(Capability::ManageCalls));
        assert!(!PermissionSet::STANDARD_USER.allows(Capability::ReadSimIdentity));
        assert!(PermissionSet::ADMINISTRATOR.allows(Capability::UseTelephony));
    }

    #[test]
    fn account_auth_permissions_password_change_and_lockable_sessions() {
        let mut blocks = vec![Block::new(); super::super::credentials::ARGON2_BLOCKS];
        let mut workspace = CredentialWorkspace::new(&mut blocks).unwrap();
        let mut entropy = TestEntropy(0);
        let mut accounts = AccountStore::new();
        let admin = accounts
            .provision_first_admin(
                "Admin",
                "System Admin",
                password(b"correct horse battery"),
                &mut entropy,
                &mut workspace,
            )
            .unwrap();
        assert_eq!(
            accounts.provision_first_admin(
                "Other",
                "Other",
                password(b"correct horse battery"),
                &mut entropy,
                &mut workspace
            ),
            Err(SecurityError::BootstrapUnavailable)
        );
        assert_eq!(accounts.accounts().next().unwrap().username(), "admin");
        assert!(accounts
            .accounts()
            .all(|summary| summary.permissions.bits() == PermissionSet::ADMINISTRATOR.bits()));

        assert_eq!(
            accounts.authenticate("admin", password(b"wrong password"), 1, &mut workspace),
            Err(SecurityError::AuthenticationFailed)
        );
        let principal = accounts
            .authenticate(
                "ADMIN",
                password(b"correct horse battery"),
                2_000,
                &mut workspace,
            )
            .unwrap();
        accounts
            .authorize(&principal, Capability::ManageAccounts)
            .unwrap();
        accounts
            .authorize(&principal, Capability::ManageServices)
            .unwrap();
        accounts
            .authorize(&principal, Capability::ReadSystemLogs)
            .unwrap();
        accounts
            .set_display_name(&principal, admin, "Root Administrator")
            .unwrap();
        assert_eq!(
            accounts.account(admin).unwrap().display_name(),
            "Root Administrator"
        );
        let guest = accounts
            .create_account(
                &principal,
                NewAccount {
                    username: "visitor",
                    display_name: "Guest User",
                    role: AccountRole::Guest,
                    password: password(b"another secure pass"),
                },
                &mut entropy,
                &mut workspace,
            )
            .unwrap();
        assert_eq!(
            accounts.create_account(
                &principal,
                NewAccount {
                    username: "VISITOR",
                    display_name: "Duplicate",
                    role: AccountRole::StandardUser,
                    password: password(b"another secure pass"),
                },
                &mut entropy,
                &mut workspace
            ),
            Err(SecurityError::AccountExists)
        );
        let guest_principal = accounts
            .authenticate(
                "visitor",
                password(b"another secure pass"),
                3_000,
                &mut workspace,
            )
            .unwrap();
        assert_eq!(
            accounts.authorize(&guest_principal, Capability::ManageAccounts),
            Err(SecurityError::NotAuthorized)
        );
        assert_eq!(
            accounts.authorize(&guest_principal, Capability::ManageServices),
            Err(SecurityError::NotAuthorized)
        );
        assert_eq!(
            accounts.authorize(&guest_principal, Capability::ReadSystemLogs),
            Err(SecurityError::NotAuthorized)
        );

        let mut service_manager = ServiceManager::<1>::new();
        service_manager
            .register(&AUTHORIZATION_TEST_SERVICE)
            .unwrap();
        assert_eq!(
            service_manager.start_authorized(&accounts, &guest_principal, TEST_SERVICE_ID, 3_100),
            Err(crate::services::ServiceError::NotAuthorized)
        );
        service_manager
            .start_authorized(&accounts, &principal, TEST_SERVICE_ID, 3_200)
            .unwrap();
        assert_eq!(
            service_manager.set_startup_mode_authorized(
                &accounts,
                &guest_principal,
                TEST_SERVICE_ID,
                StartupMode::Automatic
            ),
            Err(crate::services::ServiceError::NotAuthorized)
        );
        service_manager
            .set_startup_mode_authorized(
                &accounts,
                &principal,
                TEST_SERVICE_ID,
                StartupMode::Automatic,
            )
            .unwrap();
        assert_eq!(
            service_manager.disable_authorized(&accounts, &guest_principal, TEST_SERVICE_ID),
            Err(crate::services::ServiceError::NotAuthorized)
        );
        service_manager
            .disable_authorized(&accounts, &principal, TEST_SERVICE_ID)
            .unwrap();
        service_manager
            .enable_authorized(&accounts, &principal, TEST_SERVICE_ID)
            .unwrap();
        assert_eq!(service_manager.start_automatic(3_300), Ok(1));
        assert_eq!(
            service_manager.stop_authorized(&accounts, &guest_principal, TEST_SERVICE_ID),
            Err(crate::services::ServiceError::NotAuthorized)
        );
        service_manager
            .stop_authorized(&accounts, &principal, TEST_SERVICE_ID)
            .unwrap();

        let mut config = ConfigStore::<3>::new();
        let user_key = ConfigKey::new("wallpaper").unwrap();
        config
            .set(
                &accounts,
                &guest_principal,
                ConfigScope::User(guest),
                user_key,
                ConfigValue::text("violet").unwrap(),
            )
            .unwrap();
        assert_eq!(
            config.get(ConfigScope::User(guest), user_key),
            Some(ConfigValue::text("violet").unwrap())
        );
        assert_eq!(
            config.get_authorized(
                &accounts,
                &guest_principal,
                ConfigScope::User(admin),
                user_key
            ),
            Err(crate::services::ConfigError::NotAuthorized)
        );
        assert_eq!(
            config.set(
                &accounts,
                &guest_principal,
                ConfigScope::System,
                ConfigKey::new("boot.mode").unwrap(),
                ConfigValue::Boolean(true)
            ),
            Err(crate::services::ConfigError::NotAuthorized)
        );
        assert_eq!(
            config
                .entries_authorized(&accounts, &guest_principal, ConfigScope::System)
                .err(),
            Some(crate::services::ConfigError::NotAuthorized)
        );

        let mut logs = LogStore::<2>::new();
        logs.append(None, LogLevel::Info, "service", "started")
            .unwrap();
        assert_eq!(
            logs.records_authorized(&accounts, &guest_principal).err(),
            Some(crate::services::LogError::NotAuthorized)
        );
        assert_eq!(
            logs.records_authorized(&accounts, &principal)
                .unwrap()
                .count(),
            1
        );

        let mut notifications = NotificationCenter::<3, 2>::new();
        notifications
            .set_preferences(
                &accounts,
                &guest_principal,
                NotificationPreferences {
                    enabled: true,
                    minimum_priority: NotificationPriority::High,
                },
            )
            .unwrap();
        assert_eq!(
            notifications.notify(
                Some(guest),
                Some(3_300),
                NotificationPriority::Normal,
                "application",
                "filtered by user preference"
            ),
            Ok(None)
        );
        let notification_id = notifications
            .notify(
                Some(guest),
                Some(3_300),
                NotificationPriority::High,
                "application",
                "visible to guest only",
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            notifications
                .notifications_for_authorized(&accounts, &principal)
                .unwrap()
                .count(),
            0
        );
        assert_eq!(
            notifications
                .notifications_for_authorized(&accounts, &guest_principal)
                .unwrap()
                .count(),
            1
        );
        assert_eq!(
            notifications.dismiss(&accounts, &principal, notification_id),
            Err(crate::services::NotificationError::NotAuthorized)
        );
        notifications
            .dismiss(&accounts, &guest_principal, notification_id)
            .unwrap();

        accounts
            .set_permissions(&principal, guest, PermissionSet::NONE)
            .unwrap();
        assert_eq!(
            accounts.authorize(&guest_principal, Capability::UseDesktop),
            Err(SecurityError::NotAuthorized)
        );

        let mut sessions = super::super::sessions::SessionManager::new();
        let session = sessions.create(&accounts, &principal, 5_000).unwrap();
        sessions.lock(session, &principal).unwrap();
        assert_eq!(
            sessions.summary(session).unwrap().state,
            super::super::sessions::SessionState::Locked
        );
        sessions
            .unlock(&accounts, session, &principal, 6_000)
            .unwrap();
        assert_eq!(
            sessions.summary(session).unwrap().state,
            super::super::sessions::SessionState::Active
        );
        sessions.terminate(session, &principal).unwrap();
        assert!(sessions.summary(session).is_none());

        accounts
            .change_password(
                &principal,
                admin,
                PasswordChange {
                    old_password: Some(password(b"correct horse battery")),
                    new_password: password(b"a newer secure password"),
                    now_ms: 6_500,
                },
                &mut entropy,
                &mut workspace,
            )
            .unwrap();
        assert_eq!(
            accounts.authorize(&principal, Capability::ManageAccounts),
            Err(SecurityError::NotAuthorized)
        );
        accounts
            .authenticate(
                "admin",
                password(b"a newer secure password"),
                8_000,
                &mut workspace,
            )
            .unwrap();
        assert_eq!(
            accounts.authenticate(
                "admin",
                password(b"correct horse battery"),
                9_000,
                &mut workspace
            ),
            Err(SecurityError::AuthenticationFailed)
        );
        assert_eq!(
            accounts.authenticate(
                "admin",
                password(b"a newer secure password"),
                9_500,
                &mut workspace
            ),
            Err(SecurityError::RateLimited)
        );
        let refreshed = accounts
            .authenticate(
                "admin",
                password(b"a newer secure password"),
                10_000,
                &mut workspace,
            )
            .unwrap();
        accounts
            .set_account_state(&refreshed, guest, AccountState::Disabled)
            .unwrap();
        assert_eq!(
            accounts.authenticate(
                "visitor",
                password(b"another secure pass"),
                11_000,
                &mut workspace
            ),
            Err(SecurityError::AuthenticationFailed)
        );
        assert_eq!(
            accounts.set_account_state(&refreshed, admin, AccountState::Disabled),
            Err(SecurityError::LastAdministrator)
        );
        assert_eq!(
            accounts.delete_account(&refreshed, admin),
            Err(SecurityError::LastAdministrator)
        );
        assert_eq!(
            accounts.account(guest).unwrap().state,
            AccountState::Disabled
        );
        accounts.delete_account(&refreshed, guest).unwrap();
        assert!(accounts.account(guest).is_none());
        let expiring = sessions.create(&accounts, &refreshed, 11_000).unwrap();
        sessions.lock(expiring, &refreshed).unwrap();
        assert_eq!(
            sessions.cleanup_expired(11_000 + 15 * 60 * 1_000).unwrap(),
            1
        );
        assert!(sessions.summary(expiring).is_none());
    }

    #[test]
    fn persistent_account_snapshot_restores_identity_and_verifier() {
        let mut blocks = vec![Block::new(); super::super::credentials::ARGON2_BLOCKS];
        let mut workspace = CredentialWorkspace::new(&mut blocks).unwrap();
        let mut entropy = TestEntropy(0);
        let mut accounts = AccountStore::new();
        let id = accounts
            .provision_first_admin(
                "Admin",
                "System Admin",
                password(b"correct horse battery"),
                &mut entropy,
                &mut workspace,
            )
            .unwrap();
        let mut encoded = [0u8; 256];
        let length = accounts.encode_persistent(&mut encoded).unwrap();
        assert!(!encoded[..length]
            .windows(b"correct horse battery".len())
            .any(|window| window == b"correct horse battery"));

        let mut restored = AccountStore::decode_persistent(&encoded[..length]).unwrap();
        let principal = restored
            .authenticate("admin", password(b"correct horse battery"), 1, &mut workspace)
            .unwrap();
        restored
            .authorize(&principal, Capability::ManageAccounts)
            .unwrap();
        assert_eq!(restored.account(id).unwrap().display_name(), "System Admin");
    }

    #[test]
    fn account_snapshot_rejects_truncation_and_duplicate_identifiers() {
        let mut blocks = vec![Block::new(); super::super::credentials::ARGON2_BLOCKS];
        let mut workspace = CredentialWorkspace::new(&mut blocks).unwrap();
        let mut entropy = TestEntropy(0);
        let mut accounts = AccountStore::new();
        accounts
            .provision_first_admin(
                "Admin",
                "System Admin",
                password(b"correct horse battery"),
                &mut entropy,
                &mut workspace,
            )
            .unwrap();
        let mut encoded = [0u8; 256];
        let length = accounts.encode_persistent(&mut encoded).unwrap();
        assert!(matches!(
            AccountStore::decode_persistent(&encoded[..length - 1]),
            Err(SecurityError::InvalidPersistentData)
        ));
        let mut duplicate = encoded;
        let record_length = length - 7;
        duplicate[6] = 2;
        duplicate[length..length + record_length]
            .copy_from_slice(&encoded[7..length]);
        assert!(matches!(
            AccountStore::decode_persistent(&duplicate[..length + record_length]),
            Err(SecurityError::InvalidPersistentData)
        ));
    }
}
