mod config;
mod ipc;
mod logging;
mod manager;
mod notification;
mod text;

pub use config::{ConfigError, ConfigKey, ConfigScope, ConfigStore, ConfigValue, MAX_CONFIG_TEXT};
pub use ipc::{IpcBroker, IpcError, IpcMessage, MAX_IPC_PAYLOAD};
pub use logging::{LogError, LogLevel, LogRecord, LogStore};
pub use manager::{
    ManagedService, PollReport, RestartPolicy, ServiceDescriptor, ServiceError, ServiceFailure,
    ServiceId, ServiceManager, ServiceState, ServiceStatus, StartupMode, MAX_SERVICES,
};
pub use notification::{
    Notification, NotificationCenter, NotificationError, NotificationId, NotificationPreferences,
    NotificationPriority, MAX_NOTIFICATION_TEXT,
};
pub use text::{BoundedText, TextError};
