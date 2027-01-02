# NepOS storage foundation

The kernel enumerates PCI storage controllers and recognizes IDE-compatible,
AHCI, NVMe, VirtIO Block, and USB host-controller classes. It supports
serialized PCI configuration mechanism 1 reads and writes, including
validated BAR sizing and restoration. BAR mapping is limited to validated
memory BAR regions, which are mapped uncached for device access. ECAM writes
and comprehensive PCI resource reservation are not implemented.

The modern PCI VirtIO Block driver connects the existing block-device
abstraction to one polling split virtqueue. It negotiates the modern
`VIRTIO_F_VERSION_1` feature, reports capacity and read-only state, uses
bounded sector transfers with checked LBA ranges, and supports flush when the
device offers it. Queue/request/bounce buffers use contiguous, page-aligned
DMA allocations below the configured device-address limit. The current DMA
foundation does not provide IOMMU mappings or non-coherent cache maintenance.

AHCI/SATA has a partial data path. QEMU 8.2.2 with ICH9 AHCI (`8086:2922`)
reported a 10,240-sector, 512-byte logical-block device. On a disposable image,
sector write, flush, readback, FAT32 operations, and verification from a
separate QEMU process passed. The PRDT layout was corrected to the AHCI command
table offset. The driver now bounds controller/port waits, validates complete
requests before submission, checks task-file and fatal port status, and
reinitializes the port after command errors. It performs controller reset and
port reinitialization after a command timeout only when other implemented ports
are quiescent; it refuses a global reset if another port engine or command is
active. DMA structures are not reused until port stop or controller reset is
confirmed. Timeout budgets are bounded polling iterations rather than
wall-clock durations.

On a disposable QEMU image, BIOS write, software-injected completion-timeout
recovery, and a separate-process verify passed; this included AHCI sector
read/write, flush, and FAT32 persistence. UEFI write and verify passed. The
UEFI timeout-recovery test was refused because another port on the same HBA
was active. The injected timeout intentionally skips observing completion for
a harmless read, so this validates the driver's timeout/recovery branch but
does not simulate a naturally hung device. Physical devices, failed reset,
device-not-ready recovery, actual ATA command errors, and flush failures have
not been fault-tested. AHCI remains polling-only with a single outstanding
command slot. NVMe has a QEMU-tested polling data path for one namespace; see
the detailed limitations in `real-storage-drivers.md`. USB Mass Storage
support is described below.

Phase 24 work adds bounded per-request DMA/descriptor slots and request
completion tracking, with reset clearing for queue indices and active slots.
PCI MSI-X/MSI capability selection and INTx registration are present, and the
VirtIO ISR is acknowledged from a non-blocking interrupt handler. Completion
records are still processed in the request path, and polling remains the
fallback. MSI-X was verified under QEMU; MSI and INTx are implemented but not
separately verified in this checkout.

The xHCI driver supports one directly connected USB Mass Storage BOT device
per controller. BIOS and OVMF UEFI QEMU runs verified SCSI WRITE(10),
SYNCHRONIZE CACHE(10), READ(10), and data persistence across separate QEMU runs
on a disposable image. A separate normal-boot smoke test reached the desktop
with USB storage attached. A BIOS QEMU/QMP hot-unplug test confirmed later
block I/O is rejected. This does not establish physical-device compatibility
or hot-plug re-enumeration.

VirtIO devices are registered with the bounded block-device registry. The
registry validates block alignment and capacity, enforces read-only
registrations, exposes flush, and tracks device removal. During normal boot,
the kernel mounts a validated FAT32 volume labelled `NEPOS SYS  ` at `/`
before managed services start. If no suitable volume exists or the mount
fails, the initramfs remains available as the live-boot recovery environment.

Partition parsing supports primary MBR entries and primary GPT entry tables.
Bounded parsing checks partition extents against reported device capacity;
GPT checks its header and partition-entry CRC32 values and requires a
protective MBR. Partition-table editing and backup-GPT recovery are not
implemented.

FAT32 reads and writes through `BlockDevice`, validates BPB geometry and
volume bounds, and requests a device flush after mutating operations. In
addition to in-memory unit coverage, `tools/test-virtio-block.py` runs a
disposable QEMU VirtIO disk through two separate QEMU processes. The verified
scenario includes sector write/readback and flush, FAT32 file create/read,
restart persistence, and file deletion. This does not constitute physical
hardware testing and does not cover every planned injected failure case.

Automated destructive tests use generated virtual images only. No test
formats, repartitions, or writes to physical disks. NTFS, exFAT, SMART,
temperature, device health reporting, and filesystem recovery are unavailable.
Desktop file operations are not yet routed through the mounted root VFS. AHCI and USB support remain
limited and must not be treated as production-ready. USB hubs, HID, interrupt-
driven transfers, hot-plug re-enumeration, BOT reset recovery, multi-LUN devices,
READ CAPACITY(16), and IOMMU/non-coherent DMA support are unavailable.
