# NepOS Vienna

NepOS Vienna is an x86_64 kernel project using the Limine boot protocol, which supports legacy BIOS and UEFI. The repository began without an existing bootloader or kernel.

## Status

Phase 1 through Phase 3 foundations remain in progress; no phase is claimed complete. The kernel initializes serial logging, physical-frame and bounded-heap allocators, GDT/IDT, CPU feature detection, and page-table mapping primitives. Limine loads a bounded, read-only `newc` initramfs containing live-boot configuration and build metadata; the initramfs itself is not persistent. A validated FAT32 system volume is mounted as `/` when available, with initramfs recovery retained. Phase 2 adds validated ACPI discovery, PCI enumeration, PIC IRQ registration, and HAL/device interfaces. Phase 3 adds a software graphics core, checked Limine framebuffer output, RGB pixel conversion, clipped 2D drawing, alpha blending, bitmap fonts, and BMP decoding. Phase 4 now includes a kernel-integrated desktop shell, window manager, four independent app surfaces, taskbar/launcher, Aero-style software composition, and polled PS/2 input. The Files app contains a Longhorn-inspired Explorer with navigation, search, and selection; its file operations are not yet routed through the VFS. Phase 5 now has no-std account, Argon2id credential, permission, and logical-session primitives, but accounts are volatile and there is no boot login, profile filesystem, or ring-3 isolation. Phase 6 has bounded no-std service lifecycle, kernel-only IPC, boot-managed core/desktop services, and a graphical Service Manager with actual lifecycle actions. Phase 7 remains in progress: an explicitly labelled FAT32 record store persists boot/service state, supported desktop typography and feedback preferences, and bounded diagnostics; Settings, System Logs, and Storage Status expose these backends in the desktop. Authenticated per-user profile selection and recovery repair actions are not implemented. There is no user-space IPC or scheduled background execution. No phase is claimed complete.

The driver framework is mostly infrastructure. The 8042 PS/2 keyboard/optional mouse driver polls real controller events, but input has not been exercised in an emulator. The kernel now reaches its 1280x800 desktop in QEMU through both SeaBIOS and OVMF UEFI; physical hardware and device compatibility have not been verified. xHCI USB Mass Storage supports one directly connected BOT device per controller and has passed QEMU BIOS/UEFI sector write, flush, readback, and persistence tests; AHCI remains partial, and NVMe is unsupported. USB input, x2APIC/SMP bring-up, MSI/MSI-X runtime delivery, PCI INTx delivery, ECAM mapping, scheduler, and userspace remain incomplete. xAPIC/I/O APIC PIT and PS/2 routing are implemented and QEMU-verified; physical hardware remains unverified. Window apps are shell demos, not isolated processes. Background blur, timed animations, network/battery/volume devices, power control, PNG/JPEG decoding, TrueType loading, dynamic display modes, and GPU acceleration are unsupported.

## Build and boot

Requirements: stable Rust with the `x86_64-unknown-none` target and Python 3 for the deterministic initramfs builder. `make iso` additionally needs Limine 8.x release files, its host `limine` utility, and `xorriso`; QEMU is required for emulator boot tests.

```sh
make build
make test
make iso LIMINE_DIR=/path/to/limine
```

`make iso` stages the kernel, read-only initramfs, Limine config, and Limine BIOS/UEFI binaries into `build/iso`, creates `build/nepos.iso`, and installs the Limine BIOS stage. The linker produces `target/x86_64-unknown-none/release/nepos-kernel`. The initramfs format and its limitations are described in [docs/initramfs.md](./docs/initramfs.md).

The ISO was built with Limine 8.7.0 and verified under QEMU 8.2.2 with SeaBIOS and OVMF UEFI; both runs reached the desktop at 1280x800. The QEMU examples use `-serial stdio` to show kernel logs:

```sh
qemu-system-x86_64 -m 256M -cdrom build/nepos.iso -serial stdio
qemu-system-x86_64 -m 256M -bios /path/to/OVMF_CODE.fd -cdrom build/nepos.iso -serial stdio
```

The QEMU test confirms kernel startup, initramfs handoff/validation, and desktop initialization only; it does not verify PS/2 interaction, storage, networking, physical hardware, installation, or recovery.

