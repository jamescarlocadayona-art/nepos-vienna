use crate::security::{AccountId, AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

use super::{BoundedText, ServiceId, TextError};

pub const MAX_CONFIG_TEXT: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigScope {
    System,
    Service(ServiceId),
    User(AccountId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfigKey(BoundedText<32>);

impl ConfigKey {
    pub fn new(value: &str) -> Result<Self, ConfigError> {
        BoundedText::new(value)
            .map(Self)
            .map_err(ConfigError::InvalidKey)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigValue {
    Boolean(bool),
    Unsigned(u64),
    Signed(i64),
    Text(BoundedText<MAX_CONFIG_TEXT>),
}

impl ConfigValue {
    pub fn text(value: &str) -> Result<Self, ConfigError> {
        BoundedText::new(value)
            .map(Self::Text)
            .map_err(ConfigError::InvalidValue)
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    InvalidKey(TextError),
    InvalidValue(TextError),
    NotAuthorized,
    CapacityReached,
}

impl From<SecurityError> for ConfigError {
    fn from(_: SecurityError) -> Self {
        Self::NotAuthorized
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ConfigEntry {
    scope: ConfigScope,
    key: ConfigKey,
    value: ConfigValue,
}

pub struct ConfigStore<const LIMIT: usize> {
    entries: [Option<ConfigEntry>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> ConfigStore<LIMIT> {
    pub const fn new() -> Self {
        Self {
            entries: [None; LIMIT],
            count: 0,
        }
    }

    pub(crate) fn get(&self, scope: ConfigScope, key: ConfigKey) -> Option<ConfigValue> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|entry| entry.scope == scope && entry.key == key)
            .map(|entry| entry.value)
    }

    pub fn get_authorized(
        &self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        scope: ConfigScope,
        key: ConfigKey,
    ) -> Result<Option<ConfigValue>, ConfigError> {
        authorize_scope(accounts, principal, scope)?;
        Ok(self.get(scope, key))
    }

    pub fn set(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        scope: ConfigScope,
        key: ConfigKey,
        value: ConfigValue,
    ) -> Result<(), ConfigError> {
        authorize_scope(accounts, principal, scope)?;
        if let Some(entry) = self.entries[..self.count]
            .iter_mut()
            .flatten()
            .find(|entry| entry.scope == scope && entry.key == key)
        {
            entry.value = value;
            return Ok(());
        }
        if self.count == LIMIT {
            return Err(ConfigError::CapacityReached);
        }
        self.entries[self.count] = Some(ConfigEntry { scope, key, value });
        self.count += 1;
        Ok(())
    }

    pub fn remove(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        scope: ConfigScope,
        key: ConfigKey,
    ) -> Result<bool, ConfigError> {
        authorize_scope(accounts, principal, scope)?;
        let Some(index) = self.entries[..self.count]
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.scope == scope && entry.key == key))
        else {
            return Ok(false);
        };
        for move_index in index..self.count - 1 {
            self.entries[move_index] = self.entries[move_index + 1];
        }
        self.count -= 1;
        self.entries[self.count] = None;
        Ok(true)
    }

    pub(crate) fn entries(
        &self,
        scope: ConfigScope,
    ) -> impl Iterator<Item = (ConfigKey, ConfigValue)> + '_ {
        self.entries[..self.count]
            .iter()
            .flatten()
            .filter(move |entry| entry.scope == scope)
            .map(|entry| (entry.key, entry.value))
    }

    pub fn entries_authorized<'a>(
        &'a self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        scope: ConfigScope,
    ) -> Result<impl Iterator<Item = (ConfigKey, ConfigValue)> + 'a, ConfigError> {
        authorize_scope(accounts, principal, scope)?;
        Ok(self.entries(scope))
    }
}

impl<const LIMIT: usize> Default for ConfigStore<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

fn authorize_scope(
    accounts: &AccountStore,
    principal: &AuthenticatedPrincipal,
    scope: ConfigScope,
) -> Result<(), ConfigError> {
    match scope {
        ConfigScope::System => accounts.authorize(principal, Capability::ConfigureSystem)?,
        ConfigScope::Service(_) => accounts.authorize(principal, Capability::ManageServices)?,
        ConfigScope::User(account_id) => {
            if principal.account_id() != account_id {
                return Err(ConfigError::NotAuthorized);
            }
            accounts.authorize(principal, Capability::ManageOwnProfile)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_keys_and_values_are_bounded_and_validated() {
        let key = ConfigKey::new("desktop.theme").unwrap();
        assert_eq!(key.as_str(), "desktop.theme");
        assert_eq!(
            ConfigKey::new(""),
            Err(ConfigError::InvalidKey(TextError::Empty))
        );
        assert_eq!(
            ConfigValue::text("value\n"),
            Err(ConfigError::InvalidValue(TextError::InvalidCharacter))
        );
        assert_eq!(ConfigValue::text("value").unwrap().as_text(), Some("value"));
    }
}
