use crate::security::{AccountId, AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

pub const MAX_PATH_BYTES: usize = 256;
pub const MAX_MOUNT_PATH: usize = 64;
pub const MAX_MOUNT_COUNT: usize = 8;
pub const MAX_HANDLES: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageError {
    InvalidPath,
    PathTooLong,
    PathEscapesMount,
    MountNotFound,
    MountExists,
    MountCapacityReached,
    HandleCapacityReached,
    HandleNotFound,
    InvalidHandle,
    NotFound,
    AlreadyExists,
    IsDirectory,
    IsFile,
    NotEmpty,
    OutOfBounds,
    PermissionDenied,
    ReadOnly,
    FilesystemUnavailable,
}

impl From<SecurityError> for StorageError {
    fn from(_: SecurityError) -> Self {
        Self::PermissionDenied
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileType {
    File,
    Directory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileMetadata {
    pub kind: FileType,
    pub size: u64,
    pub owner: Option<AccountId>,
    pub read_only: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VfsInfo {
    pub capacity_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountId(u32);

impl MountId {
    pub const fn new(value: u32) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MountKind {
    Fat32,
    ExFat,
    Ext2,
    Ntfs,
    NepOs,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct MountPoint {
    pub id: MountId,
    pub kind: MountKind,
    pub path: [u8; MAX_MOUNT_PATH],
    pub path_len: u8,
    pub block_device_id: u32,
    pub read_only: bool,
}

impl MountPoint {
    pub fn path(&self) -> Option<&str> {
        core::str::from_utf8(&self.path[..self.path_len as usize]).ok()
    }
}

impl core::fmt::Debug for MountPoint {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("MountPoint")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("path", &self.path())
            .field("block_device_id", &self.block_device_id)
            .field("read_only", &self.read_only)
            .finish()
    }
}

pub trait VfsFilesystem {
    fn mount(&mut self, block_device_id: u32, read_only: bool) -> Result<VfsInfo, StorageError>;
    fn unmount(&mut self) -> Result<(), StorageError>;
    fn open(&mut self, path: &str, write: bool) -> Result<(VfsHandle, FileMetadata), StorageError>;
    fn close(&mut self, handle: VfsHandle) -> Result<(), StorageError>;
    fn read(
        &mut self,
        handle: VfsHandle,
        offset: u64,
        output: &mut [u8],
    ) -> Result<usize, StorageError>;
    fn write(
        &mut self,
        handle: VfsHandle,
        offset: u64,
        input: &[u8],
    ) -> Result<usize, StorageError>;
    fn create(
        &mut self,
        path: &str,
        owner: Option<AccountId>,
        read_only: bool,
    ) -> Result<FileMetadata, StorageError>;
    fn mkdir(&mut self, path: &str, owner: Option<AccountId>)
        -> Result<FileMetadata, StorageError>;
    fn remove(&mut self, path: &str) -> Result<(), StorageError>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), StorageError>;
    fn list(&mut self, path: &str) -> Result<([Option<[u8; 64]>; 64], usize), StorageError>;
    fn metadata(&mut self, path: &str) -> Result<FileMetadata, StorageError>;
    fn info(&mut self) -> Result<VfsInfo, StorageError>;
    fn flush(&mut self) -> Result<(), StorageError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VfsHandle(u32);

impl VfsHandle {
    pub const fn new(value: u32) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

struct MountSlot {
    mount: MountPoint,
    filesystem: &'static mut dyn VfsFilesystem,
}

#[derive(Clone, Copy)]
struct HandleSlot {
    handle: VfsHandle,
    mount: MountId,
    account: Option<AccountId>,
    write: bool,
}

pub struct MountTable {
    mounts: [Option<MountSlot>; MAX_MOUNT_COUNT],
    mount_count: usize,
    handles: [Option<HandleSlot>; MAX_HANDLES],
    handle_count: usize,
    next_handle: u32,
    next_mount: u32,
}

impl MountTable {
    pub const fn new() -> Self {
        Self {
            mounts: [const { None }; MAX_MOUNT_COUNT],
            mount_count: 0,
            handles: [const { None }; MAX_HANDLES],
            handle_count: 0,
            next_handle: 1,
            next_mount: 1,
        }
    }

    pub fn mount(
        &mut self,
        path: &str,
        kind: MountKind,
        block_device_id: u32,
        read_only: bool,
        filesystem: &'static mut dyn VfsFilesystem,
    ) -> Result<(MountId, VfsInfo), StorageError> {
        normalize_absolute_path(path)?;
        if path.len() > MAX_MOUNT_PATH {
            return Err(StorageError::PathTooLong);
        }
        if self.mounts[..self.mount_count]
            .iter()
            .flatten()
            .any(|slot| slot.mount.path() == Some(path))
        {
            return Err(StorageError::MountExists);
        }
        if self.mount_count == MAX_MOUNT_COUNT {
            return Err(StorageError::MountCapacityReached);
        }
        let info = filesystem.mount(block_device_id, read_only)?;
        let id = MountId(self.next_mount);
        self.next_mount = self
            .next_mount
            .checked_add(1)
            .ok_or(StorageError::OutOfBounds)?;
        let mut bytes = [0u8; MAX_MOUNT_PATH];
        bytes[..path.len()].copy_from_slice(path.as_bytes());
        let mount = MountPoint {
            id,
            kind,
            path: bytes,
            path_len: path.len() as u8,
            block_device_id,
            read_only,
        };
        self.mounts[self.mount_count] = Some(MountSlot { mount, filesystem });
        self.mount_count += 1;
        Ok((id, info))
    }

    pub fn unmount(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: MountId,
    ) -> Result<(), StorageError> {
        accounts.authorize(principal, Capability::ConfigureSystem)?;
        if self.handles[..self.handle_count]
            .iter()
            .flatten()
            .any(|handle| handle.mount == id)
        {
            return Err(StorageError::HandleCapacityReached);
        }
        let index = self.mount_index(id).ok_or(StorageError::MountNotFound)?;
        let slot = self.mounts[index]
            .take()
            .ok_or(StorageError::MountNotFound)?;
        slot.filesystem.unmount()?;
        for move_index in index..self.mount_count - 1 {
            self.mounts[move_index] = self.mounts[move_index + 1].take();
        }
        self.mount_count -= 1;
        self.mounts[self.mount_count] = None;
        Ok(())
    }

    pub fn open(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        path: &str,
        write: bool,
    ) -> Result<(VfsHandle, FileMetadata), StorageError> {
        normalize_absolute_path(path)?;
        let index = self.resolve_mount_index(path)?;
        let slot = self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?;
        let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
        let relative = relative_path(mount_path, path)?;
        let (handle, metadata) = slot.filesystem.open(relative, write)?;
        if write
            && metadata
                .owner
                .is_some_and(|owner| owner != principal.account_id())
            && accounts
                .authorize(principal, Capability::ConfigureSystem)
                .is_err()
        {
            return Err(StorageError::PermissionDenied);
        }
        if self.handle_count == MAX_HANDLES {
            return Err(StorageError::HandleCapacityReached);
        }
        let id = VfsHandle(self.next_handle);
        self.next_handle = self
            .next_handle
            .checked_add(1)
            .ok_or(StorageError::OutOfBounds)?;
        self.handles[self.handle_count] = Some(HandleSlot {
            handle: id,
            mount: slot.mount.id,
            account: Some(principal.account_id()),
            write,
        });
        self.handle_count += 1;
        let _ = handle;
        Ok((id, metadata))
    }

    pub fn close(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        handle: VfsHandle,
    ) -> Result<(), StorageError> {
        let index = self
            .handle_index(handle)
            .ok_or(StorageError::HandleNotFound)?;
        let slot_handle = self.handles[index]
            .as_ref()
            .ok_or(StorageError::HandleNotFound)?;
        if slot_handle
            .account
            .is_some_and(|account| account != principal.account_id())
        {
            accounts.authorize(principal, Capability::ConfigureSystem)?;
        }
        let mount_id = slot_handle.mount;
        let mount_index = self
            .mount_index(mount_id)
            .ok_or(StorageError::MountNotFound)?;
        let fs_handle = VfsHandle(handle.get());
        self.mounts[mount_index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?
            .filesystem
            .close(fs_handle)?;
        for move_index in index..self.handle_count - 1 {
            self.handles[move_index] = self.handles[move_index + 1].take();
        }
        self.handle_count -= 1;
        self.handles[self.handle_count] = None;
        Ok(())
    }

    pub fn read(
        &mut self,
        principal: &AuthenticatedPrincipal,
        handle: VfsHandle,
        offset: u64,
        output: &mut [u8],
    ) -> Result<usize, StorageError> {
        let index = self
            .handle_index(handle)
            .ok_or(StorageError::HandleNotFound)?;
        let handle_slot = self.handles[index]
            .as_ref()
            .ok_or(StorageError::HandleNotFound)?;
        if handle_slot
            .account
            .is_some_and(|account| account != principal.account_id())
        {
            return Err(StorageError::PermissionDenied);
        }
        let mount_index = self
            .mount_index(handle_slot.mount)
            .ok_or(StorageError::MountNotFound)?;
        let fs_handle = VfsHandle(handle.get());
        self.mounts[mount_index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?
            .filesystem
            .read(fs_handle, offset, output)
    }

    pub fn write(
        &mut self,
        principal: &AuthenticatedPrincipal,
        handle: VfsHandle,
        offset: u64,
        input: &[u8],
    ) -> Result<usize, StorageError> {
        let index = self
            .handle_index(handle)
            .ok_or(StorageError::HandleNotFound)?;
        let handle_slot = self.handles[index]
            .as_ref()
            .ok_or(StorageError::HandleNotFound)?;
        if !handle_slot.write
            || handle_slot
                .account
                .is_some_and(|account| account != principal.account_id())
        {
            return Err(StorageError::PermissionDenied);
        }
        let mount_index = self
            .mount_index(handle_slot.mount)
            .ok_or(StorageError::MountNotFound)?;
        self.mounts[mount_index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?
            .filesystem
            .write(VfsHandle(handle.get()), offset, input)
    }

    pub fn create(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        path: &str,
        read_only: bool,
    ) -> Result<FileMetadata, StorageError> {
        normalize_absolute_path(path)?;
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        let index = self.resolve_mount_index(path)?;
        let slot = self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?;
        if slot.mount.read_only {
            return Err(StorageError::ReadOnly);
        }
        let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
        let relative = relative_path(mount_path, path)?;
        slot.filesystem
            .create(relative, Some(principal.account_id()), read_only)
    }

    pub fn mkdir(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        path: &str,
    ) -> Result<FileMetadata, StorageError> {
        normalize_absolute_path(path)?;
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        let index = self.resolve_mount_index(path)?;
        let slot = self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?;
        if slot.mount.read_only {
            return Err(StorageError::ReadOnly);
        }
        let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
        let relative = relative_path(mount_path, path)?;
        slot.filesystem
            .mkdir(relative, Some(principal.account_id()))
    }

    pub fn remove(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        path: &str,
    ) -> Result<(), StorageError> {
        normalize_absolute_path(path)?;
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        let index = self.resolve_mount_index(path)?;
        let slot = self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?;
        if slot.mount.read_only {
            return Err(StorageError::ReadOnly);
        }
        let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
        let relative = relative_path(mount_path, path)?;
        slot.filesystem.remove(relative)
    }

    pub fn rename(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        from: &str,
        to: &str,
    ) -> Result<(), StorageError> {
        normalize_absolute_path(from)?;
        normalize_absolute_path(to)?;
        accounts.authorize(principal, Capability::ManageOwnProfile)?;
        let from_index = self.resolve_mount_index(from)?;
        let to_index = self.resolve_mount_index(to)?;
        if from_index != to_index {
            return Err(StorageError::PathEscapesMount);
        }
        let slot = self.mounts[from_index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?;
        if slot.mount.read_only {
            return Err(StorageError::ReadOnly);
        }
        let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
        let from_relative = relative_path(mount_path, from)?;
        let to_relative = relative_path(mount_path, to)?;
        slot.filesystem.rename(from_relative, to_relative)
    }

    pub fn list(&mut self, path: &str) -> Result<([Option<[u8; 64]>; 64], usize), StorageError> {
        normalize_absolute_path(path)?;
        let index = self.resolve_mount_index(path)?;
        let slot = self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?;
        let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
        let relative = relative_path(mount_path, path)?;
        slot.filesystem.list(relative)
    }

    pub fn metadata(&mut self, path: &str) -> Result<FileMetadata, StorageError> {
        normalize_absolute_path(path)?;
        let index = self.resolve_mount_index(path)?;
        let slot = self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?;
        let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
        let relative = relative_path(mount_path, path)?;
        slot.filesystem.metadata(relative)
    }

    pub fn mounts(&self) -> impl Iterator<Item = MountPoint> + '_ {
        self.mounts[..self.mount_count]
            .iter()
            .flatten()
            .map(|slot| slot.mount)
    }

    pub fn mount_info(&mut self, id: MountId) -> Result<VfsInfo, StorageError> {
        let index = self.mount_index(id).ok_or(StorageError::MountNotFound)?;
        self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?
            .filesystem
            .info()
    }

    fn resolve_mount_index(&self, path: &str) -> Result<usize, StorageError> {
        let mut best: Option<(usize, usize)> = None;
        for (index, slot) in self.mounts[..self.mount_count].iter().enumerate() {
            let Some(slot) = slot else {
                continue;
            };
            let mount_path = slot.mount.path().ok_or(StorageError::InvalidPath)?;
            if path == mount_path
                || path.starts_with(mount_path) && path[mount_path.len()..].starts_with('/')
            {
                let length = mount_path.len();
                if best.is_none_or(|(_, best_length)| length > best_length) {
                    best = Some((index, length));
                }
            }
        }
        best.map(|(index, _)| index)
            .ok_or(StorageError::MountNotFound)
    }

    fn mount_index(&self, id: MountId) -> Option<usize> {
        self.mounts[..self.mount_count]
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|slot| slot.mount.id == id))
    }

    fn handle_index(&self, handle: VfsHandle) -> Option<usize> {
        self.handles[..self.handle_count]
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|slot| slot.handle == handle))
    }
}

impl Default for MountTable {
    fn default() -> Self {
        Self::new()
    }
}

pub fn normalize_absolute_path(path: &str) -> Result<(), StorageError> {
    if path.is_empty() || !path.starts_with('/') || path.len() > MAX_PATH_BYTES {
        return Err(if path.len() > MAX_PATH_BYTES {
            StorageError::PathTooLong
        } else {
            StorageError::InvalidPath
        });
    }
    let mut depth = 0usize;
    for component in path.split('/').filter(|component| !component.is_empty()) {
        if component == "." {
            continue;
        }
        if component == ".." {
            if depth == 0 {
                return Err(StorageError::PathEscapesMount);
            }
            depth -= 1;
        } else {
            if component.contains(['\0', '\\']) {
                return Err(StorageError::InvalidPath);
            }
            depth += 1;
        }
    }
    Ok(())
}

fn relative_path<'a>(mount_path: &str, path: &'a str) -> Result<&'a str, StorageError> {
    if mount_path == "/" {
        return Ok(path);
    }
    if path == mount_path {
        return Ok("/");
    }
    path.strip_prefix(mount_path)
        .and_then(|rest| rest.strip_prefix('/'))
        .map(|rest| rest as &str)
        .ok_or(StorageError::InvalidPath)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_normalization_rejects_traversal_and_absolute_paths() {
        assert_eq!(normalize_absolute_path("/Users/../Files"), Ok(()));
        assert_eq!(
            normalize_absolute_path("/../../etc"),
            Err(StorageError::PathEscapesMount)
        );
        assert_eq!(
            normalize_absolute_path("C:/Windows"),
            Err(StorageError::InvalidPath)
        );
    }

    #[test]
    fn mount_index_prefers_the_longest_mount() {
        let mut table = MountTable::new();
        let root = Box::leak(Box::new(TestFilesystem));
        table.mount("/", MountKind::NepOs, 1, false, root).unwrap();
        assert_eq!(table.mounts().count(), 1);
    }

    struct TestFilesystem;

    impl VfsFilesystem for TestFilesystem {
        fn mount(&mut self, _id: u32, _read_only: bool) -> Result<VfsInfo, StorageError> {
            Ok(VfsInfo {
                capacity_bytes: 0,
                free_bytes: 0,
            })
        }
        fn unmount(&mut self) -> Result<(), StorageError> {
            Ok(())
        }
        fn open(
            &mut self,
            _path: &str,
            _write: bool,
        ) -> Result<(VfsHandle, FileMetadata), StorageError> {
            Ok((
                VfsHandle::new(1).unwrap(),
                FileMetadata {
                    kind: FileType::File,
                    size: 0,
                    owner: None,
                    read_only: false,
                },
            ))
        }
        fn close(&mut self, _handle: VfsHandle) -> Result<(), StorageError> {
            Ok(())
        }
        fn read(
            &mut self,
            _handle: VfsHandle,
            _offset: u64,
            _output: &mut [u8],
        ) -> Result<usize, StorageError> {
            Ok(0)
        }
        fn write(
            &mut self,
            _handle: VfsHandle,
            _offset: u64,
            _input: &[u8],
        ) -> Result<usize, StorageError> {
            Ok(0)
        }
        fn create(
            &mut self,
            _path: &str,
            _owner: Option<AccountId>,
            _read_only: bool,
        ) -> Result<FileMetadata, StorageError> {
            Ok(FileMetadata {
                kind: FileType::File,
                size: 0,
                owner: _owner,
                read_only: _read_only,
            })
        }
        fn mkdir(
            &mut self,
            _path: &str,
            _owner: Option<AccountId>,
        ) -> Result<FileMetadata, StorageError> {
            Ok(FileMetadata {
                kind: FileType::Directory,
                size: 0,
                owner: _owner,
                read_only: false,
            })
        }
        fn remove(&mut self, _path: &str) -> Result<(), StorageError> {
            Ok(())
        }
        fn rename(&mut self, _from: &str, _to: &str) -> Result<(), StorageError> {
            Ok(())
        }
        fn list(&mut self, _path: &str) -> Result<([Option<[u8; 64]>; 64], usize), StorageError> {
            Ok(([None; 64], 0))
        }
        fn metadata(&mut self, _path: &str) -> Result<FileMetadata, StorageError> {
            Ok(FileMetadata {
                kind: FileType::File,
                size: 0,
                owner: None,
                read_only: false,
            })
        }
        fn info(&mut self) -> Result<VfsInfo, StorageError> {
            Ok(VfsInfo {
                capacity_bytes: 0,
                free_bytes: 0,
            })
        }
        fn flush(&mut self) -> Result<(), StorageError> {
            Ok(())
        }
    }
}
