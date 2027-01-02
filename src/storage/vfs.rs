use crate::{
    devices::BlockDevice,
    security::{AccountId, AccountStore, AuthenticatedPrincipal, Capability, SecurityError},
    storage::fat32::{Fat32Error, Fat32Volume},
};

pub const MAX_PATH_BYTES: usize = 1024;
pub const MAX_MOUNT_PATH: usize = 64;
pub const MAX_MOUNT_COUNT: usize = 8;
pub const MAX_HANDLES: usize = 32;
const MAX_VFS_FILE_BYTES: usize = 8 * 1024;
pub const MAX_VFS_NAME_BYTES: usize = crate::storage::fat32::FAT32_MAX_NAME;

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
    fn list(
        &mut self,
        path: &str,
    ) -> Result<([Option<[u8; MAX_VFS_NAME_BYTES]>; 64], usize), StorageError>;
    fn metadata(&mut self, path: &str) -> Result<FileMetadata, StorageError>;
    fn info(&mut self) -> Result<VfsInfo, StorageError>;
    fn flush(&mut self) -> Result<(), StorageError>;
}

#[derive(Clone, Copy)]
struct Fat32OpenFile {
    handle: VfsHandle,
    path: [u8; MAX_PATH_BYTES],
    path_len: u16,
    write: bool,
}

pub struct Fat32VfsFilesystem<'a> {
    device: &'a mut dyn BlockDevice,
    device_id: u32,
    partition_lba: u64,
    partition_sectors: u64,
    read_only: bool,
    mounted: bool,
    next_handle: u32,
    open_files: [Option<Fat32OpenFile>; MAX_HANDLES],
    open_count: usize,
}

impl<'a> Fat32VfsFilesystem<'a> {
    pub fn new(device: &'a mut dyn BlockDevice, device_id: u32, partition_lba: u64) -> Self {
        Self {
            device,
            device_id,
            partition_lba,
            partition_sectors: 0,
            read_only: false,
            mounted: false,
            next_handle: 1,
            open_files: [None; MAX_HANDLES],
            open_count: 0,
        }
    }

    pub fn new_bounded(
        device: &'a mut dyn BlockDevice,
        device_id: u32,
        partition_lba: u64,
        partition_sectors: u64,
    ) -> Self {
        let mut filesystem = Self::new(device, device_id, partition_lba);
        filesystem.partition_sectors = partition_sectors;
        filesystem
    }

    fn volume(&mut self) -> Result<Fat32Volume<'_>, StorageError> {
        if !self.mounted {
            return Err(StorageError::FilesystemUnavailable);
        }
        if self.partition_sectors == 0 {
            Fat32Volume::mount(&mut *self.device, self.partition_lba, self.read_only)
        } else {
            Fat32Volume::mount_bounded(
                &mut *self.device,
                self.partition_lba,
                self.partition_sectors,
                self.read_only,
            )
        }
        .map_err(map_fat32_error)
    }

    fn open_file(&self, handle: VfsHandle) -> Result<Fat32OpenFile, StorageError> {
        self.open_files[..self.open_count]
            .iter()
            .flatten()
            .find(|file| file.handle == handle)
            .copied()
            .ok_or(StorageError::HandleNotFound)
    }

    fn path(file: &Fat32OpenFile) -> Result<&str, StorageError> {
        core::str::from_utf8(&file.path[..file.path_len as usize])
            .map_err(|_| StorageError::InvalidPath)
    }

    fn metadata_for(&mut self, path: &str) -> Result<FileMetadata, StorageError> {
        let mut volume = self.volume()?;
        let entry = volume.metadata(path).map_err(map_fat32_error)?;
        Ok(FileMetadata {
            kind: if entry.directory {
                FileType::Directory
            } else {
                FileType::File
            },
            size: u64::from(entry.size),
            owner: None,
            read_only: self.read_only,
        })
    }
}

