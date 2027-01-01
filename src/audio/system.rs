#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemSoundEvent {
    Startup,
    Shutdown,
    Login,
    Logout,
    Notification,
    Warning,
    Error,
    ApplicationAlert,
    DeviceConnected,
    DeviceDisconnected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemSoundConfig {
    pub enabled: bool,
    pub volume: u8,
}

impl SystemSoundConfig {
    pub const fn default_enabled() -> Self {
        Self {
            enabled: true,
            volume: 70,
        }
    }
}
