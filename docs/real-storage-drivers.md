# Real storage drivers

## Current status

No storage controller driver is implemented. NepOS can enumerate PCI storage
controllers, decode assigned BAR bases, inspect bus-master/interrupt state, and
parse modern VirtIO PCI vendor capabilities. Diagnostics do not map BARs,
enable bus mastering, negotiate VirtIO features, submit commands, or perform
sector I/O. AHCI, NVMe, USB Mass Storage, and VirtIO Block remain unsupported
for data access.

The kernel now has a contiguous, page-aligned DMA allocation primitive backed
by usable physical memory and the Limine HHDM. Callers provide an alignment and
exclusive device-address ceiling. Allocations are zeroed, pinned for the
kernel lifetime, and expose their physical address and CPU pointer. This is a
shared low-level facility, not proof that any device can safely DMA: there is no
IOMMU mapping, cache-maintenance interface for non-coherent devices, or DMA
ownership protocol beyond CPU memory fences.

Modern VirtIO capability discovery validates the PCI capability chain, region
kind, BAR index, offset/length arithmetic, and notify capability length. It
does not validate a region against a sized BAR because PCI BAR sizing and
mapping have not been implemented. Capability discovery is read-only.

## Architecture and next requirements

- The existing `BlockDevice` trait, registry, partition parsers, and FAT32
  layer provide the software integration points; the registry is not populated
  from hardware.
- VirtIO Block still needs safe BAR sizing and uncached MMIO mapping, PCI
  command-register control, feature negotiation, split-queue management,
  descriptor ownership, bounded completion timeouts, and a driver lifetime
  integrated with the block registry.
- AHCI, NVMe, and USB storage need their respective controller transports,
  reset/error paths, and real-device command validation.
- Partition and FAT32 hardware-backed tests must use disposable QEMU images.
  No physical disk writes are part of automated tests.

## Testing and support claims

PCI VirtIO capability parsing and DMA range allocation arithmetic have unit
tests. The modern VirtIO PCI capability chain was also discovered in QEMU, and
the rebuilt ISO reached desktop startup under both BIOS and UEFI QEMU boots.
These checks do not constitute hardware I/O tests: no sector read/write,
filesystem mutation, shutdown/restart persistence, or controller reset was
tested. Do not report a driver as functional until a QEMU device has completed
verified sector I/O and persistence tests.
