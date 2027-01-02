mod config;
mod ipc;
mod logging;
mod manager;
mod notification;
mod persistence;
mod text;

pub use config::{ConfigError, ConfigKey, ConfigScope, ConfigStore, ConfigValue, MAX_CONFIG_TEXT};
pub use ipc::{IpcBroker, IpcDiagnostics, IpcError, IpcMessage, MAX_IPC_PAYLOAD};
pub use logging::{LogError, LogLevel, LogRecord, LogStore};
pub use manager::{
    ManagedService, PollReport, RestartPolicy, ServiceDescriptor, ServiceError, ServiceFailure,
    ServiceId, ServiceManager, ServiceState, ServiceStatus, StartupMode, MAX_SERVICES,
};
pub use notification::{
    Notification, NotificationCenter, NotificationError, NotificationId, NotificationPreferences,
    NotificationPriority, MAX_NOTIFICATION_TEXT,
};
pub use persistence::{
    PersistentServicePolicy, PersistentStateError, PersistentSystemState,
    MAX_PERSISTED_ACCOUNT_BYTES, MAX_PERSISTED_LOGS,
};
pub use text::{BoundedText, TextError};
