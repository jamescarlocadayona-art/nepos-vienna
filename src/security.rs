mod accounts;
mod credentials;
mod manager;
mod monitor;
mod recovery;
mod sessions;
mod updates;

pub use accounts::{
    AccountId, AccountRole, AccountState, AccountStore, AccountSummary, AuthenticatedPrincipal,
    Capability, NewAccount, PasswordChange, PermissionSet, SecurityError, MAX_ACCOUNTS,
};
pub use credentials::{
    CredentialWorkspace, EntropyError, HardwareEntropy, PasswordBuffer, SecureRandomSource,
    ARGON2_BLOCKS, ARGON2_WORKSPACE_BYTES, PASSWORD_MAX_BYTES, PASSWORD_MIN_BYTES,
};
pub use sessions::{SessionId, SessionManager, SessionState, SessionSummary, MAX_SESSIONS};
pub use manager::{PrivacyPreferences, SecurityManager, SecurityManagerError};
pub use monitor::{SecurityEvent, SecurityEventKind, SecurityMonitor, SecuritySeverity};
pub use recovery::{RecoveryAction, RecoveryPoint, RecoveryManager, RecoveryError};
pub use updates::{
    DownloadState, SignatureKey, UpdateComponent, UpdateError, UpdateHistoryRecord,
    UpdateMetadata, UpdateManager, UpdateState, UpdateWorkflow,
};
