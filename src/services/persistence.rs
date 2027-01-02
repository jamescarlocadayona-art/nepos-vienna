use super::{
    BoundedText, ConfigKey, ConfigScope, ConfigValue, LogLevel, LogRecord, ServiceId, StartupMode,
};

pub const MAX_PERSISTED_LOGS: usize = 16;
const MAX_PERSISTED_CONFIG: usize = 32;
pub const MAX_PERSISTED_ACCOUNT_BYTES: usize = 2560;
const MAGIC: &[u8; 4] = b"NPSS";
const VERSION: u16 = 3;
const LEGACY_VERSION: u16 = 1;
const USER_SCOPE_VERSION: u16 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PersistentStateError {
    InvalidHeader,
    UnsupportedVersion,
    Truncated,
    InvalidValue,
    DuplicateEntry,
    CapacityReached,
}

fn safe_persisted_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    ![
        b"password".as_slice(),
        b"passphrase",
        b"credential",
        b"secret",
        b"token",
        b"privatekey",
    ]
    .iter()
    .any(|sensitive| {
        bytes
            .windows(sensitive.len())
            .any(|candidate| candidate.eq_ignore_ascii_case(sensitive))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PersistentServicePolicy {
    pub id: ServiceId,
    pub startup: StartupMode,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PersistentConfigEntry {
    scope: ConfigScope,
    key: ConfigKey,
    value: ConfigValue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PersistentSystemState {
    boot_count: u64,
    previous_boot_complete: bool,
    services: [Option<PersistentServicePolicy>; 32],
    service_count: usize,
    config: [Option<PersistentConfigEntry>; MAX_PERSISTED_CONFIG],
    config_count: usize,
    logs: [Option<LogRecord>; MAX_PERSISTED_LOGS],
    log_count: usize,
    next_log: usize,
    account_data: [u8; MAX_PERSISTED_ACCOUNT_BYTES],
    account_data_len: u16,
}

impl PersistentSystemState {
    pub const fn new() -> Self {
        Self {
            boot_count: 0,
            previous_boot_complete: true,
            services: [None; 32],
            service_count: 0,
            config: [None; MAX_PERSISTED_CONFIG],
            config_count: 0,
            logs: [None; MAX_PERSISTED_LOGS],
            log_count: 0,
            next_log: 0,
            account_data: [0; MAX_PERSISTED_ACCOUNT_BYTES],
            account_data_len: 0,
        }
    }

    pub const fn boot_count(&self) -> u64 {
        self.boot_count
    }

    pub const fn previous_boot_complete(&self) -> bool {
        self.previous_boot_complete
    }

    pub fn begin_boot(&mut self) -> Result<(), PersistentStateError> {
        self.boot_count = self
            .boot_count
            .checked_add(1)
            .ok_or(PersistentStateError::InvalidValue)?;
        self.previous_boot_complete = false;
        Ok(())
    }

    pub fn remove_config(&mut self, scope: ConfigScope, key: ConfigKey) -> bool {
        let Some(index) = self.config[..self.config_count]
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.scope == scope && entry.key == key))
        else {
            return false;
        };
        for move_index in index..self.config_count - 1 {
            self.config[move_index] = self.config[move_index + 1];
        }
        self.config_count -= 1;
        self.config[self.config_count] = None;
        true
    }

    pub fn mark_boot_complete(&mut self) {
        self.previous_boot_complete = true;
    }

    pub fn account_data(&self) -> &[u8] {
        &self.account_data[..self.account_data_len as usize]
    }

    pub fn set_account_data(&mut self, bytes: &[u8]) -> Result<(), PersistentStateError> {
        if bytes.len() > self.account_data.len() {
            return Err(PersistentStateError::CapacityReached);
        }
        self.account_data.fill(0);
        self.account_data[..bytes.len()].copy_from_slice(bytes);
        self.account_data_len =
            u16::try_from(bytes.len()).map_err(|_| PersistentStateError::CapacityReached)?;
        Ok(())
    }

    pub fn service_policy(&self, id: ServiceId) -> Option<PersistentServicePolicy> {
        self.services[..self.service_count]
            .iter()
            .flatten()
            .find(|policy| policy.id == id)
            .copied()
    }

    pub fn set_service_policy(
        &mut self,
        policy: PersistentServicePolicy,
    ) -> Result<(), PersistentStateError> {
        if let Some(existing) = self.services[..self.service_count]
            .iter_mut()
            .flatten()
            .find(|existing| existing.id == policy.id)
        {
            *existing = policy;
            return Ok(());
        }
        if self.service_count == self.services.len() {
            return Err(PersistentStateError::CapacityReached);
        }
        self.services[self.service_count] = Some(policy);
        self.service_count += 1;
        Ok(())
    }

    pub fn services(&self) -> impl Iterator<Item = PersistentServicePolicy> + '_ {
        self.services[..self.service_count]
            .iter()
            .flatten()
            .copied()
    }

    pub fn set_config(
        &mut self,
        scope: ConfigScope,
        key: ConfigKey,
        value: ConfigValue,
    ) -> Result<(), PersistentStateError> {
        if !safe_persisted_key(key.as_str()) {
            return Err(PersistentStateError::InvalidValue);
        }
        if let Some(existing) = self.config[..self.config_count]
            .iter_mut()
            .flatten()
            .find(|entry| entry.scope == scope && entry.key == key)
        {
            existing.value = value;
            return Ok(());
        }
        if self.config_count == self.config.len() {
            return Err(PersistentStateError::CapacityReached);
        }
        self.config[self.config_count] = Some(PersistentConfigEntry { scope, key, value });
        self.config_count += 1;
        Ok(())
    }

    pub fn config(&self, scope: ConfigScope, key: ConfigKey) -> Option<ConfigValue> {
        self.config[..self.config_count]
            .iter()
            .flatten()
            .find(|entry| entry.scope == scope && entry.key == key)
            .map(|entry| entry.value)
    }

    pub fn append_log(&mut self, record: LogRecord) {
        if self.log_count < MAX_PERSISTED_LOGS {
            self.logs[self.log_count] = Some(record);
            self.log_count += 1;
            self.next_log = self.log_count % MAX_PERSISTED_LOGS;
        } else {
            self.logs[self.next_log] = Some(record);
            self.next_log = (self.next_log + 1) % MAX_PERSISTED_LOGS;
        }
    }

    pub fn logs(&self) -> impl Iterator<Item = LogRecord> + '_ {
        (0..self.log_count).filter_map(|offset| {
            let oldest = if self.log_count == MAX_PERSISTED_LOGS {
                self.next_log
            } else {
                0
            };
            self.logs[(oldest + offset) % MAX_PERSISTED_LOGS]
        })
    }

    pub fn encode(&self, output: &mut [u8]) -> Result<usize, PersistentStateError> {
        let mut writer = Writer::new(output);
        writer.bytes(MAGIC)?;
        writer.u16(VERSION)?;
        writer.u64(self.boot_count)?;
        writer.u8(u8::from(self.previous_boot_complete))?;
        writer.u8(self.service_count as u8)?;
        writer.u8(self.config_count as u8)?;
        writer.u8(self.log_count as u8)?;
        writer.u16(self.account_data_len)?;
        writer.bytes(self.account_data())?;
        for policy in self.services() {
            writer.u16(policy.id.get())?;
            writer.u8(startup_tag(policy.startup))?;
            writer.u8(u8::from(policy.enabled))?;
        }
        for entry in self.config[..self.config_count].iter().flatten() {
            encode_config(&mut writer, *entry)?;
        }
        for record in self.logs() {
            writer.u64(record.sequence)?;
            writer.u64(record.timestamp_ms.unwrap_or(u64::MAX))?;
            writer.u8(log_level_tag(record.level))?;
            writer.text(record.source.as_str())?;
            writer.text(record.message.as_str())?;
        }
        Ok(writer.len())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, PersistentStateError> {
        let mut reader = Reader::new(bytes);
        if reader.bytes(4)? != MAGIC {
            return Err(PersistentStateError::InvalidHeader);
        }
        let version = reader.u16()?;
        if !(LEGACY_VERSION..=VERSION).contains(&version) {
            return Err(PersistentStateError::UnsupportedVersion);
        }
        let mut state = Self::new();
        state.boot_count = reader.u64()?;
        state.previous_boot_complete = decode_bool(reader.u8()?)?;
        let service_count = reader.u8()? as usize;
        let config_count = reader.u8()? as usize;
        let log_count = reader.u8()? as usize;
        if version >= 3 {
            let account_length = reader.u16()? as usize;
            let account_data = reader.bytes(account_length)?;
            state.set_account_data(account_data)?;
        }
        if service_count > state.services.len()
            || config_count > state.config.len()
            || log_count > MAX_PERSISTED_LOGS
        {
            return Err(PersistentStateError::CapacityReached);
        }
        for _ in 0..service_count {
            let id = ServiceId::new(reader.u16()?).ok_or(PersistentStateError::InvalidValue)?;
            let policy = PersistentServicePolicy {
                id,
                startup: startup_from_tag(reader.u8()?)?,
                enabled: decode_bool(reader.u8()?)?,
            };
            if state.service_policy(id).is_some() {
                return Err(PersistentStateError::DuplicateEntry);
            }
            state.set_service_policy(policy)?;
        }
        for _ in 0..config_count {
            let entry = decode_config(&mut reader, version)?;
            if state.config(entry.scope, entry.key).is_some() {
                return Err(PersistentStateError::DuplicateEntry);
            }
            state.set_config(entry.scope, entry.key, entry.value)?;
        }
        for _ in 0..log_count {
            let sequence = reader.u64()?;
            let timestamp = reader.u64()?;
            let level = log_level_from_tag(reader.u8()?)?;
            let source =
                BoundedText::new(reader.text()?).map_err(|_| PersistentStateError::InvalidValue)?;
            let message =
                BoundedText::new(reader.text()?).map_err(|_| PersistentStateError::InvalidValue)?;
            state.append_log(LogRecord {
                sequence,
                timestamp_ms: (timestamp != u64::MAX).then_some(timestamp),
                level,
                source,
                message,
            });
        }
        if !reader.is_empty() {
            return Err(PersistentStateError::InvalidValue);
        }
        Ok(state)
    }
}

impl Default for PersistentSystemState {
    fn default() -> Self {
        Self::new()
    }
}

fn encode_config(
    writer: &mut Writer<'_>,
    entry: PersistentConfigEntry,
) -> Result<(), PersistentStateError> {
    match entry.scope {
        ConfigScope::System => writer.u8(0)?,
        ConfigScope::Service(service) => {
            writer.u8(1)?;
            writer.u16(service.get())?;
        }
        ConfigScope::User(account) => {
            writer.u8(2)?;
            writer.u64(account.get())?;
        }
    }
    writer.text(entry.key.as_str())?;
    match entry.value {
        ConfigValue::Boolean(value) => {
            writer.u8(0)?;
            writer.u8(u8::from(value))?;
        }
        ConfigValue::Unsigned(value) => {
            writer.u8(1)?;
            writer.u64(value)?;
        }
        ConfigValue::Signed(value) => {
            writer.u8(2)?;
            writer.bytes(&value.to_le_bytes())?;
        }
        ConfigValue::Text(value) => {
            writer.u8(3)?;
            writer.text(value.as_str())?;
        }
    }
    Ok(())
}

fn decode_config(
    reader: &mut Reader<'_>,
    version: u16,
) -> Result<PersistentConfigEntry, PersistentStateError> {
    let scope = match reader.u8()? {
        0 => ConfigScope::System,
        1 => ConfigScope::Service(
            ServiceId::new(reader.u16()?).ok_or(PersistentStateError::InvalidValue)?,
        ),
        2 if version >= USER_SCOPE_VERSION => ConfigScope::User(
            crate::security::AccountId::from_nonzero(reader.u64()?)
                .ok_or(PersistentStateError::InvalidValue)?,
        ),
        _ => return Err(PersistentStateError::InvalidValue),
    };
    let key = ConfigKey::new(reader.text()?).map_err(|_| PersistentStateError::InvalidValue)?;
    if !safe_persisted_key(key.as_str()) {
        return Err(PersistentStateError::InvalidValue);
    }
    let value = match reader.u8()? {
        0 => ConfigValue::Boolean(decode_bool(reader.u8()?)?),
        1 => ConfigValue::Unsigned(reader.u64()?),
        2 => ConfigValue::Signed(i64::from_le_bytes(reader.bytes(8)?.try_into().unwrap())),
        3 => ConfigValue::text(reader.text()?).map_err(|_| PersistentStateError::InvalidValue)?,
        _ => return Err(PersistentStateError::InvalidValue),
    };
    Ok(PersistentConfigEntry { scope, key, value })
}

fn decode_bool(value: u8) -> Result<bool, PersistentStateError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(PersistentStateError::InvalidValue),
    }
}

