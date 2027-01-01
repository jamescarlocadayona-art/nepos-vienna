# Real storage drivers

## Status

Modern PCI VirtIO Block has a polling driver and is integrated with NepOS's
`BlockDevice` interface and registry. It has been exercised against a modern
VirtIO PCI device in QEMU using a disposable raw disk: device initialization,
capacity identification, sector reads and writes, flush, and read-after-write
verification succeeded. A separate QEMU process then verified the sector data
and a FAT32 file after restart, and deleted the file. This is QEMU-backed I/O,
not physical-hardware testing.

The test disk is a generated 10,240-sector MBR/FAT32 image. The test runner
builds separate write and verify initramfs images, boots QEMU for each phase
against the same image, and stops the halted test guest after its completion
marker. Tests do not access physical disks.

## PCI and transport

PCI configuration mechanism 1 supports serialized configuration writes and
safe BAR sizing. BAR probing disables PCI I/O, memory, and bus-master enables
while probing, then restores the BAR values and command register. Memory BARs
of 32-bit and 64-bit types are validated before mapping. VirtIO regions are
mapped as uncached MMIO; BARs that cannot be sized, validated, or mapped are
rejected. ECAM configuration writes are not implemented.

The driver discovers modern VirtIO PCI common, notify, ISR, and device
configuration capabilities; validates regions against sized BARs; negotiates
`VIRTIO_F_VERSION_1`, the read-only feature, and flush where offered; and
configures a split virtqueue with bounded descriptor/request slots. A polling
path submits descriptor chains and checks used-ring completion, response status,
and transfer length. MSI-X, MSI, and legacy INTx configuration is selected
when available, with polling fallback. ISR acknowledgement is interrupt-side;
completion processing remains in the bounded request path. IOMMU mappings are
not implemented. DMA queue, request, and bounce-buffer allocations are
page-aligned, zeroed, and checked against a device-address ceiling.

Sector transfers accept non-empty, 512-byte-aligned buffers, enforce device
capacity bounds, split large transfers, and reject writes for read-only
devices. Flush is available only if negotiated. Failed requests, malformed
completion records, and timeouts are reported; a failed queue is taken out of
service rather than silently reused. Device reset clears queue indices,
active request slots, and descriptor DMA state, then can re-run transport
reinitialization. Stale or duplicate completions are rejected rather than
reported as successful writes.

## Filesystem integration

Detected VirtIO Block devices are registered with the existing block-device
registry. The QEMU test path reads the MBR, mounts the FAT32 partition, creates
and reads a file, and flushes through the block device. On a fresh QEMU boot
with the same disk image, the test verifies the file contents and deletes the
file. Normal boot only identifies the device, reads sector zero for bounded
partition discovery, and registers the block device; it does not mount or
modify a filesystem automatically.

## Test procedure

With QEMU, xorriso, and a Limine binary directory installed:

```sh
LIMINE_DIR=/path/to/limine python3 tools/test-virtio-block.py
```

The script generates and uses only a temporary virtual disk image. The
successful run completed write and verify boots, including sector readback,
flush, FAT32 file creation/readback, restart persistence, and deletion. It
also confirmed an out-of-range sector and a non-sector-aligned transfer length
are rejected. It does not yet exercise all failure cases from the Phase 23
test plan, such as queue exhaustion, injected I/O errors, or device reset.

## Support boundaries

- Implemented and previously QEMU-tested: modern PCI VirtIO Block initialization,
  capacity, sector read/write, flush, and the FAT32 persistence scenario
  described above.
- Implemented by this phase: MSI-X/MSI/INTx configuration with polling fallback,
  bounded request-slot tracking, interrupt ISR acknowledgement, and reset
  clearing for transport reinitialization.
- Implemented but not exhaustively fault-tested: PCI BAR sizing/restoration,
  capability validation, bounds checks, and DMA address checks.
- Existing software support: MBR/GPT parsing and FAT32 operations through the
  common block-device interface.
- QEMU-verified: MSI-X interrupt completion/acknowledgement in the modern
  QEMU VirtIO PCI configuration. MSI and INTx configuration are implemented
  but not separately verified in this checkout.
- Not implemented: legacy VirtIO, AHCI, NVMe, USB Mass Storage, IOMMU support,
  automatic persistent-volume mounting, and physical-device health reporting.
- Not tested: physical storage hardware or physical-disk writes.
- No NTFS, exFAT, SMART, temperature, or physical-device health support is
  claimed.
