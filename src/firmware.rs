use core::cmp::Ordering;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};

use crate::{
    applications::sha256,
    security::{
        AccountStore, AuthenticatedPrincipal, Capability, SecurityError, SignatureKey,
        UpdateWorkflow,
    },
    services::{NotificationCenter, NotificationError, NotificationId, NotificationPriority},
};

pub const ESRT_HEADER_BYTES: usize = 16;
pub const ESRT_ENTRY_BYTES: usize = 40;
pub const MAX_FIRMWARE_VERSION_PARTS: usize = 4;
const SIGNED_METADATA_BYTES: usize = 151;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    InvalidInput,
    InvalidVersion,
    InvalidEsrt,
    InvalidSmbios,
    InvalidSmbiosString,
    CapacityReached,
    DeviceNotFound,
    UpdateNotFound,
    UntrustedSource,
    InvalidSignature,
    PayloadHashMismatch,
    PayloadLengthMismatch,
    IncompatibleDevice,
    UnknownHardwareRevision,
    StaleVersion,
    Downgrade,
    UnsupportedUpdateMethod,
    InsufficientPower,
    PowerStatusUnknown,
    InsufficientStagingSpace,
    ExplicitApprovalRequired,
    InvalidAuthorization,
    UpdateNotVerified,
    BackendFailure,
    IdentifierExhausted,
    NotAuthorized,
    Notification(NotificationError),
    Security(SecurityError),
}

impl From<SecurityError> for FirmwareError {
    fn from(error: SecurityError) -> Self {
        Self::Security(error)
    }
}

