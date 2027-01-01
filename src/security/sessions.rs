use super::accounts::{AccountId, AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

pub const MAX_SESSIONS: usize = 8;
const IDLE_TIMEOUT_MS: u64 = 15 * 60 * 1_000;
const MAX_SESSION_AGE_MS: u64 = 24 * 60 * 60 * 1_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionId(u64);

impl SessionId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionState {
    Active,
    Locked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionSummary {
    pub id: SessionId,
    pub account_id: AccountId,
    pub state: SessionState,
    pub created_at_ms: u64,
    pub last_activity_ms: u64,
}

#[derive(Clone, Copy)]
struct Session {
    id: SessionId,
    principal: AuthenticatedPrincipal,
    state: SessionState,
    created_at_ms: u64,
    last_activity_ms: u64,
}

impl Session {
    fn summary(self) -> SessionSummary {
        SessionSummary {
            id: self.id,
            account_id: self.principal.account_id(),
            state: self.state,
            created_at_ms: self.created_at_ms,
            last_activity_ms: self.last_activity_ms,
        }
    }

    fn expired(self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.created_at_ms) >= MAX_SESSION_AGE_MS
            || now_ms.saturating_sub(self.last_activity_ms) >= IDLE_TIMEOUT_MS
    }
}

/// Manages logical authenticated sessions; it does not provide process isolation.
pub struct SessionManager {
    sessions: [Option<Session>; MAX_SESSIONS],
    next_id: u64,
    last_now_ms: u64,
}

impl SessionManager {
    pub const fn new() -> Self {
        Self {
            sessions: [None; MAX_SESSIONS],
            next_id: 1,
            last_now_ms: 0,
        }
    }

    pub fn create(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        now_ms: u64,
    ) -> Result<SessionId, SecurityError> {
        accounts.authorize(principal, Capability::UseDesktop)?;
        self.check_time(now_ms)?;
        self.cleanup_expired_at(now_ms);
        let index = self
            .sessions
            .iter()
            .position(Option::is_none)
            .ok_or(SecurityError::SessionCapacityReached)?;
        let id = SessionId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(SecurityError::IdentifierExhausted)?;
        self.sessions[index] = Some(Session {
            id,
            principal: *principal,
            state: SessionState::Active,
            created_at_ms: now_ms,
            last_activity_ms: now_ms,
        });
        Ok(id)
    }

    pub fn summary(&self, id: SessionId) -> Option<SessionSummary> {
        self.find(id).copied().map(Session::summary)
    }

    pub fn sessions(&self) -> impl Iterator<Item = SessionSummary> + '_ {
        self.sessions
            .iter()
            .flatten()
            .copied()
            .map(Session::summary)
    }

    pub fn lock(
        &mut self,
        id: SessionId,
        principal: &AuthenticatedPrincipal,
    ) -> Result<(), SecurityError> {
        let session = self.find_mut(id).ok_or(SecurityError::AccountNotFound)?;
        if !same_principal(session, principal) {
            return Err(SecurityError::NotAuthorized);
        }
        session.state = SessionState::Locked;
        Ok(())
    }

    pub fn unlock(
        &mut self,
        accounts: &AccountStore,
        id: SessionId,
        principal: &AuthenticatedPrincipal,
        now_ms: u64,
    ) -> Result<(), SecurityError> {
        accounts.authorize(principal, Capability::UseDesktop)?;
        self.check_time(now_ms)?;
        if self.find(id).is_some_and(|session| session.expired(now_ms)) {
            self.remove(id);
            return Err(SecurityError::AuthenticationFailed);
        }
        let session = self.find_mut(id).ok_or(SecurityError::AccountNotFound)?;
        if session.state != SessionState::Locked
            || session.principal.account_id() != principal.account_id()
        {
            return Err(SecurityError::AuthenticationFailed);
        }
        session.principal = *principal;
        session.state = SessionState::Active;
        session.last_activity_ms = now_ms;
        Ok(())
    }

    pub fn touch(
        &mut self,
        accounts: &AccountStore,
        id: SessionId,
        principal: &AuthenticatedPrincipal,
        now_ms: u64,
    ) -> Result<(), SecurityError> {
        accounts.authorize(principal, Capability::UseDesktop)?;
        self.check_time(now_ms)?;
        if self.find(id).is_some_and(|session| session.expired(now_ms)) {
            self.remove(id);
            return Err(SecurityError::AuthenticationFailed);
        }
        let Some(session) = self.find_mut(id) else {
            return Err(SecurityError::AccountNotFound);
        };
        if session.state != SessionState::Active || !same_principal(session, principal) {
            return Err(SecurityError::NotAuthorized);
        }
        session.last_activity_ms = now_ms;
        Ok(())
    }

    pub fn terminate(
        &mut self,
        id: SessionId,
        principal: &AuthenticatedPrincipal,
    ) -> Result<(), SecurityError> {
        let index = self
            .sessions
            .iter()
            .position(|session| session.is_some_and(|session| session.id == id))
            .ok_or(SecurityError::AccountNotFound)?;
        if !self.sessions[index]
            .as_ref()
            .is_some_and(|session| same_principal(session, principal))
        {
            return Err(SecurityError::NotAuthorized);
        }
        self.sessions[index] = None;
        Ok(())
    }

    pub fn cleanup_expired(&mut self, now_ms: u64) -> Result<usize, SecurityError> {
        self.check_time(now_ms)?;
        Ok(self.cleanup_expired_at(now_ms))
    }

    fn cleanup_expired_at(&mut self, now_ms: u64) -> usize {
        let mut removed = 0;
        for session in &mut self.sessions {
            if session.is_some_and(|session| session.expired(now_ms)) {
                *session = None;
                removed += 1;
            }
        }
        removed
    }

    fn find(&self, id: SessionId) -> Option<&Session> {
        self.sessions
            .iter()
            .flatten()
            .find(|session| session.id == id)
    }

    fn find_mut(&mut self, id: SessionId) -> Option<&mut Session> {
        self.sessions
            .iter_mut()
            .flatten()
            .find(|session| session.id == id)
    }

    fn remove(&mut self, id: SessionId) {
        if let Some(session) = self
            .sessions
            .iter_mut()
            .find(|session| session.is_some_and(|session| session.id == id))
        {
            *session = None;
        }
    }

    fn check_time(&mut self, now_ms: u64) -> Result<(), SecurityError> {
        if now_ms < self.last_now_ms {
            return Err(SecurityError::ClockMovedBackwards);
        }
        self.last_now_ms = now_ms;
        Ok(())
    }
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

fn same_principal(session: &Session, principal: &AuthenticatedPrincipal) -> bool {
    session.principal.account_id() == principal.account_id()
        && session.principal.credential_epoch == principal.credential_epoch
}
