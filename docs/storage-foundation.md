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
AHCI, NVMe, and USB Mass Storage are identified but have no working data-path
drivers.

Phase 24 work adds bounded per-request DMA/descriptor slots and request
completion tracking, with reset clearing for queue indices and active slots.
PCI MSI-X/MSI capability selection and INTx registration are present, and the
VirtIO ISR is acknowledged from a non-blocking interrupt handler. Completion
records are still processed in the request path, and polling remains the
fallback. MSI-X was verified under QEMU; MSI and INTx are implemented but not
separately verified in this checkout.

VirtIO devices are registered with the bounded block-device registry. The
registry validates block alignment and capacity, enforces read-only
registrations, exposes flush, and tracks device removal. The normal live boot
does not mount or modify a volume automatically.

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
temperature, device health reporting, automatic persistent-system-volume
mounting, and filesystem recovery are unavailable.
