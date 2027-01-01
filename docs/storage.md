# NepOS Storage and Filesystem Architecture

## Implemented

- `storage::block::BlockDeviceRegistry` provides bounded device registration, identification, transfer range validation, removal, read, write, and flush.
- `storage::partition::PartitionTable` validates MBR signatures and parses primary MBR entries and GPT headers/entries. Protective-MBR and GPT metadata are checked before partition ranges are exposed.
- `storage::fat32::Fat32Volume` mounts a FAT32 boot sector, follows FAT cluster chains, lists 8.3 directory entries, reads files, creates files and directories, and deletes files. It uses the supplied `BlockDevice` and does not invent a storage controller.
- `storage::vfs::MountTable` provides mount-point registration, longest-prefix path resolution, normalized absolute paths, open handles, read/write routing, mount information, and account checks for ownership.
- `storage::controller::StorageController` identifies IDE/AHCI/NVMe/USB storage controller classes from PCI metadata. Detection does not initialize or claim driver support.

## FAT32 limitations

- 8.3 names are fully supported. Long Filename entries are detected as metadata but are not yet reconstructed as complete Unicode names.
- Cluster reads/writes use 512-byte sectors and require a caller-owned block device. There is no direct ATA/AHCI/NVMe/USB implementation.
- FAT32 timestamps, attributes, and LFN writing are not complete.
- Journaling, crash recovery, and extents are not implemented.
- Directory operations are bounded to fixed test/runtime arrays and should not be described as complete general filesystem support.

## Native NepOS filesystem

No native on-disk NepOS filesystem has been implemented. The public format remains reserved for a separate versioned design. Future native volumes must define:

1. A fixed magic and format version in a boot/superblock area.
2. Superblock and copy/superblock redundancy.
3. Allocation bitmap or allocation-tree layout.
4. Directory node format and inode-style metadata.
5. Owner, group, permission, and timestamp fields.
6. Free-block accounting and consistency counters.
7. Journal or copy-on-write transaction format.
8. Recovery and orphan handling rules.
9. Compatibility behavior for unknown required feature flags.

## Unsupported formats and hardware

exFAT, ext2, NTFS, native NepOSFS, ATA/AHCI/NVMe/USB storage I/O, and logical MBR extended partitions are not implemented. Those interfaces must not be reported as available. The repository has block-device contracts and in-memory/fixture tests, but no real disk driver or filesystem was boot-tested with QEMU or physical hardware.
