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

USB Mass Storage is supported through one directly connected xHCI device per
controller, using USB Bulk-Only Transport and SCSI. BIOS and OVMF UEFI QEMU
tests on a disposable 16 MiB image verified WRITE(10), SYNCHRONIZE CACHE(10),
READ(10), and persistence in a separate QEMU process. Normal boots with the
device attached also reached the desktop. This is emulator evidence only.

AHCI/SATA now has a partial data-path driver. In QEMU 8.2.2 with an ICH9
controller (`8086:2922`) and a disposable 10,240-sector disk, the driver
identified 10,240 512-byte sectors. Sector write, flush, and readback passed,
as did FAT32 file operations and a verify phase in a separate QEMU process.
The driver fix places the PRDT at the AHCI command-table-defined offset. This
phase adds bounded controller/port state transitions, task-file and fatal
interrupt-status checks, request-range validation before command submission,
and recovery after observed command timeouts and command errors. Port engines
are stopped and restarted in AHCI order; command and received-FIS buffers are
cleared only after the engine is quiescent. Controller-wide reset is refused
when another implemented port has an active engine or command, to avoid
disrupting an unowned device.

The QEMU recovery mode deliberately withholds completion observation for a
harmless read, exercises the timeout/reset/reinitialization path, then checks
that normal I/O continues. On the disposable 10,240-sector image, BIOS QEMU
write, injected recovery, and a third-process persistence verification all
passed, including FAT32 persistence. UEFI QEMU write and verify also passed.
UEFI recovery was refused because another port on that HBA was active; this is
the driver's conservative shared-controller safety gate, not a verified
recovery pass. The timeout budget is a bounded polling-iteration count, not a
wall-clock duration. Natural device hangs, HBA reset failure, and storage
command/flush error injection are not yet verified.

NVMe now has a polling-mode driver for PCIe NVM Express controllers. It sizes
and validates BAR0 before mapping it, enables PCI memory access and bus
mastering, checks CAP and controller readiness, creates 16-entry admin and I/O
queues, identifies controller and namespace 1, and registers the namespace
with the common block-device registry. DMA uses the existing aligned,
contiguous `DmaBuffer` allocator with a 52-bit address ceiling. Transfers use
PRP1/PRP2 or a bounded PRP list and are limited by controller MDTS and a 64 KiB
software maximum. READ, WRITE, and namespace FLUSH are synchronous, bounded
polling commands; MSI/MSI-X completion and multi-namespace discovery are not
implemented.

The NVMe test runner uses a disposable 64 MiB raw image and separate QEMU
processes for write/readback and persistence verification. In this checkout,
both BIOS and OVMF UEFI runs identified QEMU's NVMe controller and namespace,
successfully wrote a sector, flushed it, read it back, then verified the data
after a separate QEMU run. This is QEMU-only evidence, not physical-hardware
validation. Run it with:

```sh
NEPOS_BASE_ISO=build/nepos.iso python3 tools/test-nvme-block.py
```

The runner injects only its own storage-test configuration into temporary ISO
images and writes only its temporary raw disk.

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

The AHCI test script includes a recovery phase between write and verify. The
QEMU runs in this environment used the existing ISO boot entries and replaced
only the kernel and initramfs in temporary ISO files because the Limine
installer executable and `LIMINE_DIR` were unavailable. They do not replace
testing the repository's normal ISO build path.

The USB mass-storage test can use the same existing-ISO path:

```sh
NEPOS_BASE_ISO=build/nepos.iso python3 tools/test-usb-mass-storage.py
```

It builds a temporary 16 MiB raw disk, checks USB detection and desktop startup
under BIOS and UEFI, then verifies write/flush/readback and persistence in
separate QEMU runs. Only disposable generated media is written.

## Support boundaries

- Implemented and previously QEMU-tested: modern PCI VirtIO Block initialization,
  capacity, sector read/write, flush, and the FAT32 persistence scenario
  described above.
- Partial and QEMU-tested: AHCI ICH9 detection/initialization, ATA IDENTIFY,
  reported capacity, sector read/write, flush, FAT32 persistence across
  separate VM processes, invalid-request rejection before submission, and
  software-injected completion-timeout recovery in BIOS QEMU. UEFI I/O and
  persistence passed; its reset test was conservatively refused with another
  active port. The driver is not complete.
- Implemented and QEMU-tested: one directly attached USB Mass Storage BOT
  device per xHCI controller; BIOS and UEFI desktop startup, SCSI capacity,
  WRITE(10), flush, READ(10), and persistence across separate VM runs on
  disposable media. BIOS QEMU/QMP hot-unplug was also tested; subsequent block
  I/O is rejected. Physical USB devices were not tested.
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
- Implemented and QEMU-tested: single-namespace NVMe PCIe controller
  initialization, Identify Controller/Namespace, polling admin and I/O queues,
  bounded PRP DMA, READ/WRITE/FLUSH, and cross-process persistence on QEMU.
  MSI/MSI-X, interrupt-driven completion, IOMMU integration, multiple
  namespaces, controller reset/recovery after runtime I/O failure, and physical
  NVMe hardware have not been verified.
- Not implemented: legacy VirtIO, USB hubs/HID, IOMMU support, automatic
  persistent-volume mounting, and physical-device health reporting.
- AHCI remains polling-only with one command slot; concurrent commands,
  interrupt-driven completion, physical hardware, natural hardware timeouts,
  reset-failure injection, device-not-ready recovery, and injected ATA/flush
  errors have not been verified. Controller-wide reset is intentionally
  unavailable while another implemented port is active.
- USB is polling-only and currently supports one directly connected BOT
  mass-storage device and one LUN. Hot-plug re-enumeration, BOT reset recovery,
  READ CAPACITY(16), and non-coherent/IOMMU DMA support are unavailable.
- Not tested: physical storage hardware or physical-disk writes.
- No NTFS, exFAT, SMART, temperature, or physical-device health support is
  claimed.