fn startup_tag(mode: StartupMode) -> u8 {
    match mode {
        StartupMode::Automatic => 0,
        StartupMode::Manual => 1,
    }
}

fn startup_from_tag(value: u8) -> Result<StartupMode, PersistentStateError> {
    match value {
        0 => Ok(StartupMode::Automatic),
        1 => Ok(StartupMode::Manual),
        _ => Err(PersistentStateError::InvalidValue),
    }
}

fn log_level_tag(level: LogLevel) -> u8 {
    match level {
        LogLevel::Debug => 0,
        LogLevel::Info => 1,
        LogLevel::Warning => 2,
        LogLevel::Error => 3,
        LogLevel::Critical => 4,
    }
}

fn log_level_from_tag(value: u8) -> Result<LogLevel, PersistentStateError> {
    match value {
        0 => Ok(LogLevel::Debug),
        1 => Ok(LogLevel::Info),
        2 => Ok(LogLevel::Warning),
        3 => Ok(LogLevel::Error),
        4 => Ok(LogLevel::Critical),
        _ => Err(PersistentStateError::InvalidValue),
    }
}

struct Writer<'a> {
    output: &'a mut [u8],
    offset: usize,
}

impl<'a> Writer<'a> {
    fn new(output: &'a mut [u8]) -> Self {
        Self { output, offset: 0 }
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), PersistentStateError> {
        let end = self
            .offset
            .checked_add(bytes.len())
            .filter(|end| *end <= self.output.len())
            .ok_or(PersistentStateError::CapacityReached)?;
        self.output[self.offset..end].copy_from_slice(bytes);
        self.offset = end;
        Ok(())
    }

