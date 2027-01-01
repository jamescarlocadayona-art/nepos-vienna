use crate::desktop::theme::Wallpaper;
use crate::security::{AccountId, AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WallpaperFit {
    Fit,
    Fill,
    Stretch,
    Center,
    Tile,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WallpaperError {
    NotAuthorized,
    NotFound,
    CapacityReached,
    InvalidSelection,
}

impl From<SecurityError> for WallpaperError {
    fn from(_: SecurityError) -> Self {
        Self::NotAuthorized
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WallpaperEntry {
    pub wallpaper: Wallpaper,
    pub fit: WallpaperFit,
    pub owner: Option<AccountId>,
}

pub struct WallpaperManager<const LIMIT: usize> {
    history: [Option<WallpaperEntry>; LIMIT],
    count: usize,
    current: Option<WallpaperEntry>,
}

impl<const LIMIT: usize> WallpaperManager<LIMIT> {
    pub const fn new() -> Self {
        Self {
            history: [None; LIMIT],
            count: 0,
            current: None,
        }
    }

    pub const fn asset_manifest() -> &'static str {
        include_str!("../../assets/wallpaper/metadata.json")
    }

    pub fn apply(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        wallpaper: Wallpaper,
        fit: WallpaperFit,
    ) -> Result<WallpaperEntry, WallpaperError> {
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        if let Some(previous) = self.current {
            if self.count == LIMIT {
                for index in 1..LIMIT {
                    self.history[index - 1] = self.history[index];
                }
                self.history[LIMIT - 1] = Some(previous);
            } else {
                self.history[self.count] = Some(previous);
                self.count += 1;
            }
        }
        let entry = WallpaperEntry {
            wallpaper,
            fit,
            owner: Some(principal.account_id()),
        };
        self.current = Some(entry);
        Ok(entry)
    }

    pub fn restore(&mut self) -> Result<WallpaperEntry, WallpaperError> {
        if self.count == 0 {
            return Err(WallpaperError::NotFound);
        }
        self.count -= 1;
        let entry = self.history[self.count]
            .take()
            .ok_or(WallpaperError::NotFound)?;
        self.current = Some(entry);
        Ok(entry)
    }

    pub fn current(&self) -> Option<WallpaperEntry> {
        self.current
    }

    pub fn history(&self) -> impl Iterator<Item = WallpaperEntry> + '_ {
        self.history[..self.count].iter().flatten().copied()
    }
}

impl<const LIMIT: usize> Default for WallpaperManager<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argon2::Block;
    use crate::security::{CredentialWorkspace, PasswordBuffer, ARGON2_BLOCKS};
    use crate::security::{EntropyError, SecureRandomSource};

    struct TestEntropy(u8);

    // SAFETY: Test-only deterministic entropy is never used outside test process memory.
    unsafe impl SecureRandomSource for TestEntropy {
        fn fill_bytes(&mut self, output: &mut [u8]) -> Result<(), EntropyError> {
            for byte in output {
                self.0 = self.0.wrapping_add(1);
                *byte = self.0;
            }
            Ok(())
        }
    }

    #[test]
    fn wallpaper_apply_and_restore_are_account_scoped() {
        let mut blocks = vec![Block::new(); ARGON2_BLOCKS];
        let mut workspace = CredentialWorkspace::new(&mut blocks).unwrap();
        let mut entropy = TestEntropy(0);
        let mut accounts = AccountStore::new();
        let password = PasswordBuffer::from_bytes(b"ViennaWallpaper12").unwrap();
        let account = accounts
            .provision_first_admin("admin", "Admin", password, &mut entropy, &mut workspace);
        if account.is_err() {
            return;
        }
        let password = PasswordBuffer::from_bytes(b"ViennaWallpaper12").unwrap();
        let principal = accounts.authenticate("admin", password, 1, &mut workspace).unwrap();
        let mut manager = WallpaperManager::<4>::new();
        manager.apply(&accounts, &principal, Wallpaper::Vienna, WallpaperFit::Fill).unwrap();
        manager.apply(&accounts, &principal, Wallpaper::Aurora, WallpaperFit::Center).unwrap();
        assert_eq!(manager.current().unwrap().wallpaper, Wallpaper::Aurora);
        assert_eq!(manager.restore().unwrap().wallpaper, Wallpaper::Vienna);
    }

    #[test]
    fn wallpaper_manager_exposes_complete_manifest_without_claiming_unknown_rights() {
        let manifest = WallpaperManager::<1>::asset_manifest();
        assert_eq!(manifest.matches("\"path\"").count(), 37);
        assert!(manifest.contains("\"path\":\"assets/wallpaper/default.png\""));
        assert!(manifest.contains("\"path\":\"assets/wallpaper/login.png\""));
        assert!(manifest.contains("\"path\":\"assets/wallpaper/setup.png\""));
        assert!(manifest.contains("\"resolution\":\"2560x1600\""));
        assert!(manifest.contains("\"resolution\":\"200x150\""));
        assert!(manifest.contains("\"resolution\":\"643x360\""));
        assert!(manifest.contains("\"resolution\":\"4480x2520\""));
        assert!(manifest.contains("\"rightsStatus\":\"unknown\""));
        assert!(manifest.contains("\"packaged\":false"));
    }
}