## Safety and integration notes

## Phase 16 integration and visual assets

The repository now includes a centralized application-icon catalog, 23 original NepOS SVG assets, wallpaper metadata, a bounded account-scoped wallpaper manager with history and fit modes, and a bounded Spotlight candidate/approval manager. Existing desktop, settings, security, package, network, storage, and service systems are reused. SVG loading and PNG/JPEG/WebP display remain decoder limitations; no remote provider API or secret is configured.

## Phase 17/19 Collection II and firmware foundations

Collection II adds a 111-entry application catalog, 10 optional `.npkg` package records, desktop AppId variants, and Rust foundations for finance, offline periodic-table lookup, file checksums, Sudoku, and cellular communication. Catalog status distinguishes implemented APIs from interfaces awaiting real storage, hardware, network, or codec subsystems. Phase 19 adds SMBIOS/ESRT parsers and a signed firmware-update safety foundation, but does not detect this machine's firmware or flash updates. Cellular capabilities and hardware limitations are documented in `docs/cellular.md`; firmware limitations are in `docs/firmware.md`; see also `docs/collection-ii.md`.

## Phase 20 release preparation

Added centralized package-version/build-channel metadata and a translucent Aero-style desktop watermark for development, beta, and release-candidate builds; stable builds hide it. This does not add an installer, recovery environment, multi-monitor support, or firmware flashing. See `docs/release-0.1.md` for current boot, installation, licensing, hardware, and release limitations.

## Phase 15 security and updates

The repository now includes bounded in-memory security infrastructure: centralized security management, account/session enforcement, application permission grants, privacy preferences, firewall rule tables with socket bind/connect enforcement, security event monitoring, Ed25519 publisher-key verification, update workflows, interrupted-download state, recovery points, and protected VFS/account APIs. The four update workflows are AutoUpdate, MicroUpdate, GlideUpdate, and SubUpdate. GlideUpdate uses incremental package replacement semantics: it carries only a component delta, requires payload integrity and publisher verification, and does not invent a boot or filesystem transaction. SubUpdate tracks subsystem-specific component updates.

