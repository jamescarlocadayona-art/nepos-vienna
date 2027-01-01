use crate::applications::{ApplicationPermission, PermissionSet as ApplicationPermissionSet};
use crate::network::{FirewallAction, FirewallRule, FirewallTable};
use crate::security::{
    AccountStore, AuthenticatedPrincipal, Capability, RecoveryManager,
    SecurityEventKind, SecurityMonitor, SecuritySeverity, UpdateManager,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecurityManagerError {
    NotAuthorized,
    CapacityReached,
    PermissionDenied,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrivacyPreferences {
    pub camera: bool,
    pub microphone: bool,
    pub notifications: bool,
    pub diagnostics: bool,
    pub network_applications: bool,
}

impl PrivacyPreferences {
    pub const fn restrictive() -> Self {
        Self {
            camera: false,
            microphone: false,
            notifications: false,
            diagnostics: false,
            network_applications: false,
        }
    }
}

pub struct SecurityManager {
    pub firewall: FirewallTable<64>,
    pub firewall_enabled: bool,
    pub monitor: SecurityMonitor<128>,
    pub recovery: RecoveryManager<16>,
    pub updates: UpdateManager<32, 8>,
    pub privacy: PrivacyPreferences,
    app_permissions: [(u32, ApplicationPermissionSet); 32],
    app_permission_count: usize,
}

impl SecurityManager {
    pub const fn new() -> Self {
        Self {
            firewall: FirewallTable::new(FirewallAction::Deny),
            firewall_enabled: true,
            monitor: SecurityMonitor::new(),
            recovery: RecoveryManager::new(),
            updates: UpdateManager::new(),
            privacy: PrivacyPreferences::restrictive(),
            app_permissions: [(0, ApplicationPermissionSet::NONE); 32],
            app_permission_count: 0,
        }
    }

    pub fn configure_firewall(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        enabled: bool,
        rule: Option<FirewallRule>,
    ) -> Result<(), SecurityManagerError> {
        accounts
            .authorize(principal, Capability::ConfigureSystem)
            .map_err(|_| SecurityManagerError::NotAuthorized)?;
        self.firewall_enabled = enabled;
        if let Some(rule) = rule {
            self.firewall.add(rule).map_err(|_| SecurityManagerError::CapacityReached)?;
        }
        let _ = self.monitor.record(
            0,
            SecuritySeverity::Info,
            SecurityEventKind::ConfigurationChange,
        );
        Ok(())
    }

    pub fn grant_application_permission(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        app_id: u32,
        permission: ApplicationPermission,
        granted: bool,
    ) -> Result<(), SecurityManagerError> {
        accounts
            .authorize(principal, Capability::SetPermissions)
            .map_err(|_| SecurityManagerError::NotAuthorized)?;
        let index = self.app_permissions[..self.app_permission_count]
            .iter()
            .position(|(id, _)| *id == app_id);
        if let Some(index) = index {
            let set = self.app_permissions[index].1;
            self.app_permissions[index].1 = if granted {
                set.add(permission)
            } else {
                ApplicationPermissionSet::from_remove(set, permission)
            };
        } else {
            if self.app_permission_count == self.app_permissions.len() {
                return Err(SecurityManagerError::CapacityReached);
            }
            let set = if granted {
                ApplicationPermissionSet::NONE.add(permission)
            } else {
                ApplicationPermissionSet::NONE
            };
            self.app_permissions[self.app_permission_count] = (app_id, set);
            self.app_permission_count += 1;
        }
        Ok(())
    }

    pub fn application_allows(&self, app_id: u32, permission: ApplicationPermission) -> bool {
        self.app_permissions[..self.app_permission_count]
            .iter()
            .find(|(id, _)| *id == app_id)
            .is_some_and(|(_, set)| set.allows(permission))
    }

    pub fn set_privacy(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        privacy: PrivacyPreferences,
    ) -> Result<(), SecurityManagerError> {
        accounts
            .authorize(principal, Capability::ManageOwnProfile)
            .map_err(|_| SecurityManagerError::NotAuthorized)?;
        self.privacy = privacy;
        Ok(())
    }
}

impl Default for SecurityManager {
    fn default() -> Self {
        Self::new()
    }
}