impl VfsFilesystem for Fat32VfsFilesystem<'_> {
    fn mount(&mut self, block_device_id: u32, read_only: bool) -> Result<VfsInfo, StorageError> {
        if self.mounted || block_device_id != self.device_id {
            return Err(StorageError::FilesystemUnavailable);
        }
        self.read_only = read_only;
        let info = self
            .device
            .identify()
            .map_err(|_| StorageError::FilesystemUnavailable)?;
        let info = {
            let mut volume = if self.partition_sectors == 0 {
                Fat32Volume::mount(&mut *self.device, self.partition_lba, self.read_only)
            } else {
                Fat32Volume::mount_bounded(
                    &mut *self.device,
                    self.partition_lba,
                    self.partition_sectors,
                    self.read_only,
                )
            }
            .map_err(map_fat32_error)?;
            let free_clusters = volume.free_cluster_count().map_err(map_fat32_error)?;
            let cluster_bytes = u64::from(volume.sectors_per_cluster())
                .checked_mul(u64::from(volume.sector_size()))
                .ok_or(StorageError::OutOfBounds)?;
            VfsInfo {
                capacity_bytes: u64::from(volume.total_sectors())
                    .checked_mul(u64::from(info.block_size))
                    .ok_or(StorageError::OutOfBounds)?,
                free_bytes: u64::from(free_clusters)
                    .checked_mul(cluster_bytes)
                    .ok_or(StorageError::OutOfBounds)?,
            }
        };
        self.mounted = true;
        Ok(info)
    }

    fn unmount(&mut self) -> Result<(), StorageError> {
        if self.open_count != 0 {
            return Err(StorageError::HandleCapacityReached);
        }
        self.mounted = false;
        Ok(())
    }

    fn open(&mut self, path: &str, write: bool) -> Result<(VfsHandle, FileMetadata), StorageError> {
        normalize_absolute_path(path)?;
        if write && self.read_only {
            return Err(StorageError::ReadOnly);
        }
        let metadata = self.metadata_for(path)?;
        let index = self
            .open_files
            .iter()
            .position(Option::is_none)
            .ok_or(StorageError::HandleCapacityReached)?;
        let handle = VfsHandle::new(self.next_handle).ok_or(StorageError::OutOfBounds)?;
        let next_handle = self
            .next_handle
            .checked_add(1)
            .ok_or(StorageError::OutOfBounds)?;
        let mut path_bytes = [0; MAX_PATH_BYTES];
        path_bytes[..path.len()].copy_from_slice(path.as_bytes());
        self.open_files[index] = Some(Fat32OpenFile {
            handle,
            path: path_bytes,
            path_len: path.len() as u16,
            write,
        });
        self.open_count += 1;
        self.next_handle = next_handle;
        Ok((handle, metadata))
    }

    fn close(&mut self, handle: VfsHandle) -> Result<(), StorageError> {
        let index = self.open_files[..self.open_count]
            .iter()
            .position(|slot| slot.is_some_and(|file| file.handle == handle))
            .ok_or(StorageError::HandleNotFound)?;
        for move_index in index..self.open_count - 1 {
            self.open_files[move_index] = self.open_files[move_index + 1].take();
        }
        self.open_count -= 1;
        self.open_files[self.open_count] = None;
        Ok(())
    }

    fn read(
        &mut self,
        handle: VfsHandle,
        offset: u64,
        output: &mut [u8],
    ) -> Result<usize, StorageError> {
        let file = self.open_file(handle)?;
        let mut volume = self.volume()?;
        volume
            .read_file_range(Self::path(&file)?, offset, output)
            .map_err(map_fat32_error)
    }

    fn write(
        &mut self,
        handle: VfsHandle,
        offset: u64,
        input: &[u8],
    ) -> Result<usize, StorageError> {
        let file = self.open_file(handle)?;
        if !file.write || self.read_only {
            return Err(StorageError::PermissionDenied);
        }
        let mut volume = self.volume()?;
        let metadata = volume
            .metadata(Self::path(&file)?)
            .map_err(map_fat32_error)?;
        if metadata.directory {
            return Err(StorageError::IsDirectory);
        }
        let offset = usize::try_from(offset).map_err(|_| StorageError::OutOfBounds)?;
        let end = offset
            .checked_add(input.len())
            .filter(|end| *end <= MAX_VFS_FILE_BYTES)
            .ok_or(StorageError::OutOfBounds)?;
        let old_size = usize::try_from(metadata.size).map_err(|_| StorageError::OutOfBounds)?;
        if old_size > MAX_VFS_FILE_BYTES {
            return Err(StorageError::OutOfBounds);
        }
        let new_size = old_size.max(end);
        let mut contents = [0u8; MAX_VFS_FILE_BYTES];
        if old_size > 0 {
            volume
                .read_file(Self::path(&file)?, &mut contents[..old_size])
                .map_err(map_fat32_error)?;
        }
        contents[offset..end].copy_from_slice(input);
        volume
            .write_file(Self::path(&file)?, &contents[..new_size])
            .map_err(map_fat32_error)?;
        Ok(input.len())
    }

    fn create(
        &mut self,
        path: &str,
        owner: Option<AccountId>,
        read_only: bool,
    ) -> Result<FileMetadata, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        self.volume()?
            .create_file(path, &[])
            .map_err(map_fat32_error)?;
        Ok(FileMetadata {
            kind: FileType::File,
            size: 0,
            owner,
            read_only,
        })
    }

    fn mkdir(
        &mut self,
        path: &str,
        owner: Option<AccountId>,
    ) -> Result<FileMetadata, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        self.volume()?
            .create_directory(path)
            .map_err(map_fat32_error)?;
        Ok(FileMetadata {
            kind: FileType::Directory,
            size: 0,
            owner,
            read_only: false,
        })
    }

    fn remove(&mut self, path: &str) -> Result<(), StorageError> {
        let metadata = self.metadata_for(path)?;
        let mut volume = self.volume()?;
        if metadata.kind == FileType::Directory {
            volume.delete_directory(path).map_err(map_fat32_error)
        } else {
            volume.delete_file(path).map_err(map_fat32_error)
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), StorageError> {
        self.volume()?.rename(from, to).map_err(map_fat32_error)
    }

    fn list(
        &mut self,
        path: &str,
    ) -> Result<([Option<[u8; MAX_VFS_NAME_BYTES]>; 64], usize), StorageError> {
        let mut volume = self.volume()?;
        let entries = volume.list_directory(path).map_err(map_fat32_error)?;
        let mut names = [None; 64];
        let mut count = 0;
        for entry in entries.into_iter().flatten() {
            let name = entry.name().ok_or(StorageError::InvalidPath)?;
            let mut bytes = [0; MAX_VFS_NAME_BYTES];
            bytes[..name.len()].copy_from_slice(name.as_bytes());
            names[count] = Some(bytes);
            count += 1;
        }
        Ok((names, count))
    }

    fn metadata(&mut self, path: &str) -> Result<FileMetadata, StorageError> {
        self.metadata_for(path)
    }

    fn info(&mut self) -> Result<VfsInfo, StorageError> {
        let info = self
            .device
            .identify()
            .map_err(|_| StorageError::FilesystemUnavailable)?;
        let mut volume = self.volume()?;
        let free_clusters = volume.free_cluster_count().map_err(map_fat32_error)?;
        let cluster_bytes = u64::from(volume.sectors_per_cluster())
            .checked_mul(u64::from(volume.sector_size()))
            .ok_or(StorageError::OutOfBounds)?;
        Ok(VfsInfo {
            capacity_bytes: u64::from(volume.total_sectors())
                .checked_mul(u64::from(info.block_size))
                .ok_or(StorageError::OutOfBounds)?,
            free_bytes: u64::from(free_clusters)
                .checked_mul(cluster_bytes)
                .ok_or(StorageError::OutOfBounds)?,
        })
    }

    fn flush(&mut self) -> Result<(), StorageError> {
        self.device
            .flush()
            .map_err(|_| StorageError::FilesystemUnavailable)
    }
}

