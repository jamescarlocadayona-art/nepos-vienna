# NepOS Storage and Filesystem Architecture

## Implemented

- `storage::block::BlockDeviceRegistry` provides bounded device registration, identification, transfer range validation, removal, read, write, and flush.
- `storage::partition::PartitionTable` validates MBR signatures and parses primary MBR entries and GPT headers/entries. Protective-MBR and GPT metadata are checked before partition ranges are exposed.
- `storage::fat32::Fat32Volume` mounts a bounded FAT32 partition, follows FAT cluster chains, reads and writes files/directories, and supports 8.3 names plus validated Unicode LFN entries (including UTF-16 surrogate pairs and 255-code-unit names). LFN corruption falls back to the short alias. It uses the supplied `BlockDevice`.
- `storage::vfs::MountTable` provides mount-point registration, longest-prefix path resolution, traversal-rejecting absolute paths, open handles, read/write routing, mount information, and account checks for ownership. A failed filesystem unmount leaves the mount registered.
- `storage::controller::StorageController` identifies IDE/AHCI/NVMe/USB storage controller classes from PCI metadata.
- The xHCI driver safely sizes/maps PCI BAR0, resets and starts the controller with bounded polling, enumerates one directly-connected USB mass-storage device, parses device/configuration descriptors, configures bulk endpoints, and implements Bulk-Only Transport with SCSI INQUIRY, TEST UNIT READY, READ CAPACITY(10), READ(10), WRITE(10), and SYNCHRONIZE CACHE(10).
- Successfully initialized USB mass-storage devices are registered through the shared bounded block-device registry. USB device and SCSI inquiry identity, capacity, initialization errors, and transfer failures are logged.
- `tools/test-usb-mass-storage.py` checks device detection and desktop startup under BIOS/UEFI, writes and flushes a sector on a generated disposable FAT32 raw image, verifies persistence in a separate QEMU process, and uses QMP to unplug the BIOS test device and confirm subsequent block I/O is rejected.

## Persistent system state (Phase 7, partial)

- Boot persistence is explicitly opt-in: the kernel only opens a FAT32 volume with the exact `NEPOS SYS  ` label. It can discover a whole-device FAT32 volume or a primary MBR FAT32 partition. Arbitrary discovered disks are not written.
- `PersistentFileStore` keeps bounded, versioned records in three root-directory files (`NPSTATE0.DAT` through `NPSTATE2.DAT`). Version 2 CRCs cover the record header and payload; version 1 payload-only CRC records remain readable, while unknown future versions fail closed. Loads select the newest intact generation and reject conflicting records at the selected generation. Writes use a different slot and read the record back before reporting success.
- The typed record stores boot count/completion, bounded service startup policies, system/service/user-scoped configuration values, and a rolling set of 16 boot/service/IPC diagnostics. Configuration keys with credential/secret-like names are rejected. User scope currently uses a fixed default desktop profile ID; authenticated-account selection and isolation are not implemented.
- Boot discovers storage before starting services. Valid saved startup policies are checked against registered services before use; invalid state is rejected without being overwritten. Critical services cannot be changed to manual startup. The graphical Service Manager exposes real lifecycle actions, dependency/state/error information, and persists a noncritical service's automatic/manual startup mode; critical controls are visibly locked. Desktop readiness is persisted as a boot-completion marker.
- The graphical Settings app restores and saves the supported font family, text scale, font weight, and feedback preference through the persistent-state backend. Its supported controls validate values and report unavailable or failed persistence. Other settings are not persisted. System Logs renders stored diagnostic records, and Storage Status displays registered block devices, the selected system volume, persistence writability, and boot-completion/recovery status; storage/recovery actions are read-only.
- A disposable 64 MiB FAT32 image is exercised by `tools/test-usb-mass-storage.py`. BIOS state-write followed by separate BIOS and UEFI verify boots observed the saved service policy, configuration value, log record, fixture desktop-preference record, and incomplete-boot recovery marker. The workflow verifies USB reads/writes and flush persistence across separate QEMU processes. It does not verify a graphical Settings input/save interaction; this is QEMU-only evidence.
- The implementation is a bounded persistent record layer, not a complete filesystem integration. FAT32 file/directory limitations below apply. Persistent authenticated user profiles, persistent account data, service-definition editing, repair/recovery writes, and crash recovery are not implemented. Diagnostic storage failures are reported and do not prevent boot.

## FAT32 limitations

- UTF-8-facing names are bounded to 255 UTF-16 code units (at most 765 UTF-8 bytes); VFS paths are bounded to 1024 bytes. Directory enumeration is bounded to 64 returned entries.
- FAT32 timestamps and full attribute semantics are not implemented. Directory metadata/cluster changes are not journaled, and multi-sector operations are not atomic.
- A bounded mount validates BPB volume size against the selected partition extent. The compatibility mount API can only infer the extent as the remainder of the block device; partition-aware callers should use the bounded API.
- Journaling, crash recovery, and extents are not implemented.
- On normal boot, an explicitly labelled, validated FAT32 system volume is mounted as `/` through the VFS before managed services start. If discovery or mounting fails, boot continues with the Limine initramfs recovery environment. The File Manager and other desktop applications are not yet routed through VFS operations, so application-level persistent filesystem integration remains incomplete.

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

exFAT, ext2, NTFS, native NepOSFS, IDE, and logical MBR extended partitions are not implemented. NVMe currently supports one namespace using bounded polling. xHCI supports one directly connected USB mass-storage device per controller; hubs, USB HID, interrupt-driven transfers, hot-plug re-enumeration, BOT reset recovery, multi-LUN devices, READ CAPACITY(16), and media larger than the READ CAPACITY(10)/READ(10) address range are unsupported. Devices must support SYNCHRONIZE CACHE(10) for USB flush to succeed.

USB transfer waits are bounded polling loops, not wall-clock deadlines. DMA uses the existing coherent-x86 allocator and does not provide IOMMU isolation or non-coherent cache maintenance. BIOS and UEFI QEMU runs verified sector write, cache flush, readback, and persistence across separate VM runs on a disposable image. A BIOS QEMU/QMP hot-unplug test verified that subsequent device identification and block reads fail rather than reporting success. Automatic hot-plug re-enumeration is not implemented. This does not establish physical-device compatibility or production readiness.
