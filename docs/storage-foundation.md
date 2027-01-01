# NepOS storage foundation

The kernel has a legacy PCI configuration-space enumerator and classifies
detected IDE-compatible, AHCI, NVMe, VirtIO block, and UHCI/OHCI/EHCI/xHCI
devices. USB host controllers are not USB mass-storage devices. Boot diagnostics
show controller PCI identities and explicitly state that no storage driver or
sector I/O is active.

The read-only PCI probe decodes relevant BAR values and reports the current
bus-master-enable bit, legacy interrupt line/pin, and MSI/MSI-X capability-list
entries. It does not size or reserve BARs, map registers, configure interrupts,
or establish that DMA is safe to use.

VirtIO PCI vendor capabilities are now parsed read-only, with bounds checks for
the capability chain and each region descriptor. A contiguous page-aligned DMA
allocator reserves zeroed usable physical memory below a caller-provided
address ceiling and exposes its HHDM CPU pointer and device physical address.
These are shared foundations only: BAR sizing and uncached MMIO mapping,
VirtIO feature negotiation/queues, IOMMU support, and controller-backed I/O
remain unimplemented.

The block-device API and bounded registry can issue sector reads/writes through
an injected `BlockDevice`, validate block-aligned buffers and LBA ranges,
expose identified capacity, reject writes for read-only registrations, flush,
and record removal. Tests exercise these rules against in-memory mock devices;
they do not demonstrate hardware block I/O. There is no AHCI, NVMe, USB Mass
Storage, or VirtIO block driver, interrupt handler, BAR mapping, controller
reset, or hardware I/O timeout implementation.

Partition parsing supports primary MBR entries and primary GPT entry tables.
Bounded parser variants validate partition extents against a supplied device
capacity. GPT parsing checks the header and partition-entry CRC32 values and
requires a protective MBR. Parsing is read-only; partition-table editing and
backup-GPT recovery are not implemented.

The FAT32 implementation reads and writes through the existing `BlockDevice`
trait, validates the BPB cluster/FAT geometry and declared volume extent against
the detected device capacity, and requests a device flush after mutating
operations. Current tests use an in-memory FAT32 fixture, not a physical or
QEMU block device; they do not establish controller-backed FAT32 support or
reboot persistence. There is no persistent system volume or automatic mount.

The live system therefore remains independent of disks: no partition table or
filesystem is mounted or modified during boot. NTFS, exFAT, SMART, device
temperature, and physical-disk health reporting are unavailable.
