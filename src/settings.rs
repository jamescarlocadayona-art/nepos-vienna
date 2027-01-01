use crate::desktop::theme::{ThemeKind, Wallpaper};
use crate::security::{AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsCategory {
    System,
    Personalization,
    Display,
    Sound,
    NetworkInternet,
    Cellular,
    Firmware,
    Devices,
    Bluetooth,
    Accounts,
    PrivacySecurity,
    Applications,
    Storage,
    Power,
    TimeLanguage,
    Accessibility,
    UpdatesRecovery,
    About,
}

impl SettingsCategory {
    pub const ALL: [Self; 18] = [
        Self::System,
        Self::Personalization,
        Self::Display,
        Self::Sound,
        Self::NetworkInternet,
        Self::Cellular,
        Self::Firmware,
        Self::Devices,
        Self::Bluetooth,
        Self::Accounts,
        Self::PrivacySecurity,
        Self::Applications,
        Self::Storage,
        Self::Power,
        Self::TimeLanguage,
        Self::Accessibility,
        Self::UpdatesRecovery,
        Self::About,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Personalization => "Personalization",
            Self::Display => "Display",
            Self::Sound => "Sound",
            Self::NetworkInternet => "Network & Internet",
            Self::Cellular => "Cellular",
            Self::Firmware => "Firmware & BIOS Updates",
            Self::Devices => "Devices",
            Self::Bluetooth => "Bluetooth",
            Self::Accounts => "Accounts",
            Self::PrivacySecurity => "Privacy & Security",
            Self::Applications => "Applications",
            Self::Storage => "Storage",
            Self::Power => "Power",
            Self::TimeLanguage => "Time & Language",
            Self::Accessibility => "Accessibility",
            Self::UpdatesRecovery => "Updates & Recovery",
            Self::About => "About NepOS",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlPanelView {
    Category,
    ClassicIcons,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClassicControlPanelItem {
    SystemInformation,
    DeviceManager,
    NetworkConnections,
    Sound,
    Display,
    PowerOptions,
    UserAccounts,
    ProgramsFeatures,
    AdministrativeTools,
    Firewall,
    DateTime,
    Fonts,
    Keyboard,
    Mouse,
    StorageManagement,
}

impl ClassicControlPanelItem {
    pub const ALL: [Self; 15] = [
        Self::SystemInformation,
        Self::DeviceManager,
        Self::NetworkConnections,
        Self::Sound,
        Self::Display,
        Self::PowerOptions,
        Self::UserAccounts,
        Self::ProgramsFeatures,
        Self::AdministrativeTools,
        Self::Firewall,
        Self::DateTime,
        Self::Fonts,
        Self::Keyboard,
        Self::Mouse,
        Self::StorageManagement,
    ];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingScope {
    System,
    User,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingKey {
    Theme,
    Wallpaper,
    AccentColor,
    Transparency,
    DesktopIcons,
    TaskbarAppearance,
    DisplayWidth,
    DisplayHeight,
    DisplayRefresh,
    DisplayScale,
    MasterVolume,
    OutputMuted,
    MicrophoneVolume,
    NetworkAutoDhcp,
    CellularRadioEnabled,
    MobileDataEnabled,
    RoamingAllowed,
    PreferredSimSlot,
    PreferredNetworkTechnology,
    MobileDataWarningBytes,
    FirmwareAutomaticChecks,
    FirmwareNotifications,
    FirmwareAutoDownload,
    FirmwareVerifiedSourcesOnly,
    FirmwareCheckIntervalHours,
    FirewallEnabled,
    TextScale,
    FontFamily,
    FontWeight,
    HighContrast,
    ReducedAnimations,
    ScreenTimeoutSeconds,
    SleepTimeoutSeconds,
    TimeZone,
    SystemSoundTheme,
    CursorTheme,
    CursorSize,
    PointerSpeed,
    PointerAcceleration,
    ScrollSpeed,
    LeftHandedMouse,
    CursorVisible,
    AutoUpdates,
    UpdateNotifications,
    DiagnosticData,
    CameraAccess,
    MicrophoneAccess,
    NotificationAccess,
    WallpaperFit,
    SpotlightEnabled,
    SpotlightInterval,
    FeedbackEnabled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingValue {
    Boolean(bool),
    Unsigned(u32),
    Theme(ThemeKind),
    Wallpaper(Wallpaper),
    Accent([u8; 3]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingEntry {
    pub scope: SettingScope,
    pub key: SettingKey,
    pub value: SettingValue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsError {
    CapacityReached,
    NotFound,
    InvalidValue,
    NotAuthorized,
    PersistenceUnavailable,
    CorruptData,
}

impl From<SecurityError> for SettingsError {
    fn from(_: SecurityError) -> Self {
        Self::NotAuthorized
    }
}

pub struct SettingsManager<const LIMIT: usize> {
    entries: [Option<SettingEntry>; LIMIT],
    count: usize,
    change_sequence: u64,
    persistence_available: bool,
}

impl<const LIMIT: usize> SettingsManager<LIMIT> {
    pub const fn new() -> Self {
        Self {
            entries: [None; LIMIT],
            count: 0,
            change_sequence: 0,
            persistence_available: false,
        }
    }

    pub fn set_persistence_available(&mut self, available: bool) {
        self.persistence_available = available;
    }

    pub fn set(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        entry: SettingEntry,
    ) -> Result<(), SettingsError> {
        validate_setting(entry.key, entry.value)?;
        match entry.scope {
            SettingScope::System => {
                accounts.authorize(principal, Capability::ConfigureSystem)?;
            }
            SettingScope::User => {
                accounts.authorize(principal, Capability::ManageOwnProfile)?;
            }
        }
        if let Some(existing) = self.entries[..self.count]
            .iter_mut()
            .flatten()
            .find(|existing| existing.scope == entry.scope && existing.key == entry.key)
        {
            *existing = entry;
        } else {
            if self.count == LIMIT {
                return Err(SettingsError::CapacityReached);
            }
            self.entries[self.count] = Some(entry);
            self.count += 1;
        }
        self.change_sequence = self.change_sequence.saturating_add(1);
        Ok(())
    }

    pub(crate) fn set_user_preference(
        &mut self,
        key: SettingKey,
        value: SettingValue,
    ) -> Result<(), SettingsError> {
        validate_setting(key, value)?;
        let entry = SettingEntry {
            scope: SettingScope::User,
            key,
            value,
        };
        if let Some(existing) = self.entries[..self.count]
            .iter_mut()
            .flatten()
            .find(|existing| existing.scope == entry.scope && existing.key == entry.key)
        {
            *existing = entry;
        } else {
            if self.count == LIMIT {
                return Err(SettingsError::CapacityReached);
            }
            self.entries[self.count] = Some(entry);
            self.count += 1;
        }
        self.change_sequence = self.change_sequence.saturating_add(1);
        Ok(())
    }

    pub fn get(&self, scope: SettingScope, key: SettingKey) -> Option<SettingValue> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|entry| entry.scope == scope && entry.key == key)
            .map(|entry| entry.value)
    }

    pub fn remove(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        scope: SettingScope,
        key: SettingKey,
    ) -> Result<bool, SettingsError> {
        match scope {
            SettingScope::System => accounts.authorize(principal, Capability::ConfigureSystem)?,
            SettingScope::User => accounts.authorize(principal, Capability::ManageOwnProfile)?,
        }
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
        self.change_sequence = self.change_sequence.saturating_add(1);
        Ok(true)
    }

    pub fn entries(&self) -> impl Iterator<Item = SettingEntry> + '_ {
        self.entries[..self.count].iter().flatten().copied()
    }

    pub const fn change_sequence(&self) -> u64 {
        self.change_sequence
    }

    pub fn export(&self) -> Result<SettingsSnapshot<LIMIT>, SettingsError> {
        if !self.persistence_available {
            return Err(SettingsError::PersistenceUnavailable);
        }
        let mut entries = [None; LIMIT];
        entries[..self.count].copy_from_slice(&self.entries[..self.count]);
        Ok(SettingsSnapshot {
            entries,
            count: self.count,
            change_sequence: self.change_sequence,
        })
    }

    pub fn import(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        snapshot: SettingsSnapshot<LIMIT>,
    ) -> Result<(), SettingsError> {
        accounts.authorize(principal, Capability::ConfigureSystem)?;
        if !self.persistence_available {
            return Err(SettingsError::PersistenceUnavailable);
        }
        if snapshot.count > LIMIT {
            return Err(SettingsError::CorruptData);
        }
        for entry in snapshot.entries[..snapshot.count].iter().flatten() {
            validate_setting(entry.key, entry.value)?;
        }
        self.entries = snapshot.entries;
        self.count = snapshot.count;
        self.change_sequence = snapshot.change_sequence.checked_add(1).unwrap_or(u64::MAX);
        Ok(())
    }

    pub fn theme(&self) -> ThemeKind {
        match self.get(SettingScope::System, SettingKey::Theme) {
            Some(SettingValue::Theme(theme)) => theme,
            _ => ThemeKind::Aero,
        }
    }

    pub fn wallpaper(&self) -> Wallpaper {
        match self.get(SettingScope::System, SettingKey::Wallpaper) {
            Some(SettingValue::Wallpaper(wallpaper)) => wallpaper,
            _ => Wallpaper::Vienna,
        }
    }
}

impl<const LIMIT: usize> Default for SettingsManager<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingsSnapshot<const LIMIT: usize> {
    entries: [Option<SettingEntry>; LIMIT],
    count: usize,
    change_sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemInformation {
    pub nepos_version: &'static str,
    pub build: &'static str,
    pub kernel_version: &'static str,
    pub cpu_vendor: &'static str,
    pub architecture: &'static str,
    pub usable_memory_bytes: u64,
}

fn validate_setting(key: SettingKey, value: SettingValue) -> Result<(), SettingsError> {
    match (key, value) {
        (SettingKey::Theme, SettingValue::Theme(_))
        | (SettingKey::Wallpaper, SettingValue::Wallpaper(_))
        | (SettingKey::AccentColor, SettingValue::Accent(_)) => Ok(()),
        (
            SettingKey::Transparency
            | SettingKey::DesktopIcons
            | SettingKey::OutputMuted
            | SettingKey::NetworkAutoDhcp
            | SettingKey::CellularRadioEnabled
            | SettingKey::MobileDataEnabled
            | SettingKey::RoamingAllowed
            | SettingKey::FirmwareAutomaticChecks
            | SettingKey::FirmwareNotifications
            | SettingKey::FirmwareAutoDownload
            | SettingKey::FirmwareVerifiedSourcesOnly
            | SettingKey::FirewallEnabled
            | SettingKey::HighContrast
            | SettingKey::ReducedAnimations
            | SettingKey::LeftHandedMouse
            | SettingKey::CursorVisible
            | SettingKey::AutoUpdates
            | SettingKey::UpdateNotifications
            | SettingKey::DiagnosticData
            | SettingKey::CameraAccess
            | SettingKey::MicrophoneAccess
            | SettingKey::NotificationAccess
            | SettingKey::SpotlightEnabled
            | SettingKey::FeedbackEnabled,
            SettingValue::Boolean(_),
        ) => Ok(()),
        (
            SettingKey::DisplayWidth
            | SettingKey::DisplayHeight
            | SettingKey::DisplayRefresh
            | SettingKey::DisplayScale
            | SettingKey::MasterVolume
            | SettingKey::MicrophoneVolume
            | SettingKey::TextScale
            | SettingKey::FontFamily
            | SettingKey::FontWeight
            | SettingKey::ScreenTimeoutSeconds
            | SettingKey::SleepTimeoutSeconds
            | SettingKey::TimeZone
            | SettingKey::CursorSize
            | SettingKey::PointerSpeed
            | SettingKey::PointerAcceleration
            | SettingKey::ScrollSpeed
            | SettingKey::CursorTheme
            | SettingKey::WallpaperFit
            | SettingKey::SpotlightInterval
            | SettingKey::PreferredSimSlot
            | SettingKey::PreferredNetworkTechnology
            | SettingKey::MobileDataWarningBytes
            | SettingKey::FirmwareCheckIntervalHours,
            SettingValue::Unsigned(value),
        ) => match key {
            SettingKey::MasterVolume | SettingKey::MicrophoneVolume => {
                if value <= 100 {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::DisplayScale | SettingKey::TextScale => {
                if (50..=400).contains(&value) {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::FontFamily => {
                if value <= 2 {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::FontWeight => {
                if matches!(value, 400 | 500 | 600 | 700) {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::TimeZone => {
                if value <= 26 {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::CursorSize => {
                if (50..=200).contains(&value) {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::PointerSpeed
            | SettingKey::PointerAcceleration
            | SettingKey::ScrollSpeed => {
                if (1..=400).contains(&value) {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::CursorTheme => {
                if value <= 4 {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::WallpaperFit | SettingKey::SpotlightInterval => {
                if value <= 4 {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::PreferredSimSlot => {
                if value <= 16 {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::PreferredNetworkTechnology => {
                if value <= 4 {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            SettingKey::FirmwareCheckIntervalHours => {
                if (1..=720).contains(&value) {
                    Ok(())
                } else {
                    Err(SettingsError::InvalidValue)
                }
            }
            _ => Ok(()),
        },
        _ => Err(SettingsError::InvalidValue),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_categories_and_control_panel_modes_are_complete() {
        assert_eq!(SettingsCategory::ALL.len(), 18);
        assert_eq!(
            SettingsCategory::NetworkInternet.title(),
            "Network & Internet"
        );
        assert_eq!(ControlPanelView::Category, ControlPanelView::Category);
    }

    #[test]
    fn setting_values_validate_volume_scale_and_theme() {
        assert_eq!(
            validate_setting(SettingKey::MasterVolume, SettingValue::Unsigned(101),),
            Err(SettingsError::InvalidValue)
        );
        assert_eq!(
            validate_setting(SettingKey::TextScale, SettingValue::Unsigned(125),),
            Ok(())
        );
        assert_eq!(
            validate_setting(SettingKey::Theme, SettingValue::Theme(ThemeKind::Classic),),
            Ok(())
        );
        assert_eq!(
            validate_setting(SettingKey::MobileDataEnabled, SettingValue::Boolean(true)),
            Ok(())
        );
        assert_eq!(
            validate_setting(
                SettingKey::PreferredNetworkTechnology,
                SettingValue::Unsigned(5)
            ),
            Err(SettingsError::InvalidValue)
        );
        assert_eq!(
            validate_setting(
                SettingKey::FirmwareCheckIntervalHours,
                SettingValue::Unsigned(24)
            ),
            Ok(())
        );
        assert_eq!(
            validate_setting(
                SettingKey::FirmwareCheckIntervalHours,
                SettingValue::Unsigned(0)
            ),
            Err(SettingsError::InvalidValue)
        );
        assert_eq!(
            validate_setting(
                SettingKey::FirmwareAutoDownload,
                SettingValue::Boolean(false)
            ),
            Ok(())
        );
        assert_eq!(
            validate_setting(SettingKey::FeedbackEnabled, SettingValue::Boolean(true)),
            Ok(())
        );
        assert_eq!(
            validate_setting(SettingKey::FontFamily, SettingValue::Unsigned(2)),
            Ok(())
        );
        assert_eq!(
            validate_setting(SettingKey::FontFamily, SettingValue::Unsigned(3)),
            Err(SettingsError::InvalidValue)
        );
        assert_eq!(
            validate_setting(SettingKey::FontWeight, SettingValue::Unsigned(600)),
            Ok(())
        );
        assert_eq!(
            validate_setting(SettingKey::FontWeight, SettingValue::Unsigned(550)),
            Err(SettingsError::InvalidValue)
        );
    }
}
