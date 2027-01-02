mod block;
mod controller;
mod fat32;
mod nvme_protocol;
mod partition;
mod persistence;
mod vfs;

pub use block::{
    BlockDeviceRegistry, BlockDeviceStatus, BlockRegistryError, RegisteredBlockDevice,
};
pub use controller::{
    StorageController, StorageControllerKind, StorageControllerStatus, UsbHostControllerKind,
};
pub use fat32::{Fat32Entry, Fat32Error, Fat32Volume, FAT32_MAX_NAME, FAT32_MAX_UTF16_NAME};
pub use nvme_protocol::{
    build_nvme_prps, namespace_geometry, nvme_read_u32, poll_nvme_completion, validate_nvme_bar,
    validate_nvme_queue_state, validate_nvme_transfer, NvmeCapabilities, NvmeCommand,
    NvmeCompletion, NvmePollError, NvmeProtocolError, NvmePrpMapping, NvmeQueueState,
    NVME_DMA_ADDRESS_LIMIT, NVME_DOORBELL_BASE, NVME_PAGE_SIZE, NVME_QUEUE_DEPTH,
};
pub use partition::{MbrPartition, PartitionError, PartitionKind, PartitionTable};
pub use persistence::{PersistentFileStore, PersistentStoreError, MAX_PERSISTENT_PAYLOAD};
pub use vfs::{
    Fat32VfsFilesystem, FileMetadata, FileType, MountId, MountKind, MountTable, StorageError,
    VfsFilesystem, VfsHandle, VfsInfo, MAX_PATH_BYTES, MAX_VFS_NAME_BYTES,
};