impl From<NotificationError> for FirmwareError {
    fn from(error: NotificationError) -> Self {
        Self::Notification(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirmwareVersion {
    parts: [u32; MAX_FIRMWARE_VERSION_PARTS],
    part_count: u8,
}

impl FirmwareVersion {
    pub fn parse(text: &str) -> Result<Self, FirmwareError> {
        if text.is_empty() {
            return Err(FirmwareError::InvalidVersion);
        }
        let mut parts = [0; MAX_FIRMWARE_VERSION_PARTS];
        let mut part_count = 0usize;
        for component in text.split('.') {
            if component.is_empty()
                || component.len() > 1 && component.starts_with('0')
                || !component.bytes().all(|byte| byte.is_ascii_digit())
                || part_count == MAX_FIRMWARE_VERSION_PARTS
            {
                return Err(FirmwareError::InvalidVersion);
            }
            parts[part_count] = component
                .parse()
                .map_err(|_| FirmwareError::InvalidVersion)?;
            part_count += 1;
        }
        Ok(Self {
            parts,
            part_count: part_count as u8,
        })
    }

    pub const fn from_esrt(value: u32) -> Self {
        Self {
            parts: [value, 0, 0, 0],
            part_count: 1,
        }
    }

    pub const fn parts(self) -> [u32; MAX_FIRMWARE_VERSION_PARTS] {
        self.parts
    }

    pub const fn part_count(self) -> u8 {
        self.part_count
    }

    pub fn compare(self, other: Self) -> Ordering {
        self.parts.cmp(&other.parts)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareEnvironment {
    Uefi,
    LegacyBios,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareResourceType {
    SystemFirmware,
    DeviceFirmware,
    UefiDriver,
    Unknown(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EsrtEntry {
    pub resource_id: [u8; 16],
    pub resource_type: FirmwareResourceType,
    pub firmware_version: FirmwareVersion,
    pub lowest_supported_version: FirmwareVersion,
    pub capsule_flags: u32,
    pub last_attempt_version: u32,
    pub last_attempt_status: u32,
}

pub struct EsrtTable<const LIMIT: usize> {
    entries: [Option<EsrtEntry>; LIMIT],
    count: usize,
    pub resource_count_max: u32,
    pub resource_version: u64,
}

impl<const LIMIT: usize> EsrtTable<LIMIT> {
    pub fn parse(bytes: &[u8]) -> Result<Self, FirmwareError> {
        if bytes.len() < ESRT_HEADER_BYTES {
            return Err(FirmwareError::InvalidEsrt);
        }
        let count = read_u32(bytes, 0).ok_or(FirmwareError::InvalidEsrt)? as usize;
        let resource_count_max = read_u32(bytes, 4).ok_or(FirmwareError::InvalidEsrt)?;
        let resource_version = read_u64(bytes, 8).ok_or(FirmwareError::InvalidEsrt)?;
        let entries_size = count
            .checked_mul(ESRT_ENTRY_BYTES)
            .ok_or(FirmwareError::InvalidEsrt)?;
        let required = ESRT_HEADER_BYTES
            .checked_add(entries_size)
            .ok_or(FirmwareError::InvalidEsrt)?;
        if count > LIMIT || count > resource_count_max as usize || bytes.len() < required {
            return Err(FirmwareError::InvalidEsrt);
        }

        let mut entries = [None; LIMIT];
        for (index, destination) in entries.iter_mut().take(count).enumerate() {
            let offset = ESRT_HEADER_BYTES + index * ESRT_ENTRY_BYTES;
            let resource_type =
                match read_u32(bytes, offset + 16).ok_or(FirmwareError::InvalidEsrt)? {
                    1 => FirmwareResourceType::SystemFirmware,
                    2 => FirmwareResourceType::DeviceFirmware,
                    3 => FirmwareResourceType::UefiDriver,
                    value => FirmwareResourceType::Unknown(value),
                };
            let firmware_version =
                read_u32(bytes, offset + 20).ok_or(FirmwareError::InvalidEsrt)?;
            let lowest_supported_version =
                read_u32(bytes, offset + 24).ok_or(FirmwareError::InvalidEsrt)?;
            let capsule_flags = read_u32(bytes, offset + 28).ok_or(FirmwareError::InvalidEsrt)?;
            let last_attempt_version =
                read_u32(bytes, offset + 32).ok_or(FirmwareError::InvalidEsrt)?;
            let last_attempt_status =
                read_u32(bytes, offset + 36).ok_or(FirmwareError::InvalidEsrt)?;
            *destination = Some(EsrtEntry {
                resource_id: bytes[offset..offset + 16]
                    .try_into()
                    .map_err(|_| FirmwareError::InvalidEsrt)?,
                resource_type,
                firmware_version: FirmwareVersion::from_esrt(firmware_version),
                lowest_supported_version: FirmwareVersion::from_esrt(lowest_supported_version),
                capsule_flags,
                last_attempt_version,
                last_attempt_status,
            });
        }
        Ok(Self {
            entries,
            count,
            resource_count_max,
            resource_version,
        })
    }

    pub fn entries(&self) -> impl Iterator<Item = EsrtEntry> + '_ {
        self.entries[..self.count].iter().flatten().copied()
    }
}

pub const CAPSULE_FLAGS_PERSIST_ACROSS_RESET: u32 = 0x0001_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmbiosInfo<'a> {
    pub bios_vendor: Option<&'a str>,
    pub bios_version: Option<&'a str>,
    pub bios_release_date: Option<&'a str>,
    pub system_manufacturer: Option<&'a str>,
    pub system_model: Option<&'a str>,
    pub system_version: Option<&'a str>,
    pub board_manufacturer: Option<&'a str>,
    pub board_model: Option<&'a str>,
    pub board_version: Option<&'a str>,
}

impl<'a> SmbiosInfo<'a> {
    pub const fn empty() -> Self {
        Self {
            bios_vendor: None,
            bios_version: None,
            bios_release_date: None,
            system_manufacturer: None,
            system_model: None,
            system_version: None,
            board_manufacturer: None,
            board_model: None,
            board_version: None,
        }
    }
}

pub fn parse_smbios_table(bytes: &[u8]) -> Result<SmbiosInfo<'_>, FirmwareError> {
    let mut info = SmbiosInfo::empty();
    let mut offset = 0usize;
    let mut found_structure = false;
    while offset < bytes.len() {
        let header = bytes
            .get(offset..offset + 4)
            .ok_or(FirmwareError::InvalidSmbios)?;
        let structure_type = header[0];
        let formatted_length = header[1] as usize;
        if formatted_length < 4 {
            return Err(FirmwareError::InvalidSmbios);
        }
        let formatted_end = offset
            .checked_add(formatted_length)
            .filter(|end| *end <= bytes.len())
            .ok_or(FirmwareError::InvalidSmbios)?;
        let strings = &bytes[formatted_end..];
        let terminator = strings
            .windows(2)
            .position(|pair| pair == [0, 0])
            .ok_or(FirmwareError::InvalidSmbios)?;
        let next_offset = formatted_end
            .checked_add(terminator)
            .and_then(|end| end.checked_add(2))
            .ok_or(FirmwareError::InvalidSmbios)?;
        found_structure = true;

        match structure_type {
            0 => {
                info.bios_vendor = smbios_string(bytes, offset, formatted_end, next_offset, 4)?;
                info.bios_version = smbios_string(bytes, offset, formatted_end, next_offset, 5)?;
                if formatted_length > 8 {
                    info.bios_release_date =
                        smbios_string(bytes, offset, formatted_end, next_offset, 8)?;
                }
            }
            1 if formatted_length >= 7 => {
                info.system_manufacturer =
                    smbios_string(bytes, offset, formatted_end, next_offset, 4)?;
                info.system_model = smbios_string(bytes, offset, formatted_end, next_offset, 5)?;
                info.system_version = smbios_string(bytes, offset, formatted_end, next_offset, 6)?;
            }
            2 if formatted_length >= 7 => {
                info.board_manufacturer =
                    smbios_string(bytes, offset, formatted_end, next_offset, 4)?;
                info.board_model = smbios_string(bytes, offset, formatted_end, next_offset, 5)?;
                info.board_version = smbios_string(bytes, offset, formatted_end, next_offset, 6)?;
            }
            127 => return Ok(info),
            _ => {}
        }
        offset = next_offset;
    }
    if found_structure {
        Ok(info)
    } else {
        Err(FirmwareError::InvalidSmbios)
    }
}

fn smbios_string<'a>(
    bytes: &'a [u8],
    structure_offset: usize,
    formatted_end: usize,
    strings_end: usize,
    index_offset: usize,
) -> Result<Option<&'a str>, FirmwareError> {
    let string_index = *bytes
        .get(structure_offset + index_offset)
        .filter(|_| structure_offset + index_offset < formatted_end)
        .ok_or(FirmwareError::InvalidSmbios)? as usize;
    if string_index == 0 {
        return Ok(None);
    }
    let mut cursor = formatted_end;
    let mut current_index = 1usize;
    while cursor < strings_end {
        let relative_end = bytes[cursor..strings_end]
            .iter()
            .position(|byte| *byte == 0)
            .ok_or(FirmwareError::InvalidSmbios)?;
        let end = cursor + relative_end;
        if current_index == string_index {
            let value = core::str::from_utf8(&bytes[cursor..end])
                .map_err(|_| FirmwareError::InvalidSmbiosString)?;
            if value.bytes().any(|byte| byte.is_ascii_control()) {
                return Err(FirmwareError::InvalidSmbiosString);
            }
            return Ok((!value.is_empty()).then_some(value));
        }
        cursor = end + 1;
        current_index += 1;
    }
    Err(FirmwareError::InvalidSmbiosString)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareKind {
    SystemBios,
    Board,
    EmbeddedController,
    IntelManagementEngine,
    AmdPlatformSecurityProcessor,
    Ssd,
    Nvme,
    Network,
    Wifi,
    Bluetooth,
    Graphics,
    Peripheral,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FirmwareUpdateMethod {
    Unsupported,
    UefiCapsule,
    VendorDocumented,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryCapability {
    NoneKnown,
    ManufacturerProcedure,
    DualBank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirmwareDevice {
    pub resource_id: [u8; 16],
    pub kind: FirmwareKind,
    pub current_version: FirmwareVersion,
    pub lowest_supported_version: FirmwareVersion,
    pub hardware_revision: Option<u32>,
    pub update_method: FirmwareUpdateMethod,
    pub recovery: RecoveryCapability,
    pub last_attempt_version: Option<u32>,
    pub last_attempt_status: Option<u32>,
}

pub struct FirmwareInventory<const DEVICES: usize> {
    devices: [Option<FirmwareDevice>; DEVICES],
    len: usize,
}

impl<const DEVICES: usize> FirmwareInventory<DEVICES> {
    pub const fn new() -> Self {
        Self {
            devices: [None; DEVICES],
            len: 0,
        }
    }

    pub fn add_esrt<const ESRT_ENTRIES: usize>(
        &mut self,
        table: &EsrtTable<ESRT_ENTRIES>,
    ) -> Result<(), FirmwareError> {
        for entry in table.entries() {
            let kind = match entry.resource_type {
                FirmwareResourceType::SystemFirmware => FirmwareKind::SystemBios,
                FirmwareResourceType::DeviceFirmware => FirmwareKind::Peripheral,
                FirmwareResourceType::UefiDriver => FirmwareKind::Peripheral,
                FirmwareResourceType::Unknown(_) => continue,
            };
            let method = if entry.capsule_flags & CAPSULE_FLAGS_PERSIST_ACROSS_RESET != 0 {
                FirmwareUpdateMethod::UefiCapsule
            } else {
                FirmwareUpdateMethod::Unsupported
            };
            self.insert(FirmwareDevice {
                resource_id: entry.resource_id,
                kind,
                current_version: entry.firmware_version,
                lowest_supported_version: entry.lowest_supported_version,
                hardware_revision: None,
                update_method: method,
                recovery: RecoveryCapability::NoneKnown,
                last_attempt_version: Some(entry.last_attempt_version),
                last_attempt_status: Some(entry.last_attempt_status),
            })?;
        }
        Ok(())
    }

    pub(crate) fn insert(&mut self, device: FirmwareDevice) -> Result<(), FirmwareError> {
        if self.find(device.resource_id).is_some() {
            return Err(FirmwareError::InvalidInput);
        }
        if self.len == DEVICES {
            return Err(FirmwareError::CapacityReached);
        }
        self.devices[self.len] = Some(device);
        self.len += 1;
        Ok(())
    }

    pub fn find(&self, resource_id: [u8; 16]) -> Option<FirmwareDevice> {
        self.devices[..self.len]
            .iter()
            .flatten()
            .find(|device| device.resource_id == resource_id)
            .copied()
    }

    pub fn devices(&self) -> impl Iterator<Item = FirmwareDevice> + '_ {
        self.devices[..self.len].iter().flatten().copied()
    }
}

impl<const DEVICES: usize> Default for FirmwareInventory<DEVICES> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FirmwareImportance {
    Optional,
    Recommended,
    Critical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirmwareManifest {
    pub resource_id: [u8; 16],
    pub hardware_revision: u32,
    pub current_version: FirmwareVersion,
    pub target_version: FirmwareVersion,
    pub minimum_supported_version: FirmwareVersion,
    pub method: FirmwareUpdateMethod,
    pub importance: FirmwareImportance,
    pub minimum_battery_percent: u8,
    pub payload_len: u64,
    pub payload_sha256: [u8; 32],
    pub source_id: [u8; 16],
    pub key_id: [u8; 16],
    pub signature: [u8; 64],
}

impl FirmwareManifest {
    pub fn signed_metadata(&self) -> [u8; SIGNED_METADATA_BYTES] {
        let mut bytes = [0; SIGNED_METADATA_BYTES];
        let mut cursor = 0usize;
        append(&mut bytes, &mut cursor, b"NPFW");
        append(&mut bytes, &mut cursor, &[1]);
        append(&mut bytes, &mut cursor, &self.resource_id);
        append(
            &mut bytes,
            &mut cursor,
            &self.hardware_revision.to_le_bytes(),
        );
        append_version(&mut bytes, &mut cursor, self.current_version);
        append_version(&mut bytes, &mut cursor, self.target_version);
        append_version(&mut bytes, &mut cursor, self.minimum_supported_version);
        append(
            &mut bytes,
            &mut cursor,
            &[
                self.method as u8,
                self.importance as u8,
                self.minimum_battery_percent,
            ],
        );
        append(&mut bytes, &mut cursor, &self.payload_len.to_le_bytes());
        append(&mut bytes, &mut cursor, &self.payload_sha256);
        append(&mut bytes, &mut cursor, &self.source_id);
        append(&mut bytes, &mut cursor, &self.key_id);
        bytes
    }
}

fn append<const SIZE: usize>(output: &mut [u8; SIZE], cursor: &mut usize, input: &[u8]) {
    let end = *cursor + input.len();
    output[*cursor..end].copy_from_slice(input);
    *cursor = end;
}

fn append_version<const SIZE: usize>(
    output: &mut [u8; SIZE],
    cursor: &mut usize,
    version: FirmwareVersion,
) {
    append(output, cursor, &[version.part_count]);
    for part in version.parts {
        append(output, cursor, &part.to_le_bytes());
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareCompatibility {
    Compatible,
    UnknownHardwareRevision,
    RevisionMismatch,
    CurrentVersionMismatch,
    Downgrade,
    UnsupportedMethod,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareUpdateState {
    Available,
    Verified,
    Scheduled,
    RequiresReboot,
    Succeeded,
    Failed,
    RecoveryRequired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirmwareUpdateRecord {
    pub id: u64,
    pub manifest: FirmwareManifest,
    pub compatibility: FirmwareCompatibility,
    pub state: FirmwareUpdateState,
    pub workflow: UpdateWorkflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerConditions {
    pub laptop: bool,
    pub ac_power_connected: Option<bool>,
    pub battery_percent: Option<u8>,
    pub available_staging_bytes: u64,
}

pub struct FirmwareSafetyManager;

impl FirmwareSafetyManager {
    pub fn check(manifest: FirmwareManifest, power: PowerConditions) -> Result<(), FirmwareError> {
        if power.available_staging_bytes < manifest.payload_len {
            return Err(FirmwareError::InsufficientStagingSpace);
        }
        if power.battery_percent.is_some_and(|percent| percent > 100) {
            return Err(FirmwareError::InvalidInput);
        }
        match power.ac_power_connected {
            Some(true) => {}
            Some(false) => return Err(FirmwareError::InsufficientPower),
            None => return Err(FirmwareError::PowerStatusUnknown),
        }
        if power.laptop {
            let battery = power
                .battery_percent
                .ok_or(FirmwareError::PowerStatusUnknown)?;
            if battery < manifest.minimum_battery_percent {
                return Err(FirmwareError::InsufficientPower);
            }
        }
        Ok(())
    }
}

pub struct FirmwareInstallAuthorization {
    update_id: u64,
    nonce: u64,
}

pub trait FirmwareUpdateBackend {
    fn method(&self) -> FirmwareUpdateMethod;
    fn stage_and_schedule(
        &mut self,
        resource_id: [u8; 16],
        payload: &[u8],
    ) -> Result<(), FirmwareError>;
}

pub struct FirmwareUpdateManager<const DEVICES: usize, const UPDATES: usize, const KEYS: usize> {
    inventory: FirmwareInventory<DEVICES>,
    updates: [Option<FirmwareUpdateRecord>; UPDATES],
    update_count: usize,
    keys: [Option<SignatureKey>; KEYS],
    key_count: usize,
    next_id: u64,
    next_nonce: u64,
    pending_authorization: Option<(u64, u64)>,
}

impl<const DEVICES: usize, const UPDATES: usize, const KEYS: usize>
    FirmwareUpdateManager<DEVICES, UPDATES, KEYS>
{
    pub const fn new() -> Self {
        Self {
            inventory: FirmwareInventory::new(),
            updates: [None; UPDATES],
            update_count: 0,
            keys: [None; KEYS],
            key_count: 0,
            next_id: 1,
            next_nonce: 1,
            pending_authorization: None,
        }
    }

    pub fn inventory(&self) -> &FirmwareInventory<DEVICES> {
        &self.inventory
    }

    pub fn import_esrt<const ESRT_ENTRIES: usize>(
        &mut self,
        table: &EsrtTable<ESRT_ENTRIES>,
    ) -> Result<(), FirmwareError> {
        self.inventory.add_esrt(table)
    }

    pub fn trust_key(&mut self, key: SignatureKey) -> Result<(), FirmwareError> {
        if !key.active
            || self.keys[..self.key_count]
                .iter()
                .flatten()
                .any(|existing| existing.key_id == key.key_id)
        {
            return Err(FirmwareError::InvalidInput);
        }
        if self.key_count == KEYS {
            return Err(FirmwareError::CapacityReached);
        }
        self.keys[self.key_count] = Some(key);
        self.key_count += 1;
        Ok(())
    }

    pub fn discover(
        &mut self,
        manifest: FirmwareManifest,
    ) -> Result<FirmwareUpdateRecord, FirmwareError> {
        self.discover_with_workflow(manifest, UpdateWorkflow::Auto)
    }

    pub fn discover_with_workflow(
        &mut self,
        manifest: FirmwareManifest,
        workflow: UpdateWorkflow,
    ) -> Result<FirmwareUpdateRecord, FirmwareError> {
        if self.update_count == UPDATES {
            return Err(FirmwareError::CapacityReached);
        }
        if manifest.payload_len == 0 || manifest.minimum_battery_percent > 100 {
            return Err(FirmwareError::InvalidInput);
        }
        self.verify_manifest_signature(manifest)?;
        let device = self
            .inventory
            .find(manifest.resource_id)
            .ok_or(FirmwareError::DeviceNotFound)?;
        let compatibility = compatible(device, manifest);
        if self.updates[..self.update_count]
            .iter()
            .flatten()
            .any(|record| record.manifest == manifest)
        {
            return Err(FirmwareError::InvalidInput);
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or(FirmwareError::IdentifierExhausted)?;
        let record = FirmwareUpdateRecord {
            id,
            manifest,
            compatibility,
            state: FirmwareUpdateState::Available,
            workflow,
        };
        self.updates[self.update_count] = Some(record);
        self.update_count += 1;
        Ok(record)
    }

    pub fn verify_payload(&mut self, id: u64, payload: &[u8]) -> Result<(), FirmwareError> {
        let index = self.index(id).ok_or(FirmwareError::UpdateNotFound)?;
        let record = self.updates[index].ok_or(FirmwareError::UpdateNotFound)?;
        if record.compatibility != FirmwareCompatibility::Compatible {
            return Err(FirmwareError::IncompatibleDevice);
        }
        if payload.len() as u64 != record.manifest.payload_len {
            return Err(FirmwareError::PayloadLengthMismatch);
        }
        if sha256(payload) != record.manifest.payload_sha256 {
            return Err(FirmwareError::PayloadHashMismatch);
        }
        self.set_state(index, FirmwareUpdateState::Verified)?;
        Ok(())
    }

    /// Call only after an authenticated user has confirmed this exact update in the UI.
    pub fn authorize_install(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u64,
        explicitly_confirmed: bool,
        power: PowerConditions,
    ) -> Result<FirmwareInstallAuthorization, FirmwareError> {
        accounts.authorize(principal, Capability::ConfigureSystem)?;
        if !explicitly_confirmed {
            return Err(FirmwareError::ExplicitApprovalRequired);
        }
        let record = self
            .updates
            .get(self.index(id).ok_or(FirmwareError::UpdateNotFound)?)
            .and_then(|entry| *entry)
            .ok_or(FirmwareError::UpdateNotFound)?;
        if record.state != FirmwareUpdateState::Verified {
            return Err(FirmwareError::UpdateNotVerified);
        }
        if record.compatibility != FirmwareCompatibility::Compatible {
            return Err(FirmwareError::IncompatibleDevice);
        }
        FirmwareSafetyManager::check(record.manifest, power)?;
        let nonce = self.next_nonce;
        self.next_nonce = nonce
            .checked_add(1)
            .ok_or(FirmwareError::IdentifierExhausted)?;
        self.pending_authorization = Some((id, nonce));
        Ok(FirmwareInstallAuthorization {
            update_id: id,
            nonce,
        })
    }

    pub fn install(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        authorization: FirmwareInstallAuthorization,
        power: PowerConditions,
        payload: &[u8],
        backend: &mut impl FirmwareUpdateBackend,
    ) -> Result<(), FirmwareError> {
        accounts.authorize(principal, Capability::ConfigureSystem)?;
        if self.pending_authorization != Some((authorization.update_id, authorization.nonce)) {
            return Err(FirmwareError::InvalidAuthorization);
        }
        let index = self
            .index(authorization.update_id)
            .ok_or(FirmwareError::UpdateNotFound)?;
        let record = self.updates[index].ok_or(FirmwareError::UpdateNotFound)?;
        if record.state != FirmwareUpdateState::Verified {
            return Err(FirmwareError::UpdateNotVerified);
        }
        if record.compatibility != FirmwareCompatibility::Compatible {
            return Err(FirmwareError::IncompatibleDevice);
        }
        FirmwareSafetyManager::check(record.manifest, power)?;
        self.verify_manifest_signature(record.manifest)?;
        if payload.len() as u64 != record.manifest.payload_len {
            return Err(FirmwareError::PayloadLengthMismatch);
        }
        if sha256(payload) != record.manifest.payload_sha256 {
            return Err(FirmwareError::PayloadHashMismatch);
        }
        if backend.method() != record.manifest.method
            || record.manifest.method == FirmwareUpdateMethod::Unsupported
        {
            return Err(FirmwareError::UnsupportedUpdateMethod);
        }
        let device = self
            .inventory
            .find(record.manifest.resource_id)
            .ok_or(FirmwareError::DeviceNotFound)?;
        if compatible(device, record.manifest) != FirmwareCompatibility::Compatible {
            return Err(FirmwareError::IncompatibleDevice);
        }

        self.set_state(index, FirmwareUpdateState::Scheduled)?;
        if let Err(error) = backend.stage_and_schedule(record.manifest.resource_id, payload) {
            self.set_state(index, FirmwareUpdateState::Failed)?;
            self.pending_authorization = None;
            return Err(error);
        }
        self.set_state(index, FirmwareUpdateState::RequiresReboot)?;
        self.pending_authorization = None;
        Ok(())
    }

    pub fn record_result(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u64,
        succeeded: bool,
    ) -> Result<(), FirmwareError> {
        accounts.authorize(principal, Capability::ConfigureSystem)?;
        let index = self.index(id).ok_or(FirmwareError::UpdateNotFound)?;
        let record = self.updates[index]
            .as_mut()
            .ok_or(FirmwareError::UpdateNotFound)?;
        if record.state != FirmwareUpdateState::RequiresReboot {
            return Err(FirmwareError::InvalidInput);
        }
        record.state = if succeeded {
            FirmwareUpdateState::Succeeded
        } else {
            FirmwareUpdateState::RecoveryRequired
        };
        Ok(())
    }

    pub fn history(&self) -> impl Iterator<Item = FirmwareUpdateRecord> + '_ {
        self.updates[..self.update_count].iter().flatten().copied()
    }

    pub fn notify(
        notifications: &mut impl FirmwareNotificationSink,
        event: FirmwareNotification,
        recipient: Option<crate::security::AccountId>,
        timestamp_ms: Option<u64>,
    ) -> Result<Option<NotificationId>, FirmwareError> {
        notifications.notify_firmware(event, recipient, timestamp_ms)
    }

    fn verify_manifest_signature(&self, manifest: FirmwareManifest) -> Result<(), FirmwareError> {
        let key = self.keys[..self.key_count]
            .iter()
            .flatten()
            .find(|key| key.active && key.key_id == manifest.key_id)
            .ok_or(FirmwareError::UntrustedSource)?;
        let key = VerifyingKey::from_bytes(&key.public_key)
            .map_err(|_| FirmwareError::UntrustedSource)?;
        let signature = Signature::from_bytes(&manifest.signature);
        key.verify(&manifest.signed_metadata(), &signature)
            .map_err(|_| FirmwareError::InvalidSignature)
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.updates[..self.update_count]
            .iter()
            .position(|record| record.is_some_and(|record| record.id == id))
    }

    fn set_state(&mut self, index: usize, state: FirmwareUpdateState) -> Result<(), FirmwareError> {
        let record = self
            .updates
            .get_mut(index)
            .and_then(Option::as_mut)
            .ok_or(FirmwareError::UpdateNotFound)?;
        record.state = state;
        Ok(())
    }
}

impl<const DEVICES: usize, const UPDATES: usize, const KEYS: usize> Default
    for FirmwareUpdateManager<DEVICES, UPDATES, KEYS>
{
    fn default() -> Self {
        Self::new()
    }
}

fn compatible(device: FirmwareDevice, manifest: FirmwareManifest) -> FirmwareCompatibility {
    if device.current_version != manifest.current_version {
        return FirmwareCompatibility::CurrentVersionMismatch;
    }
    if manifest.target_version.compare(device.current_version) != Ordering::Greater {
        return FirmwareCompatibility::Downgrade;
    }
    if manifest
        .target_version
        .compare(device.lowest_supported_version)
        == Ordering::Less
        || manifest
            .target_version
            .compare(manifest.minimum_supported_version)
            == Ordering::Less
    {
        return FirmwareCompatibility::Downgrade;
    }
    let Some(hardware_revision) = device.hardware_revision else {
        return FirmwareCompatibility::UnknownHardwareRevision;
    };
    if hardware_revision != manifest.hardware_revision {
        return FirmwareCompatibility::RevisionMismatch;
    }
    if device.update_method != manifest.method
        || manifest.method == FirmwareUpdateMethod::Unsupported
    {
        return FirmwareCompatibility::UnsupportedMethod;
    }
    FirmwareCompatibility::Compatible
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareNotification {
    UpdateAvailable,
    CriticalUpdateAvailable,
    CompatibilityWarning,
    DownloadVerified,
    RebootRequired,
    UpdateSucceeded,
    UpdateFailed,
    RecoveryRequired,
}

pub trait FirmwareNotificationSink {
    fn notify_firmware(
        &mut self,
        event: FirmwareNotification,
        recipient: Option<crate::security::AccountId>,
        timestamp_ms: Option<u64>,
    ) -> Result<Option<NotificationId>, FirmwareError>;
}

impl<const LIMIT: usize, const USERS: usize> FirmwareNotificationSink
    for NotificationCenter<LIMIT, USERS>
{
    fn notify_firmware(
        &mut self,
        event: FirmwareNotification,
        recipient: Option<crate::security::AccountId>,
        timestamp_ms: Option<u64>,
    ) -> Result<Option<NotificationId>, FirmwareError> {
        let (priority, message) = match event {
            FirmwareNotification::UpdateAvailable => (
                NotificationPriority::Normal,
                "A compatible firmware update is available.",
            ),
            FirmwareNotification::CriticalUpdateAvailable => (
                NotificationPriority::Critical,
                "A critical firmware update is available.",
            ),
            FirmwareNotification::CompatibilityWarning => (
                NotificationPriority::High,
                "Firmware compatibility could not be confirmed.",
            ),
            FirmwareNotification::DownloadVerified => (
                NotificationPriority::Normal,
                "Firmware image signature and checksum verified.",
            ),
            FirmwareNotification::RebootRequired => (
                NotificationPriority::High,
                "A firmware update is staged and requires a reboot.",
            ),
            FirmwareNotification::UpdateSucceeded => (
                NotificationPriority::Normal,
                "Firmware update completed successfully.",
            ),
            FirmwareNotification::UpdateFailed => (
                NotificationPriority::High,
                "Firmware update failed. Review the recovery instructions.",
            ),
            FirmwareNotification::RecoveryRequired => (
                NotificationPriority::Critical,
                "Firmware recovery is required. Do not power off the device.",
            ),
        };
        self.notify(recipient, timestamp_ms, priority, "firmware", message)
            .map_err(FirmwareError::from)
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn firmware_versions_are_numeric_and_bounded() {
        assert_eq!(
            FirmwareVersion::parse("2.10.0")
                .unwrap()
                .compare(FirmwareVersion::parse("2.9.9").unwrap()),
            Ordering::Greater
        );
        assert_eq!(
            FirmwareVersion::parse("01.2"),
            Err(FirmwareError::InvalidVersion)
        );
        assert_eq!(
            FirmwareVersion::parse("1.2.3.4.5"),
            Err(FirmwareError::InvalidVersion)
        );
    }

    #[test]
    fn esrt_parser_checks_counts_lengths_and_capsule_capability() {
        let mut bytes = [0; ESRT_HEADER_BYTES + ESRT_ENTRY_BYTES];
        bytes[0..4].copy_from_slice(&1u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        bytes[8..16].copy_from_slice(&1u64.to_le_bytes());
        bytes[16..32].copy_from_slice(&[0x5a; 16]);
        bytes[32..36].copy_from_slice(&1u32.to_le_bytes());
        bytes[36..40].copy_from_slice(&7u32.to_le_bytes());
        bytes[40..44].copy_from_slice(&4u32.to_le_bytes());
        bytes[44..48].copy_from_slice(&CAPSULE_FLAGS_PERSIST_ACROSS_RESET.to_le_bytes());
        bytes[48..52].copy_from_slice(&6u32.to_le_bytes());
        bytes[52..56].copy_from_slice(&0u32.to_le_bytes());

        let table = EsrtTable::<2>::parse(&bytes).unwrap();
        let entry = table.entries().next().unwrap();
        assert_eq!(entry.resource_id, [0x5a; 16]);
        assert_eq!(entry.firmware_version, FirmwareVersion::from_esrt(7));
        let mut inventory = FirmwareInventory::<2>::new();
        inventory.add_esrt(&table).unwrap();
        assert_eq!(
            inventory.find([0x5a; 16]).unwrap().update_method,
            FirmwareUpdateMethod::UefiCapsule
        );
        assert_eq!(
            EsrtTable::<0>::parse(&bytes).err(),
            Some(FirmwareError::InvalidEsrt)
        );
    }

    #[test]
    fn smbios_parser_extracts_bios_board_and_system_names_without_serials() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 9, 0, 0, 1, 2, 0, 0, 3]);
        bytes.extend_from_slice(b"Vendor\0Version 1.2\0Release date\0\0");
        bytes.extend_from_slice(&[1, 7, 0, 0, 1, 2, 3]);
        bytes.extend_from_slice(b"System maker\0Model A\0Rev B\0\0");
        bytes.extend_from_slice(&[2, 7, 0, 0, 1, 2, 3]);
        bytes.extend_from_slice(b"Board maker\0Board A\0Board rev\0\0");
        bytes.extend_from_slice(&[127, 4, 0, 0, 0, 0]);

        let info = parse_smbios_table(&bytes).unwrap();
        assert_eq!(info.bios_vendor, Some("Vendor"));
        assert_eq!(info.bios_version, Some("Version 1.2"));
        assert_eq!(info.system_model, Some("Model A"));
        assert_eq!(info.board_version, Some("Board rev"));
    }

    fn signed_manifest(
        signing_key: &SigningKey,
        resource_id: [u8; 16],
        payload: &[u8],
    ) -> FirmwareManifest {
        let mut manifest = FirmwareManifest {
            resource_id,
            hardware_revision: 3,
            current_version: FirmwareVersion::parse("1.2").unwrap(),
            target_version: FirmwareVersion::parse("1.3").unwrap(),
            minimum_supported_version: FirmwareVersion::parse("1.0").unwrap(),
            method: FirmwareUpdateMethod::UefiCapsule,
            importance: FirmwareImportance::Critical,
            minimum_battery_percent: 40,
            payload_len: payload.len() as u64,
            payload_sha256: sha256(payload),
            source_id: [0x22; 16],
            key_id: [0x11; 16],
            signature: [0; 64],
        };
        manifest.signature = signing_key.sign(&manifest.signed_metadata()).to_bytes();
        manifest
    }

    #[test]
    fn signed_update_requires_exact_revision_and_never_accepts_corruption() {
        let signing_key = SigningKey::from_bytes(&[7; 32]);
        let public_key = signing_key.verifying_key().to_bytes();
        let mut manager = FirmwareUpdateManager::<2, 2, 1>::new();
        manager
            .trust_key(SignatureKey {
                key_id: [0x11; 16],
                public_key,
                active: true,
            })
            .unwrap();
        manager
            .inventory
            .insert(FirmwareDevice {
                resource_id: [0x33; 16],
                kind: FirmwareKind::SystemBios,
                current_version: FirmwareVersion::parse("1.2").unwrap(),
                lowest_supported_version: FirmwareVersion::parse("1.0").unwrap(),
                hardware_revision: Some(3),
                update_method: FirmwareUpdateMethod::UefiCapsule,
                recovery: RecoveryCapability::NoneKnown,
                last_attempt_version: None,
                last_attempt_status: None,
            })
            .unwrap();
        let payload = b"firmware-capsule";
        let manifest = signed_manifest(&signing_key, [0x33; 16], payload);
        let mut tampered_manifest = manifest;
        tampered_manifest.target_version = FirmwareVersion::parse("1.4").unwrap();
        assert_eq!(
            manager.discover(tampered_manifest),
            Err(FirmwareError::InvalidSignature)
        );
        let mut alternate_encoding = manifest;
        alternate_encoding.target_version = FirmwareVersion::parse("1.3.0").unwrap();
        assert_eq!(
            manager.discover(alternate_encoding),
            Err(FirmwareError::InvalidSignature)
        );
        let record = manager.discover(manifest).unwrap();
        assert_eq!(record.compatibility, FirmwareCompatibility::Compatible);
        assert_eq!(
            manager.verify_payload(record.id, b"tampered"),
            Err(FirmwareError::PayloadLengthMismatch)
        );
        assert_eq!(
            manager.verify_payload(record.id, b"firmware-capsulx"),
            Err(FirmwareError::PayloadHashMismatch)
        );
        manager.verify_payload(record.id, payload).unwrap();

        let mut incompatible_manager = FirmwareUpdateManager::<2, 2, 1>::new();
        incompatible_manager
            .trust_key(SignatureKey {
                key_id: [0x11; 16],
                public_key,
                active: true,
            })
            .unwrap();
        incompatible_manager
            .inventory
            .insert(FirmwareDevice {
                hardware_revision: None,
                ..manager.inventory().find([0x33; 16]).unwrap()
            })
            .unwrap();
        let update = incompatible_manager
            .discover(signed_manifest(&signing_key, [0x33; 16], payload))
            .unwrap();
        assert_eq!(
            update.compatibility,
            FirmwareCompatibility::UnknownHardwareRevision
        );
        assert_eq!(
            incompatible_manager.verify_payload(update.id, payload),
            Err(FirmwareError::IncompatibleDevice)
        );

        let mut revision_mismatch_manager = FirmwareUpdateManager::<2, 2, 1>::new();
        revision_mismatch_manager
            .trust_key(SignatureKey {
                key_id: [0x11; 16],
                public_key,
                active: true,
            })
            .unwrap();
        revision_mismatch_manager
            .inventory
            .insert(FirmwareDevice {
                hardware_revision: Some(4),
                ..manager.inventory().find([0x33; 16]).unwrap()
            })
            .unwrap();
        let update = revision_mismatch_manager.discover(manifest).unwrap();
        assert_eq!(
            update.compatibility,
            FirmwareCompatibility::RevisionMismatch
        );
    }

    #[test]
    fn safety_policy_requires_power_and_staging_capacity() {
        let signing_key = SigningKey::from_bytes(&[9; 32]);
        let manifest = signed_manifest(&signing_key, [1; 16], b"x");
        assert_eq!(
            FirmwareSafetyManager::check(
                manifest,
                PowerConditions {
                    laptop: true,
                    ac_power_connected: Some(false),
                    battery_percent: Some(100),
                    available_staging_bytes: 10,
                }
            ),
            Err(FirmwareError::InsufficientPower)
        );
        assert_eq!(
            FirmwareSafetyManager::check(
                manifest,
                PowerConditions {
                    laptop: false,
                    ac_power_connected: None,
                    battery_percent: None,
                    available_staging_bytes: 10,
                }
            ),
            Err(FirmwareError::PowerStatusUnknown)
        );
        assert_eq!(
            FirmwareSafetyManager::check(
                manifest,
                PowerConditions {
                    laptop: true,
                    ac_power_connected: Some(true),
                    battery_percent: Some(101),
                    available_staging_bytes: 10,
                }
            ),
            Err(FirmwareError::InvalidInput)
        );
        assert_eq!(
            FirmwareSafetyManager::check(
                manifest,
                PowerConditions {
                    laptop: false,
                    ac_power_connected: Some(true),
                    battery_percent: None,
                    available_staging_bytes: 0,
                }
            ),
            Err(FirmwareError::InsufficientStagingSpace)
        );
        assert_eq!(
            FirmwareSafetyManager::check(
                manifest,
                PowerConditions {
                    laptop: true,
                    ac_power_connected: Some(true),
                    battery_percent: Some(20),
                    available_staging_bytes: 10,
                }
            ),
            Err(FirmwareError::InsufficientPower)
        );
    }

    #[test]
    fn notification_text_does_not_include_private_device_data() {
        let mut notifications = NotificationCenter::<2, 0>::new();
        FirmwareUpdateManager::<0, 0, 0>::notify(
            &mut notifications,
            FirmwareNotification::CriticalUpdateAvailable,
            None,
            Some(1),
        )
        .unwrap();
        let notification = notifications
            .notifications_for(crate::security::AccountId::new(1).unwrap())
            .next();
        assert_eq!(
            notification.unwrap().message.as_str(),
            "A critical firmware update is available."
        );
    }
}