- The kernel requires Limine responses for a memory map and HHDM. Missing responses stop boot with a serial panic; there is no success-shaped fallback.
- Physical frames are allocated only from Limine `USABLE` ranges. Bootloader-reclaimable and executable ranges remain reserved.
- The kernel heap is a bounded 1 MiB early heap, including the fixed pool for up to four independent desktop window surfaces. Exhaustion returns null; no allocator expands the heap yet.
- Argon2id uses the standard 19 MiB memory cost. Credential operations require a caller-owned workspace of that size; the 1 MiB early heap cannot supply it. The security primitives are not yet connected to a kernel runtime or persistent account repository.
- Phase 6 service lifecycle, kernel-only IPC, configuration, logs, and notifications are fixed-capacity in-memory library services. The manager accepts monotonic milliseconds from its caller; no trusted kernel timer supplies them yet. The managers are not started by boot or exposed through the desktop, and none of these stores persists across reboot.
- Virtual mappings use the bootloader-provided four-level page tables and HHDM to access paging structures. Existing mappings and huge-page leaves are rejected rather than overwritten or silently split.
- IDT entries 0-31 use normalized exception stubs, including CPU error-code exceptions; vectors 32-47 have PIC IRQ stubs. The legacy PIC is remapped and masked at startup. IRQ registration is available, but interrupts remain disabled until a device handler is explicitly registered and the caller enables them. APIC routing and timer delivery are not implemented.
- ACPI RSDP/RSDT/XSDT and SDTs are checksum- and bounds-validated. MADT, FADT, and MCFG metadata can be parsed. No APIC or power-management hardware is activated.
- PCI discovery currently uses legacy configuration mechanism 1, segment 0, and the 256-byte configuration header. ECAM configuration access is exposed only for an already-mapped range; the kernel does not map or enable ECAM.
- Framebuffer metadata is validated before its bootloader mapping is used. RGB 16/24/32-bpp output supports pixel operations, clear, rectangles, lines, circles, rounded rectangles, and clipped images/text. Rendering uses a software path; no GPU acceleration is claimed.
- Bitmap font rendering remains available as the early-boot and recovery fallback. The desktop embeds Inter/Open Sans variable TrueType fonts and renders glyph outlines through the no-std typography engine; complex-script shaping remains unsupported. BMP decoding supports uncompressed 24/32-bpp images; PNG/JPEG are identified but return unsupported.
- Off-screen surfaces, a dirty-region software back buffer, alpha blending, and a generic graphics-accelerator interface prepare for composition. Refresh rate is unknown, resolution changes return unsupported, and no display driver advertises multiple monitors.
- xHCI USB Mass Storage uses the shared block-device interface and has passed BIOS/UEFI QEMU persistence tests; it remains polling-only and physical-device behavior is unverified. The PS/2 driver polls the 8042 directly with interrupts disabled.
- Phase 8 adds bounded block-device registration, MBR/GPT partition parsing, FAT32 volume operations, and a mount-table/VFS contract. xHCI USB Mass Storage has a QEMU-tested data path; AHCI remains partial, and NVMe remains unsupported. FAT32 testing uses synthetic disk fixtures.
- Phase 9 adds bounded Ethernet/IPv4/IPv6/ARP/ICMP/UDP/TCP parsing, loopback packet transport, routing, sockets, DHCP state, DNS cache, and firewall foundations. No physical NIC driver or internet stack integration is implemented.
- Phase 9.1 adds PCI network-hardware identification and RJ45 link-capability interfaces. Intel, Realtek, AMD, Virtio-net, generic Ethernet/Wi-Fi PCI classes are architecture-prepared only; Jandy has no implementation, and Ruijie/Reyee require verified model/chipset evidence.
- Phase 10 adds bounded PCM/WAV parsing, audio buffer and mixer primitives, device capability interfaces, playback/recording state, resampling, effects, and system sound configuration. No physical HDA/AC97/USB/QEMU audio driver is implemented.
- Phase 11 adds evidence-based captive portal state handling, credential zeroization, portal session lifecycle, network profiles, proxy interfaces, and cross-host redirect confirmation. No browser engine or real HTTP/TLS probe transport is implemented.
- Phase 12 adds a centralized settings registry, system/user scopes, validated settings snapshots, Aero/Basic/Classic themes, category/classic control-panel models, and settings integration in the desktop shell. Hardware setting operations remain limited by existing display, audio, network, storage, RTC, ACPI, and package interfaces.
- Phase 13 adds a bounded peripheral registry, USB class identification, built-in/software cursor rendering, CUR parsing/decoding, safe SVG cursor validation, cursor themes/roles, and mouse/pointer settings keys. USB HID/hub, Bluetooth, printer, webcam, real CUR/SVG asset, and hardware-cursor validation remain unavailable.
- Aero composition is software-only: alpha-blended surfaces, rounded borders, glossy title bars, and shadows work through the framebuffer renderer. Blur and timed animation are unsupported without a timer or accelerated compositor.
- Network, battery, and volume tray fields are interfaces; without matching drivers, the taskbar shows unavailable status. The power menu reports unavailable because ACPI power control is not implemented.
- Bootloader memory ranges are summarized and only Limine `USABLE` ranges feed the physical frame allocator. Unusable/reserved memory is not reclaimed or overwritten.
- BIOS/UEFI, PCI, ACPI, framebuffer, and interrupt behavior require emulator tests and then physical-machine tests. Limine boot protocol support is not itself proof of NepOS hardware compatibility.
- Kernel installation, protected memory regions, process isolation, and reboot coordination require future NepOS platform/service integration.

See `docs/architecture.md` for subsystem boundaries and current limitations.
The Bash terminal integration foundation and font/TrueType status are documented
in [`docs/bash-and-typography.md`](./docs/bash-and-typography.md), including
explicit runtime limitations and font licenses.

## Legal information

Offline legal documents are available in the repository:

- [Software License](./LICENSE)
- [EULA](./docs/legal/EULA.md)
- [Terms of Use](./docs/legal/TERMS.md)
- [Privacy Policy](./docs/legal/PRIVACY.md)
- [Third-Party Licenses](./THIRD_PARTY_LICENSES.md)

The project owner and copyright holder remain to be verified before public
release. The implementation also exposes a bounded offline document catalog
for Settings/About/system-information integration in `src/legal.rs`.