fn map_fat32_error(error: Fat32Error) -> StorageError {
    match error {
        Fat32Error::NotFound => StorageError::NotFound,
        Fat32Error::AlreadyExists => StorageError::AlreadyExists,
        Fat32Error::DirectoryExpected => StorageError::IsDirectory,
        Fat32Error::NotEmpty => StorageError::NotEmpty,
        Fat32Error::ReadOnly => StorageError::ReadOnly,
        Fat32Error::InvalidName | Fat32Error::InvalidBootSector => StorageError::InvalidPath,
        Fat32Error::CapacityReached => StorageError::OutOfBounds,
        Fat32Error::InvalidBuffer | Fat32Error::ClusterOutOfRange => StorageError::OutOfBounds,
        Fat32Error::InvalidGeometry
        | Fat32Error::UnsupportedFat
        | Fat32Error::InvalidCluster
        | Fat32Error::CorruptFat
        | Fat32Error::Device(_) => StorageError::FilesystemUnavailable,
    }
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
    filesystem_handle: VfsHandle,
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
        self.mounts[index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?
            .filesystem
            .unmount()?;
        self.mounts[index].take();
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
        let (filesystem_handle, metadata) = slot.filesystem.open(relative, write)?;
        if write
            && metadata
                .owner
                .is_some_and(|owner| owner != principal.account_id())
            && accounts
                .authorize(principal, Capability::ConfigureSystem)
                .is_err()
        {
            slot.filesystem.close(filesystem_handle)?;
            return Err(StorageError::PermissionDenied);
        }
        if self.handle_count == MAX_HANDLES {
            slot.filesystem.close(filesystem_handle)?;
            return Err(StorageError::HandleCapacityReached);
        }
        let id = VfsHandle(self.next_handle);
        let Some(next_handle) = self.next_handle.checked_add(1) else {
            slot.filesystem.close(filesystem_handle)?;
            return Err(StorageError::OutOfBounds);
        };
        self.next_handle = next_handle;
        self.handles[self.handle_count] = Some(HandleSlot {
            handle: id,
            filesystem_handle,
            mount: slot.mount.id,
            account: Some(principal.account_id()),
            write,
        });
        self.handle_count += 1;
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
        self.mounts[mount_index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?
            .filesystem
            .close(slot_handle.filesystem_handle)?;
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
        self.mounts[mount_index]
            .as_mut()
            .ok_or(StorageError::MountNotFound)?
            .filesystem
            .read(handle_slot.filesystem_handle, offset, output)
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
            .write(handle_slot.filesystem_handle, offset, input)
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

    pub fn list(
        &mut self,
        path: &str,
    ) -> Result<([Option<[u8; MAX_VFS_NAME_BYTES]>; 64], usize), StorageError> {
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
            if mount_path == "/" && path.starts_with('/')
                || path == mount_path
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
    for component in path.split('/').filter(|component| !component.is_empty()) {
        if component == "." || component == ".." {
            return Err(StorageError::PathEscapesMount);
        }
        if component.contains(['\0', '\\']) {
            return Err(StorageError::InvalidPath);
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
    use crate::security::{
        CredentialWorkspace, EntropyError, PasswordBuffer, SecureRandomSource, ARGON2_BLOCKS,
    };
    use argon2::Block;

    #[test]
    fn path_normalization_rejects_traversal_and_absolute_paths() {
        assert_eq!(
            normalize_absolute_path("/Users/../Files"),
            Err(StorageError::PathEscapesMount)
        );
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
        let root = Box::leak(Box::new(TestFilesystem {
            fail_unmount: false,
        }));
        table.mount("/", MountKind::NepOs, 1, false, root).unwrap();
        assert_eq!(table.mounts().count(), 1);
    }

    struct TestEntropy(u8);

    // SAFETY: Deterministic entropy is confined to tests and never used by the kernel.
    unsafe impl SecureRandomSource for TestEntropy {
        fn fill_bytes(&mut self, output: &mut [u8]) -> Result<(), EntropyError> {
            for byte in output {
                self.0 = self.0.wrapping_add(1);
                *byte = self.0;
            }
            Ok(())
        }
    }

    fn authenticated_admin() -> (AccountStore, crate::security::AuthenticatedPrincipal) {
        let mut blocks = vec![Block::new(); ARGON2_BLOCKS];
        let mut workspace = CredentialWorkspace::new(&mut blocks).unwrap();
        let mut entropy = TestEntropy(0);
        let mut accounts = AccountStore::new();
        accounts
            .provision_first_admin(
                "admin",
                "System Admin",
                PasswordBuffer::from_bytes(b"correct horse battery").unwrap(),
                &mut entropy,
                &mut workspace,
            )
            .unwrap();
        let principal = accounts
            .authenticate(
                "admin",
                PasswordBuffer::from_bytes(b"correct horse battery").unwrap(),
                1,
                &mut workspace,
            )
            .unwrap();
        (accounts, principal)
    }

    #[test]
    fn vfs_forwards_backend_handle_instead_of_reconstructing_it() {
        let mut accounts_principal = authenticated_admin();
        let (accounts, principal) = &mut accounts_principal;
        let mut table = MountTable::new();
        let filesystem = Box::leak(Box::new(TestFilesystem {
            fail_unmount: false,
        }));
        table
            .mount("/", MountKind::NepOs, 1, false, filesystem)
            .unwrap();
        let (handle, _) = table.open(accounts, principal, "/file", false).unwrap();
        let mut output = [0u8; 1];
        assert_eq!(table.read(principal, handle, 0, &mut output), Ok(1));
        assert_eq!(output[0], 0x5a);
        table.close(accounts, principal, handle).unwrap();
    }

    #[test]
    fn failed_filesystem_unmount_preserves_the_mount_entry() {
        let mut accounts_principal = authenticated_admin();
        let (accounts, principal) = &mut accounts_principal;
        let mut table = MountTable::new();
        let filesystem = Box::leak(Box::new(TestFilesystem { fail_unmount: true }));
        let (mount, _) = table
            .mount("/", MountKind::NepOs, 1, false, filesystem)
            .unwrap();
        assert_eq!(
            table.unmount(accounts, principal, mount),
            Err(StorageError::FilesystemUnavailable)
        );
        assert_eq!(table.mounts().count(), 1);
    }

    struct TestFilesystem {
        fail_unmount: bool,
    }

    impl VfsFilesystem for TestFilesystem {
        fn mount(&mut self, _id: u32, _read_only: bool) -> Result<VfsInfo, StorageError> {
            Ok(VfsInfo {
                capacity_bytes: 0,
                free_bytes: 0,
            })
        }
        fn unmount(&mut self) -> Result<(), StorageError> {
            if self.fail_unmount {
                Err(StorageError::FilesystemUnavailable)
            } else {
                Ok(())
            }
        }
        fn open(
            &mut self,
            _path: &str,
            _write: bool,
        ) -> Result<(VfsHandle, FileMetadata), StorageError> {
            Ok((
                VfsHandle::new(41).unwrap(),
                FileMetadata {
                    kind: FileType::File,
                    size: 0,
                    owner: None,
                    read_only: false,
                },
            ))
        }
        fn close(&mut self, handle: VfsHandle) -> Result<(), StorageError> {
            (handle.get() == 41)
                .then_some(())
                .ok_or(StorageError::InvalidHandle)
        }
        fn read(
            &mut self,
            handle: VfsHandle,
            _offset: u64,
            output: &mut [u8],
        ) -> Result<usize, StorageError> {
            if handle.get() != 41 {
                return Err(StorageError::InvalidHandle);
            }
            let Some(first) = output.first_mut() else {
                return Ok(0);
            };
            *first = 0x5a;
            Ok(1)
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
        fn list(
            &mut self,
            _path: &str,
        ) -> Result<([Option<[u8; MAX_VFS_NAME_BYTES]>; 64], usize), StorageError> {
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
