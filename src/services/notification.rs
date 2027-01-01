use crate::security::{AccountId, AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

use super::{BoundedText, TextError};

pub const MAX_NOTIFICATION_TEXT: usize = 120;
const MAX_NOTIFICATION_SOURCE: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NotificationId(u64);

impl NotificationId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum NotificationPriority {
    Low,
    Normal,
    High,
    Critical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NotificationPreferences {
    pub enabled: bool,
    pub minimum_priority: NotificationPriority,
}

impl NotificationPreferences {
    pub const DEFAULT: Self = Self {
        enabled: true,
        minimum_priority: NotificationPriority::Low,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Notification {
    pub id: NotificationId,
    pub recipient: Option<AccountId>,
    pub timestamp_ms: Option<u64>,
    pub priority: NotificationPriority,
    pub source: BoundedText<MAX_NOTIFICATION_SOURCE>,
    pub message: BoundedText<MAX_NOTIFICATION_TEXT>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationError {
    InvalidSource(TextError),
    InvalidMessage(TextError),
    IdentifierExhausted,
    CapacityReached,
    NotAuthorized,
    NotFound,
}

impl From<SecurityError> for NotificationError {
    fn from(_: SecurityError) -> Self {
        Self::NotAuthorized
    }
}

#[derive(Clone, Copy)]
struct UserPreference {
    account_id: AccountId,
    preferences: NotificationPreferences,
}

pub struct NotificationCenter<const LIMIT: usize, const USERS: usize> {
    notifications: [Option<Notification>; LIMIT],
    next_slot: usize,
    len: usize,
    next_id: u64,
    preferences: [Option<UserPreference>; USERS],
    preference_count: usize,
}

impl<const LIMIT: usize, const USERS: usize> NotificationCenter<LIMIT, USERS> {
    pub const fn new() -> Self {
        Self {
            notifications: [None; LIMIT],
            next_slot: 0,
            len: 0,
            next_id: 1,
            preferences: [None; USERS],
            preference_count: 0,
        }
    }

    pub fn notify(
        &mut self,
        recipient: Option<AccountId>,
        timestamp_ms: Option<u64>,
        priority: NotificationPriority,
        source: &str,
        message: &str,
    ) -> Result<Option<NotificationId>, NotificationError> {
        if LIMIT == 0 {
            return Err(NotificationError::CapacityReached);
        }
        let source = BoundedText::new(source).map_err(NotificationError::InvalidSource)?;
        let message = BoundedText::new(message).map_err(NotificationError::InvalidMessage)?;
        if let Some(account_id) = recipient {
            let preferences = self.preferences(account_id);
            if !preferences.enabled || priority < preferences.minimum_priority {
                return Ok(None);
            }
        }
        let id = NotificationId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(NotificationError::IdentifierExhausted)?;
        if self.notifications[self.next_slot].is_none() {
            self.len += 1;
        }
        self.notifications[self.next_slot] = Some(Notification {
            id,
            recipient,
            timestamp_ms,
            priority,
            source,
            message,
        });
        self.next_slot = (self.next_slot + 1) % LIMIT;
        Ok(Some(id))
    }

    pub(crate) fn notifications_for(
        &self,
        account_id: AccountId,
    ) -> impl Iterator<Item = Notification> + '_ {
        self.notifications
            .iter()
            .flatten()
            .copied()
            .filter(move |notification| notification.recipient.is_none_or(|id| id == account_id))
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn notifications_for_authorized<'a>(
        &'a self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<impl Iterator<Item = Notification> + 'a, NotificationError> {
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        Ok(self.notifications_for(principal.account_id()))
    }

    pub fn dismiss(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: NotificationId,
    ) -> Result<(), NotificationError> {
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        let index = self
            .notifications
            .iter()
            .position(|notification| notification.is_some_and(|notification| notification.id == id))
            .ok_or(NotificationError::NotFound)?;
        if self.notifications[index].is_some_and(|notification| {
            notification
                .recipient
                .is_some_and(|account_id| account_id != principal.account_id())
        }) {
            return Err(NotificationError::NotAuthorized);
        }
        self.notifications[index] = None;
        self.len = self.len.saturating_sub(1);
        Ok(())
    }

    pub fn set_preferences(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        preferences: NotificationPreferences,
    ) -> Result<(), NotificationError> {
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        let account_id = principal.account_id();
        if let Some(existing) = self.preferences[..self.preference_count]
            .iter_mut()
            .flatten()
            .find(|entry| entry.account_id == account_id)
        {
            existing.preferences = preferences;
            return Ok(());
        }
        if self.preference_count == USERS {
            return Err(NotificationError::CapacityReached);
        }
        self.preferences[self.preference_count] = Some(UserPreference {
            account_id,
            preferences,
        });
        self.preference_count += 1;
        Ok(())
    }

    pub fn preferences(&self, account_id: AccountId) -> NotificationPreferences {
        self.preferences[..self.preference_count]
            .iter()
            .flatten()
            .find(|entry| entry.account_id == account_id)
            .map_or(NotificationPreferences::DEFAULT, |entry| entry.preferences)
    }
}

impl<const LIMIT: usize, const USERS: usize> Default for NotificationCenter<LIMIT, USERS> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_notifications_are_visible_and_history_is_bounded() {
        let mut center = NotificationCenter::<2, 0>::new();
        let first = center
            .notify(None, None, NotificationPriority::Normal, "system", "ready")
            .unwrap()
            .unwrap();
        center
            .notify(None, Some(1), NotificationPriority::High, "app", "started")
            .unwrap();
        center
            .notify(
                None,
                Some(2),
                NotificationPriority::Critical,
                "power",
                "warning",
            )
            .unwrap();

        assert_eq!(
            center.notifications_for(AccountId::new(1).unwrap()).count(),
            2
        );
        assert!(!center
            .notifications_for(AccountId::new(1).unwrap())
            .any(|notification| notification.id == first));
    }

    #[test]
    fn invalid_notification_text_is_rejected() {
        let mut center = NotificationCenter::<1, 0>::new();
        assert_eq!(
            center.notify(
                None,
                None,
                NotificationPriority::Low,
                "service",
                "bad\ntext"
            ),
            Err(NotificationError::InvalidMessage(
                TextError::InvalidCharacter
            ))
        );
    }
}