    fn u8(&mut self, value: u8) -> Result<(), PersistentStateError> {
        self.bytes(&[value])
    }

    fn u16(&mut self, value: u16) -> Result<(), PersistentStateError> {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> Result<(), PersistentStateError> {
        self.bytes(&value.to_le_bytes())
    }

    fn text(&mut self, value: &str) -> Result<(), PersistentStateError> {
        let length = u8::try_from(value.len()).map_err(|_| PersistentStateError::InvalidValue)?;
        self.u8(length)?;
        self.bytes(value.as_bytes())
    }

    fn len(&self) -> usize {
        self.offset
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn bytes(&mut self, length: usize) -> Result<&'a [u8], PersistentStateError> {
        let end = self
            .offset
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(PersistentStateError::Truncated)?;
        let result = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(result)
    }

    fn u8(&mut self) -> Result<u8, PersistentStateError> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, PersistentStateError> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, PersistentStateError> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    fn text(&mut self) -> Result<&'a str, PersistentStateError> {
        let length = self.u8()? as usize;
        core::str::from_utf8(self.bytes(length)?).map_err(|_| PersistentStateError::InvalidValue)
    }

    fn is_empty(&self) -> bool {
        self.offset == self.bytes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_service_policy_system_config_and_bounded_logs() {
        let id = ServiceId::new(7).unwrap();
        let key = ConfigKey::new("desktop.theme").unwrap();
        let mut state = PersistentSystemState::new();
        state.begin_boot().unwrap();
        state
            .set_service_policy(PersistentServicePolicy {
                id,
                startup: StartupMode::Manual,
                enabled: true,
            })
            .unwrap();
        state
            .set_config(ConfigScope::System, key, ConfigValue::text("Aero").unwrap())
            .unwrap();
        let mut logs = super::super::LogStore::<1>::new();
        logs.append(
            Some(42),
            LogLevel::Warning,
            "boot",
            "recovered previous boot",
        )
        .unwrap();
        state.append_log(logs.records().next().unwrap());

        let mut encoded = [0u8; 1024];
        let length = state.encode(&mut encoded).unwrap();
        let restored = PersistentSystemState::decode(&encoded[..length]).unwrap();
        assert_eq!(restored.boot_count(), 1);
        assert!(!restored.previous_boot_complete());
        assert_eq!(
            restored.service_policy(id).unwrap().startup,
            StartupMode::Manual
        );
        assert_eq!(
            restored.config(ConfigScope::System, key).unwrap().as_text(),
            Some("Aero")
        );
        assert_eq!(
            restored.logs().next().unwrap().message.as_str(),
            "recovered previous boot"
        );
    }

    #[test]
    fn round_trips_user_scoped_non_secret_configuration() {
        let account = crate::security::AccountId::from_nonzero(42).unwrap();
        let scope = ConfigScope::User(account);
        let key = ConfigKey::new("desktop.font_scale").unwrap();
        let mut state = PersistentSystemState::new();
        state
            .set_config(scope, key, ConfigValue::Unsigned(125))
            .unwrap();
        let mut bytes = [0; 128];
        let length = state.encode(&mut bytes).unwrap();
        let restored = PersistentSystemState::decode(&bytes[..length]).unwrap();
        assert_eq!(
            restored.config(scope, key),
            Some(ConfigValue::Unsigned(125))
        );
    }

    #[test]
    fn round_trips_bounded_account_verifier_data_without_plaintext_passwords() {
        let account_snapshot = b"NPAC\x01\x00\x00";
        let mut state = PersistentSystemState::new();
        state.set_account_data(account_snapshot).unwrap();
        let mut bytes = [0; 128];
        let length = state.encode(&mut bytes).unwrap();
        let restored = PersistentSystemState::decode(&bytes[..length]).unwrap();
        assert_eq!(restored.account_data(), account_snapshot);
    }

    #[test]
    fn rejects_secret_like_keys_and_removes_replaced_settings() {
        let key = ConfigKey::new("auth.PasswordHash").unwrap();
        let mut state = PersistentSystemState::new();
        assert_eq!(
            state.set_config(ConfigScope::System, key, ConfigValue::Unsigned(1)),
            Err(PersistentStateError::InvalidValue)
        );
        let safe_key = ConfigKey::new("desktop.theme").unwrap();
        state
            .set_config(ConfigScope::System, safe_key, ConfigValue::Unsigned(1))
            .unwrap();
        assert!(state.remove_config(ConfigScope::System, safe_key));
        assert_eq!(state.config(ConfigScope::System, safe_key), None);
        assert!(!state.remove_config(ConfigScope::System, safe_key));
    }

    #[test]
    fn rejects_invalid_service_ids_scopes_and_trailing_or_truncated_data() {
        let state = PersistentSystemState::new();
        let mut encoded = [0u8; 128];
        let length = state.encode(&mut encoded).unwrap();
        assert_eq!(
            PersistentSystemState::decode(&encoded[..length - 1]),
            Err(PersistentStateError::Truncated)
        );
        encoded[length] = 1;
        assert_eq!(
            PersistentSystemState::decode(&encoded[..length + 1]),
            Err(PersistentStateError::InvalidValue)
        );
        let mut invalid_service = [0u8; 24];
        invalid_service[..4].copy_from_slice(MAGIC);
        invalid_service[4..6].copy_from_slice(&VERSION.to_le_bytes());
        invalid_service[15] = 1;
        invalid_service[20..22].copy_from_slice(&0u16.to_le_bytes());
        invalid_service[22] = 0;
        invalid_service[23] = 1;
        assert_eq!(
            PersistentSystemState::decode(&invalid_service),
            Err(PersistentStateError::InvalidValue)
        );
    }

    #[test]
    fn decodes_legacy_version_one_system_configuration_records() {
        let mut state = PersistentSystemState::new();
        let key = ConfigKey::new("desktop.theme").unwrap();
        state
            .set_config(ConfigScope::System, key, ConfigValue::Unsigned(1))
            .unwrap();
        let mut encoded = [0u8; 128];
        let length = state.encode(&mut encoded).unwrap();
        encoded.copy_within(20..length, 18);
        encoded[4..6].copy_from_slice(&LEGACY_VERSION.to_le_bytes());
        let restored = PersistentSystemState::decode(&encoded[..length - 2]).unwrap();
        assert_eq!(
            restored.config(ConfigScope::System, key),
            Some(ConfigValue::Unsigned(1))
        );
    }

    #[test]
    fn decodes_legacy_version_two_user_scoped_configuration() {
        let account = crate::security::AccountId::from_nonzero(42).unwrap();
        let scope = ConfigScope::User(account);
        let key = ConfigKey::new("desktop.font_scale").unwrap();
        let mut state = PersistentSystemState::new();
        state
            .set_config(scope, key, ConfigValue::Unsigned(125))
            .unwrap();
        let mut encoded = [0u8; 128];
        let length = state.encode(&mut encoded).unwrap();
        encoded.copy_within(20..length, 18);
        encoded[4..6].copy_from_slice(&USER_SCOPE_VERSION.to_le_bytes());
        let restored = PersistentSystemState::decode(&encoded[..length - 2]).unwrap();
        assert_eq!(
            restored.config(scope, key),
            Some(ConfigValue::Unsigned(125))
        );
    }
}
