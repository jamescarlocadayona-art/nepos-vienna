# NepOS Vienna

NepOS Vienna is an x86_64 kernel project using the Limine boot protocol, which supports legacy BIOS and UEFI. The repository began without an existing bootloader or kernel.

## Status

Phase 1 through Phase 3 foundations are in progress; no phase is claimed complete. The kernel initializes serial logging, physical-frame and bounded-heap allocators, GDT/IDT, CPU feature detection, and page-table mapping primitives. Phase 2 adds validated ACPI discovery, PCI enumeration, PIC IRQ registration, and HAL/device interfaces. Phase 3 adds a software graphics core, checked Limine framebuffer output, RGB pixel conversion, clipped 2D drawing, alpha blending, bitmap fonts, and BMP decoding.

The current driver framework is infrastructure, not a set of functional device drivers. There is no storage read/write driver, PS/2 or USB input driver, APIC integration, automatic ECAM mapping, timer delivery, SMP startup, scheduler, or userspace. PNG/JPEG decoding, TrueType loading, dynamic display-mode changes, and GPU acceleration are not implemented. Hardware and firmware compatibility have not yet been verified in an emulator or on physical systems.

## Build and boot

Requirements: stable Rust with the `x86_64-unknown-none` target. `make iso` additionally needs the Limine 8.x release files and `xorriso`; QEMU is required for emulator boot tests.

```sh
make build
make test
make iso LIMINE_DIR=/path/to/limine
```

`make iso` stages the kernel, Limine config, and Limine BIOS/UEFI binaries into `build/iso`, creates `build/nepos.iso`, and installs the Limine BIOS stage. The linker produces `target/x86_64-unknown-none/release/nepos-kernel`.

For emulator testing, boot the resulting ISO with QEMU under both SeaBIOS and OVMF firmware; use `-serial stdio` to see kernel logs:

```sh
qemu-system-x86_64 -m 256M -cdrom build/nepos.iso -serial stdio
qemu-system-x86_64 -m 256M -bios /path/to/OVMF_CODE.fd -cdrom build/nepos.iso -serial stdio
```

QEMU, Limine, and `xorriso` are not installed in the initial development environment, so no emulator boot is claimed here.

## Safety and integration notes

- The kernel requires Limine responses for a memory map and HHDM. Missing responses stop boot with a serial panic; there is no success-shaped fallback.
- Physical frames are allocated only from Limine `USABLE` ranges. Bootloader-reclaimable and executable ranges remain reserved.
- The kernel heap is a bounded 256 KiB early heap. Exhaustion returns null; no allocator expands the heap yet.
- Virtual mappings use the bootloader-provided four-level page tables and HHDM to access paging structures. Existing mappings and huge-page leaves are rejected rather than overwritten or silently split.
- IDT entries 0-31 use normalized exception stubs, including CPU error-code exceptions; vectors 32-47 have PIC IRQ stubs. The legacy PIC is remapped and masked at startup. IRQ registration is available, but interrupts remain disabled until a device handler is explicitly registered and the caller enables them. APIC routing and timer delivery are not implemented.
- ACPI RSDP/RSDT/XSDT and SDTs are checksum- and bounds-validated. MADT, FADT, and MCFG metadata can be parsed. No APIC or power-management hardware is activated.
- PCI discovery currently uses legacy configuration mechanism 1, segment 0, and the 256-byte configuration header. ECAM configuration access is exposed only for an already-mapped range; the kernel does not map or enable ECAM.
- Framebuffer metadata is validated before its bootloader mapping is used. RGB 16/24/32-bpp output supports pixel operations, clear, rectangles, lines, circles, rounded rectangles, and clipped images/text. Rendering uses a software path; no GPU acceleration is claimed.
- Bitmap font rendering is implemented with a small built-in 5x7 ASCII font and a caller-supplied bitmap-font interface. BMP decoding supports uncompressed 24/32-bpp images; PNG/JPEG are identified but return unsupported. TrueType is not integrated.
- Off-screen surfaces, a dirty-region software back buffer, alpha blending, and a generic graphics-accelerator interface prepare for composition. Refresh rate is unknown, resolution changes return unsupported, and no display driver advertises multiple monitors.
- Storage, PS/2, USB, and block-device modules currently define interfaces only.
- Bootloader memory ranges are summarized and only Limine `USABLE` ranges feed the physical frame allocator. Unusable/reserved memory is not reclaimed or overwritten.
- BIOS/UEFI, PCI, ACPI, framebuffer, and interrupt behavior require emulator tests and then physical-machine tests. Limine boot protocol support is not itself proof of NepOS hardware compatibility.
- Kernel installation, protected memory regions, process isolation, and reboot coordination require future NepOS platform/service integration.

See `docs/architecture.md` for subsystem boundaries and current limitations.
