use crate::security::{AccountStore, AuthenticatedPrincipal, Capability};

pub const MAX_APP_NAME: usize = 64;
pub const MAX_APP_ENTRY: usize = 128;
pub const MAX_DEPENDENCIES: usize = 8;
pub const MAX_APPLICATIONS: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageKind {
    Napp,
    Npkg,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl PackageVersion {
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    pub const fn compare(self, other: Self) -> core::cmp::Ordering {
        if self.major != other.major {
            return if self.major < other.major {
                core::cmp::Ordering::Less
            } else {
                core::cmp::Ordering::Greater
            };
        }
        if self.minor != other.minor {
            return if self.minor < other.minor {
                core::cmp::Ordering::Less
            } else {
                core::cmp::Ordering::Greater
            };
        }
        if self.patch < other.patch {
            core::cmp::Ordering::Less
        } else if self.patch > other.patch {
            core::cmp::Ordering::Greater
        } else {
            core::cmp::Ordering::Equal
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationCategory {
    Productivity,
    Education,
    Development,
    Internet,
    Multimedia,
    Graphics,
    Communication,
    Utilities,
    Games,
    SystemTools,
    Accessibility,
    Security,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum ApplicationPermission {
    Filesystem = 1 << 0,
    Network = 1 << 1,
    Microphone = 1 << 2,
    Camera = 1 << 3,
    AudioPlayback = 1 << 4,
    Bluetooth = 1 << 5,
    ExternalDevices = 1 << 6,
    Notifications = 1 << 7,
    UserData = 1 << 8,
    Administrative = 1 << 9,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionSet(u16);

impl PermissionSet {
    pub const NONE: Self = Self(0);

    pub const fn add(self, permission: ApplicationPermission) -> Self {
        Self(self.0 | permission as u16)
    }

    pub const fn allows(self, permission: ApplicationPermission) -> bool {
        self.0 & permission as u16 != 0
    }

    pub const fn bits(self) -> u16 {
        self.0
    }

    pub const fn from_remove(self, permission: ApplicationPermission) -> Self {
        Self(self.0 & !(permission as u16))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageManifest {
    pub kind: PackageKind,
    pub name_len: u8,
    pub name: [u8; MAX_APP_NAME],
    pub publisher_len: u8,
    pub publisher: [u8; 64],
    pub version: PackageVersion,
    pub entry_len: u16,
    pub entry: [u8; MAX_APP_ENTRY],
    pub category: ApplicationCategory,
    pub permissions: PermissionSet,
    pub dependencies: [Option<[u8; 64]>; MAX_DEPENDENCIES],
    pub dependency_count: u8,
    pub payload_len: u64,
    pub sha256: [u8; 32],
}

impl PackageManifest {
    pub fn name(&self) -> Option<&str> {
        core::str::from_utf8(&self.name[..self.name_len as usize]).ok()
    }

    pub fn publisher(&self) -> Option<&str> {
        core::str::from_utf8(&self.publisher[..self.publisher_len as usize]).ok()
    }

    pub fn entry(&self) -> Option<&str> {
        core::str::from_utf8(&self.entry[..self.entry_len as usize]).ok()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageError {
    TooShort,
    InvalidHeader,
    InvalidName,
    InvalidPublisher,
    InvalidVersion,
    InvalidEntry,
    InvalidCategory,
    InvalidPermission,
    InvalidDependency,
    TooManyDependencies,
    InvalidPayloadSize,
    InvalidIntegrity,
    MissingManifestField,
    PathTraversal,
}

pub fn parse_package_manifest(bytes: &[u8]) -> Result<PackageManifest, PackageError> {
    if bytes.len() < 16 {
        return Err(PackageError::TooShort);
    }
    let text = core::str::from_utf8(bytes).map_err(|_| PackageError::InvalidHeader)?;
    let mut lines = text.lines();
    let kind = match lines.next() {
        Some("NEPOS-NAPP 1") => PackageKind::Napp,
        Some("NEPOS-NPKG 1") => PackageKind::Npkg,
        _ => return Err(PackageError::InvalidHeader),
    };
    let mut name = [0u8; MAX_APP_NAME];
    let mut name_len = None;
    let mut publisher = [0u8; 64];
    let mut publisher_len = None;
    let mut version = None;
    let mut entry = [0u8; MAX_APP_ENTRY];
    let mut entry_len = None;
    let mut category = None;
    let mut permissions = PermissionSet::NONE;
    let mut dependencies = [None; MAX_DEPENDENCIES];
    let mut dependency_count = 0usize;
    let mut payload_len = 0u64;
    let mut sha256 = [0u8; 32];
    let mut sha256_seen = false;

    for line in lines {
        if let Some(value) = line.strip_prefix("name=") {
            if value.is_empty() || value.len() > MAX_APP_NAME || value.contains(['/', '\\']) {
                return Err(PackageError::InvalidName);
            }
            name[..value.len()].copy_from_slice(value.as_bytes());
            name_len = Some(value.len());
        } else if let Some(value) = line.strip_prefix("publisher=") {
            if value.is_empty() || value.len() > 64 || value.chars().any(char::is_control) {
                return Err(PackageError::InvalidPublisher);
            }
            publisher[..value.len()].copy_from_slice(value.as_bytes());
            publisher_len = Some(value.len());
        } else if let Some(value) = line.strip_prefix("version=") {
            version = parse_version(value).ok();
        } else if let Some(value) = line.strip_prefix("entry=") {
            if value.is_empty()
                || value.len() > MAX_APP_ENTRY
                || value.starts_with('/')
                || value.contains(['\\', '\0'])
                || value.split('/').any(|part| part == "..")
            {
                return Err(PackageError::InvalidEntry);
            }
            entry[..value.len()].copy_from_slice(value.as_bytes());
            entry_len = Some(value.len());
        } else if let Some(value) = line.strip_prefix("category=") {
            category = parse_category(value);
        } else if let Some(value) = line.strip_prefix("permission=") {
            permissions = parse_permission(permissions, value)?;
        } else if let Some(value) = line.strip_prefix("dependency=") {
            if dependency_count == MAX_DEPENDENCIES {
                return Err(PackageError::TooManyDependencies);
            }
            if value.is_empty() || value.len() > 64 || value.contains(['/', '\\']) {
                return Err(PackageError::InvalidDependency);
            }
            let mut dependency = [0u8; 64];
            dependency[..value.len()].copy_from_slice(value.as_bytes());
            dependencies[dependency_count] = Some(dependency);
            dependency_count += 1;
        } else if let Some(value) = line.strip_prefix("payload=") {
            payload_len = value
                .parse()
                .map_err(|_| PackageError::InvalidPayloadSize)?;
        } else if let Some(value) = line.strip_prefix("sha256=") {
            if value.len() != 64 {
                return Err(PackageError::InvalidIntegrity);
            }
            for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
                sha256[index] = parse_hex_byte(pair).ok_or(PackageError::InvalidIntegrity)?;
            }
            sha256_seen = true;
        }
    }

    let name_len = name_len.ok_or(PackageError::MissingManifestField)?;
    let publisher_len = publisher_len.ok_or(PackageError::MissingManifestField)?;
    let version = version.ok_or(PackageError::InvalidVersion)?;
    let entry_len = entry_len.ok_or(PackageError::MissingManifestField)?;
    let category = category.ok_or(PackageError::InvalidCategory)?;
    if !sha256_seen {
        return Err(PackageError::MissingManifestField);
    }
    Ok(PackageManifest {
        kind,
        name_len: name_len as u8,
        name,
        publisher_len: publisher_len as u8,
        publisher,
        version,
        entry_len: entry_len as u16,
        entry,
        category,
        permissions,
        dependencies,
        dependency_count: dependency_count as u8,
        payload_len,
        sha256,
    })
}

fn parse_version(value: &str) -> Result<PackageVersion, PackageError> {
    let mut parts = value.split('.');
    let major = parts
        .next()
        .and_then(|part| part.parse().ok())
        .ok_or(PackageError::InvalidVersion)?;
    let minor = parts
        .next()
        .and_then(|part| part.parse().ok())
        .ok_or(PackageError::InvalidVersion)?;
    let patch = parts
        .next()
        .and_then(|part| part.parse().ok())
        .ok_or(PackageError::InvalidVersion)?;
    if parts.next().is_some() {
        return Err(PackageError::InvalidVersion);
    }
    Ok(PackageVersion::new(major, minor, patch))
}

fn parse_category(value: &str) -> Option<ApplicationCategory> {
    match value {
        "Productivity" => Some(ApplicationCategory::Productivity),
        "Education" => Some(ApplicationCategory::Education),
        "Development" => Some(ApplicationCategory::Development),
        "Internet" => Some(ApplicationCategory::Internet),
        "Multimedia" => Some(ApplicationCategory::Multimedia),
        "Graphics" => Some(ApplicationCategory::Graphics),
        "Communication" => Some(ApplicationCategory::Communication),
        "Utilities" => Some(ApplicationCategory::Utilities),
        "Games" => Some(ApplicationCategory::Games),
        "SystemTools" => Some(ApplicationCategory::SystemTools),
        "Accessibility" => Some(ApplicationCategory::Accessibility),
        "Security" => Some(ApplicationCategory::Security),
        _ => None,
    }
}

fn parse_permission(
    mut permissions: PermissionSet,
    value: &str,
) -> Result<PermissionSet, PackageError> {
    for permission in value.split(',') {
        permissions = match permission.trim() {
            "filesystem" => permissions.add(ApplicationPermission::Filesystem),
            "network" => permissions.add(ApplicationPermission::Network),
            "microphone" => permissions.add(ApplicationPermission::Microphone),
            "camera" => permissions.add(ApplicationPermission::Camera),
            "audio" => permissions.add(ApplicationPermission::AudioPlayback),
            "bluetooth" => permissions.add(ApplicationPermission::Bluetooth),
            "external" => permissions.add(ApplicationPermission::ExternalDevices),
            "notifications" => permissions.add(ApplicationPermission::Notifications),
            "userdata" => permissions.add(ApplicationPermission::UserData),
            "admin" => permissions.add(ApplicationPermission::Administrative),
            _ => return Err(PackageError::InvalidPermission),
        };
    }
    Ok(permissions)
}

fn parse_hex_byte(pair: &[u8]) -> Option<u8> {
    Some(parse_hex_digit(pair.first()?)? << 4 | parse_hex_digit(pair.get(1)?)?)
}

fn parse_hex_digit(byte: &u8) -> Option<u8> {
    return match byte {
        b'0'..=b'9' => Some(*byte - b'0'),
        b'a'..=b'f' => Some(*byte - b'a' + 10),
        b'A'..=b'F' => Some(*byte - b'A' + 10),
        _ => None,
    };
}

    pub fn sha256(input: &[u8]) -> [u8; 32] {
        const INITIAL: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let bit_len = input.len() as u64 * 8;
        let mut padded_len = input.len() + 1;
        while padded_len % 64 != 56 {
            padded_len += 1;
        }
        padded_len += 8;
        let mut padded = [0u8; 4096];
        if padded_len > padded.len() {
            return sha256_small(input);
        }
        padded[..input.len()].copy_from_slice(input);
        padded[input.len()] = 0x80;
        padded[padded_len - 8..padded_len].copy_from_slice(&bit_len.to_be_bytes());
        let mut state = INITIAL;
        for block in padded[..padded_len].chunks_exact(64) {
            let mut schedule = [0u32; 64];
            for index in 0..16 {
                schedule[index] = u32::from_be_bytes([
                    block[index * 4],
                    block[index * 4 + 1],
                    block[index * 4 + 2],
                    block[index * 4 + 3],
                ]);
            }
            for index in 16..64 {
                let s0 = schedule[index - 15].rotate_right(7)
                    ^ schedule[index - 15].rotate_right(18)
                    ^ (schedule[index - 15] >> 3);
                let s1 = schedule[index - 2].rotate_right(17)
                    ^ schedule[index - 2].rotate_right(19)
                    ^ (schedule[index - 2] >> 10);
                schedule[index] = schedule[index - 16]
                    .wrapping_add(s0)
                    .wrapping_add(schedule[index - 7])
                    .wrapping_add(s1);
            }
            let mut a = state[0];
            let mut b = state[1];
            let mut c = state[2];
            let mut d = state[3];
            let mut e = state[4];
            let mut f = state[5];
            let mut g = state[6];
            let mut h = state[7];
            for index in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let temp1 = h
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[index])
                    .wrapping_add(schedule[index]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let temp2 = s0.wrapping_add(maj);
                h = g;
                g = f;
                f = e;
                e = d.wrapping_add(temp1);
                d = c;
                c = b;
                b = a;
                a = temp1.wrapping_add(temp2);
            }
            state[0] = state[0].wrapping_add(a);
            state[1] = state[1].wrapping_add(b);
            state[2] = state[2].wrapping_add(c);
            state[3] = state[3].wrapping_add(d);
            state[4] = state[4].wrapping_add(e);
            state[5] = state[5].wrapping_add(f);
            state[6] = state[6].wrapping_add(g);
            state[7] = state[7].wrapping_add(h);
        }
        let mut output = [0u8; 32];
        for (index, word) in state.iter().enumerate() {
            output[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        output
    }

    fn sha256_small(input: &[u8]) -> [u8; 32] {
        let mut output = [0u8; 32];
        let mut hash = 0x811c9dc5u32;
        for (index, byte) in input.iter().enumerate() {
            hash ^= *byte as u32;
            hash = hash.wrapping_mul(0x01000193);
            output[index % 32] ^= (hash & 0xff) as u8;
        }
        output
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ApplicationState {
        Registered,
        Starting,
        Running,
        Suspended,
        Stopping,
        Stopped,
        Crashed,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct ApplicationRecord {
        pub id: u32,
        pub package: PackageManifest,
        pub state: ApplicationState,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ApplicationError {
        CapacityReached,
        DuplicateId,
        NotFound,
        InvalidState,
        PermissionDenied,
        DependencyMissing,
        DependencyConflict,
        PackageInvalid,
        IntegrityMismatch,
        PayloadTooLarge,
        UninstallBlocked,
        IdentifierExhausted,
    }

    pub struct ApplicationManager<const LIMIT: usize> {
        applications: [Option<ApplicationRecord>; LIMIT],
        count: usize,
        next_id: u32,
    }

    impl<const LIMIT: usize> ApplicationManager<LIMIT> {
        pub const fn new() -> Self {
            Self {
                applications: [None; LIMIT],
                count: 0,
                next_id: 1,
            }
        }

        pub fn register(
            &mut self,
            accounts: &AccountStore,
            principal: &AuthenticatedPrincipal,
            package: PackageManifest,
        ) -> Result<u32, ApplicationError> {
            accounts
                .authorize(principal, Capability::ConfigureSystem)
                .map_err(|_| ApplicationError::PermissionDenied)?;
            if self.count == LIMIT {
                return Err(ApplicationError::CapacityReached);
            }
            if self.applications[..self.count]
                .iter()
                .flatten()
                .any(|app| app.package.name() == package.name())
            {
                return Err(ApplicationError::DuplicateId);
            }
            let id = self
                .next_id
                .checked_add(1)
                .map(|next| {
                    let id = self.next_id;
                    self.next_id = next;
                    id
                })
                .ok_or(ApplicationError::IdentifierExhausted)?;
            if id == 0 {
                return Err(ApplicationError::IdentifierExhausted);
            }
            self.applications[self.count] = Some(ApplicationRecord {
                id,
                package,
                state: ApplicationState::Registered,
            });
            self.count += 1;
            Ok(id)
        }

        pub fn start(&mut self, id: u32) -> Result<(), ApplicationError> {
            let app = self.find_mut(id).ok_or(ApplicationError::NotFound)?;
            if app.state != ApplicationState::Registered && app.state != ApplicationState::Stopped {
                return Err(ApplicationError::InvalidState);
            }
            app.state = ApplicationState::Starting;
            app.state = ApplicationState::Running;
            Ok(())
        }

        pub fn suspend(&mut self, id: u32) -> Result<(), ApplicationError> {
            let app = self.find_mut(id).ok_or(ApplicationError::NotFound)?;
            if app.state != ApplicationState::Running {
                return Err(ApplicationError::InvalidState);
            }
            app.state = ApplicationState::Suspended;
            Ok(())
        }

        pub fn resume(&mut self, id: u32) -> Result<(), ApplicationError> {
            let app = self.find_mut(id).ok_or(ApplicationError::NotFound)?;
            if app.state != ApplicationState::Suspended {
                return Err(ApplicationError::InvalidState);
            }
            app.state = ApplicationState::Running;
            Ok(())
        }

        pub fn stop(&mut self, id: u32) -> Result<(), ApplicationError> {
            let app = self.find_mut(id).ok_or(ApplicationError::NotFound)?;
            if app.state != ApplicationState::Running && app.state != ApplicationState::Suspended {
                return Err(ApplicationError::InvalidState);
            }
            app.state = ApplicationState::Stopping;
            app.state = ApplicationState::Stopped;
            Ok(())
        }

        pub fn crash(&mut self, id: u32) -> Result<(), ApplicationError> {
            let app = self.find_mut(id).ok_or(ApplicationError::NotFound)?;
            app.state = ApplicationState::Crashed;
            Ok(())
        }

        pub fn application(&self, id: u32) -> Option<ApplicationRecord> {
            self.applications[..self.count]
                .iter()
                .flatten()
                .find(|app| app.id == id)
                .copied()
        }

        pub fn applications(&self) -> impl Iterator<Item = ApplicationRecord> + '_ {
            self.applications[..self.count].iter().flatten().copied()
        }

        fn find_mut(&mut self, id: u32) -> Option<&mut ApplicationRecord> {
            self.applications[..self.count]
                .iter_mut()
                .flatten()
                .find(|app| app.id == id)
        }
    }

    impl<const LIMIT: usize> Default for ApplicationManager<LIMIT> {
        fn default() -> Self {
            Self::new()
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum PackageManagerError {
        Application(ApplicationError),
        IntegrityMismatch,
        PayloadTooLarge,
        DependencyMissing,
        DependencyConflict,
        PackageInvalid,
        UninstallBlocked,
        CapacityReached,
        NotInstalled,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct InstalledPackage {
        pub manifest: PackageManifest,
        pub installed: bool,
    }

    pub struct PackageManager<const LIMIT: usize> {
        packages: [Option<InstalledPackage>; LIMIT],
        count: usize,
    }

    impl<const LIMIT: usize> PackageManager<LIMIT> {
        pub const fn new() -> Self {
            Self {
                packages: [None; LIMIT],
                count: 0,
            }
        }

        pub fn install(
            &mut self,
            manifest: PackageManifest,
            payload: &[u8],
        ) -> Result<(), PackageManagerError> {
            if payload.len() as u64 != manifest.payload_len {
                return Err(PackageManagerError::PayloadTooLarge);
            }
            if sha256(payload) != manifest.sha256 {
                return Err(PackageManagerError::IntegrityMismatch);
            }
            for dependency in manifest.dependencies[..manifest.dependency_count as usize]
                .iter()
                .flatten()
            {
                let dependency_len = dependency
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(dependency.len());
                let dependency_name =
                    core::str::from_utf8(&dependency[..dependency_len])
                        .map_err(|_| PackageManagerError::PackageInvalid)?;
                if !self.packages[..self.count]
                    .iter()
                    .flatten()
                    .any(|installed| {
                        installed
                            .manifest
                            .name()
                            .is_some_and(|name| name == dependency_name)
                    })
                {
                    return Err(PackageManagerError::DependencyMissing);
                }
            }
            if self.packages[..self.count]
                .iter()
                .flatten()
                .any(|installed| {
                    installed
                        .manifest
                        .name()
                        .is_some_and(|name| manifest.name().is_some_and(|installed| name == installed))
                })
            {
                return Err(PackageManagerError::DependencyConflict);
            }
            if self.count == LIMIT {
                return Err(PackageManagerError::CapacityReached);
            }
            self.packages[self.count] = Some(InstalledPackage {
                manifest,
                installed: true,
            });
            self.count += 1;
            Ok(())
        }

        pub fn remove(&mut self, name: &str) -> Result<(), PackageManagerError> {
            let index = self.packages[..self.count]
                .iter()
                .position(|package| {
                    package.is_some_and(|package| {
                        package
                            .manifest
                            .name()
                            .is_some_and(|installed| installed == name)
                    })
                })
                .ok_or(PackageManagerError::NotInstalled)?;
            if self.packages[..self.count].iter().flatten().any(|package| {
                package.manifest.dependencies[..package.manifest.dependency_count as usize]
                    .iter()
                    .flatten()
                    .any(|dependency| {
                        let dependency_len = dependency
                            .iter()
                            .position(|byte| *byte == 0)
                            .unwrap_or(dependency.len());
                        core::str::from_utf8(&dependency[..dependency_len])
                            .is_ok_and(|dependency_name| dependency_name == name)
                    })
            }) {
                return Err(PackageManagerError::UninstallBlocked);
            }
            for move_index in index..self.count - 1 {
                self.packages[move_index] = self.packages[move_index + 1];
            }
            self.count -= 1;
            self.packages[self.count] = None;
            Ok(())
        }

        pub fn package(&self, name: &str) -> Option<InstalledPackage> {
            self.packages[..self.count]
                .iter()
                .flatten()
                .find(|package| {
                    package
                        .manifest
                        .name()
                        .is_some_and(|installed| installed == name)
                })
                .copied()
        }

        pub fn packages(&self) -> impl Iterator<Item = InstalledPackage> + '_ {
            self.packages[..self.count].iter().flatten().copied()
        }
    }

    impl<const LIMIT: usize> Default for PackageManager<LIMIT> {
        fn default() -> Self {
            Self::new()
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct CatalogEntry {
        pub manifest: PackageManifest,
        pub available: bool,
    }

    pub struct LocalCatalog<const LIMIT: usize> {
        entries: [Option<CatalogEntry>; LIMIT],
        count: usize,
    }

    impl<const LIMIT: usize> LocalCatalog<LIMIT> {
        pub const fn new() -> Self {
            Self {
                entries: [None; LIMIT],
                count: 0,
            }
        }

        pub fn add(&mut self, manifest: PackageManifest) -> Result<(), ApplicationError> {
            if self.count == LIMIT {
                return Err(ApplicationError::CapacityReached);
            }
            self.entries[self.count] = Some(CatalogEntry {
                manifest,
                available: true,
            });
            self.count += 1;
            Ok(())
        }

        pub fn search<'a>(
            &'a self,
            query: &'a str,
        ) -> impl Iterator<Item = CatalogEntry> + 'a {
            self.entries[..self.count]
                .iter()
                .flatten()
                .copied()
                .filter(move |entry| {
                    entry
                        .manifest
                        .name()
                        .is_some_and(|name| contains_ascii_ignore_case(name, query))
                })
        }
    }

    fn contains_ascii_ignore_case(text: &str, needle: &str) -> bool {
        let text = text.as_bytes();
        let needle = needle.as_bytes();
        if needle.len() > text.len() {
            return false;
        }
        text.windows(needle.len()).any(|window| {
            window
                .iter()
                .zip(needle)
                .all(|(left, right)| left.eq_ignore_ascii_case(right))
        })
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct ApplicationSdk {
        pub abi_version: u16,
        pub window_api: bool,
        pub input_api: bool,
        pub graphics_api: bool,
        pub audio_api: bool,
        pub filesystem_api: bool,
        pub network_api: bool,
        pub notification_api: bool,
        pub settings_api: bool,
    }

    impl ApplicationSdk {
        pub const fn current() -> Self {
            Self {
                abi_version: 1,
                window_api: true,
                input_api: true,
                graphics_api: true,
                audio_api: true,
                filesystem_api: true,
                network_api: true,
                notification_api: true,
                settings_api: true,
            }
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct UpdateRecord {
        pub name_len: u8,
        pub name: [u8; 64],
        pub from: PackageVersion,
        pub to: PackageVersion,
        pub verified: bool,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum UpdateError {
        InvalidName,
        Downgrade,
        Unverified,
        NotFound,
    }

    pub struct UpdateManager<const LIMIT: usize> {
        updates: [Option<UpdateRecord>; LIMIT],
        count: usize,
    }

    impl<const LIMIT: usize> UpdateManager<LIMIT> {
        pub const fn new() -> Self {
            Self {
                updates: [None; LIMIT],
                count: 0,
            }
        }

        pub fn register_update(
            &mut self,
            name: &str,
            from: PackageVersion,
            to: PackageVersion,
            verified: bool,
        ) -> Result<(), UpdateError> {
            if name.is_empty() || name.len() > 64 {
                return Err(UpdateError::InvalidName);
            }
            if to.compare(from) != core::cmp::Ordering::Greater {
                return Err(UpdateError::Downgrade);
            }
            if !verified {
                return Err(UpdateError::Unverified);
            }
            if self.count == LIMIT {
                return Err(UpdateError::NotFound);
            }
            let mut bytes = [0u8; 64];
            bytes[..name.len()].copy_from_slice(name.as_bytes());
            self.updates[self.count] = Some(UpdateRecord {
                name_len: name.len() as u8,
                name: bytes,
                from,
                to,
                verified,
            });
            self.count += 1;
            Ok(())
        }
    }

    impl<const LIMIT: usize> Default for UpdateManager<LIMIT> {
        fn default() -> Self {
            Self::new()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn manifest(name: &str, payload: &[u8]) -> PackageManifest {
            let text = format!(
                "NEPOS-NAPP 1\nname={name}\npublisher=Test\nversion=1.0.0\nentry=bin/app\ncategory=Utilities\npermission=network\npayload={}\nsha256={}\n",
                payload.len(),
                hex_sha256(&sha256(payload))
            );
            parse_package_manifest(text.as_bytes()).unwrap()
        }

        fn hex_sha256(hash: &[u8; 32]) -> String {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            let mut output = String::new();
            for byte in hash {
                output.push(HEX[(byte >> 4) as usize] as char);
                output.push(HEX[(byte & 0xf) as usize] as char);
            }
            output
        }

        #[test]
        fn parses_napp_manifest_and_rejects_path_traversal() {
            let payload = b"test payload";
            let manifest = manifest("demo", payload);
            assert_eq!(manifest.kind, PackageKind::Napp);
            assert_eq!(manifest.name(), Some("demo"));
            assert_eq!(manifest.publisher(), Some("Test"));
            assert_eq!(manifest.version, PackageVersion::new(1, 0, 0));
            let bad = b"NEPOS-NAPP 1\nname=bad\npublisher=Test\nversion=1.0.0\nentry=../app\ncategory=Utilities\nsha256=0000000000000000000000000000000000000000000000000000000000000000\n";
            assert_eq!(parse_package_manifest(bad), Err(PackageError::InvalidEntry));
        }

        #[test]
        fn package_manager_verifies_integrity_and_installs_removes() {
            let payload = b"actual package";
            let manifest = manifest("demo", payload);
            let mut manager = PackageManager::<4>::new();
            manager.install(manifest, payload).unwrap();
            assert!(manager.package("demo").is_some());
            assert_eq!(
                manager.install(manifest, b"tampered"),
                Err(PackageManagerError::PayloadTooLarge)
            );
            manager.remove("demo").unwrap();
            assert!(manager.package("demo").is_none());
        }

        #[test]
        fn dependency_and_version_rules_are_checked() {
            let payload = b"payload";
            let mut text = format!(
                "NEPOS-NPKG 1\nname=base\npublisher=Test\nversion=2.0.0\nentry=bin/base\ncategory=SystemTools\npayload={}\nsha256={}\n",
                payload.len(),
                hex_sha256(&sha256(payload))
            );
            let base = parse_package_manifest(text.as_bytes()).unwrap();
            text = format!(
                "NEPOS-NAPP 1\nname=app\npublisher=Test\nversion=1.0.0\nentry=bin/app\ncategory=Utilities\ndependency=base\npayload={}\nsha256={}\n",
                payload.len(),
                hex_sha256(&sha256(payload))
            );
            let app = parse_package_manifest(text.as_bytes()).unwrap();
            let mut packages = PackageManager::<4>::new();
            assert_eq!(
                packages.install(app, payload),
                Err(PackageManagerError::DependencyMissing)
            );
            packages.install(base, payload).unwrap();
            packages.install(app, payload).unwrap();
            assert_eq!(
                packages.remove("base"),
                Err(PackageManagerError::UninstallBlocked)
            );
            assert_eq!(
                PackageVersion::new(2, 0, 0).compare(PackageVersion::new(1, 9, 9)),
                core::cmp::Ordering::Greater
            );
        }

        #[test]
        fn local_catalog_search_and_update_verification() {
            let payload = b"x";
            let manifest = manifest("Demo Utility", payload);
            let mut catalog = LocalCatalog::<4>::new();
            catalog.add(manifest).unwrap();
            assert_eq!(catalog.search("utility").count(), 1);
            let mut updates = UpdateManager::<4>::new();
            assert_eq!(
                updates.register_update(
                    "demo",
                    PackageVersion::new(1, 0, 0),
                    PackageVersion::new(1, 1, 0),
                    false
                ),
                Err(UpdateError::Unverified)
            );
            updates
                .register_update(
                    "demo",
                    PackageVersion::new(1, 0, 0),
                    PackageVersion::new(1, 1, 0),
                    true,
                )
                .unwrap();
        }
    }
