# NepOS Vienna 0.1.0 release status

NepOS Vienna 0.1.0 is a development kernel and desktop preview, not an
installable operating system release. This note distinguishes implemented
host-tested code from features that still need platform support.

## System requirements and boot

- x86_64 CPU and a Limine-compatible boot path. The current Limine configuration
  has a three-second timeout and one normal-start entry.
- Limine must provide a memory map and HHDM. A validated 16-, 24-, or 32-bpp
  framebuffer is needed for the desktop; a working PS/2 keyboard path is needed
  to use it.
- The project has no validated minimum RAM, supported-device list, or physical
  machine compatibility list. The QEMU examples use 256 MiB as a test
  configuration, not as a published minimum.
- The existing `make iso` target stages the kernel and Limine BIOS/UEFI boot
  images plus a read-only `newc` initramfs into a hybrid boot ISO. The kernel
  validates the Limine module and exposes the archive read-only. This is not a
  persistent root filesystem. An ISO generated with Limine 8.7.0 and
  `xorriso` 1.5.6 was boot-tested with QEMU 8.2.2 under SeaBIOS and OVMF UEFI.
  Both paths reached the NepOS desktop at 1280x800. This verifies emulator
  startup only, not physical hardware compatibility or user input.

## Build and live preview

Install stable Rust with the `x86_64-unknown-none` target, Limine 8.x files and
host utility, `xorriso`, and QEMU for emulator testing. If using the Limine
binary release source, build its Linux host utility with `make -C /path/to/limine`
before invoking the ISO target:

```sh
cargo test --lib --target x86_64-unknown-linux-gnu
cargo build --release --target x86_64-unknown-none
make iso LIMINE_DIR=/path/to/limine
qemu-system-x86_64 -m 256M -cdrom build/nepos.iso -serial stdio
```

The ISO boots the kernel directly into the desktop preview when Limine supplies
the required memory map/HHDM and a usable framebuffer is available. The tested
QEMU boots reached desktop initialization; PS/2 interaction was not exercised.
This is not a graphical installer. The current Files app has no physical
storage driver or mounted filesystem and displays unavailable storage.

## Installation, recovery, and firmware

Disk installation, partition creation, formatting, installer UI, first-run
account setup, boot repair, recovery console, restore environment, shutdown,
and reboot are not implemented. No physical disk is written by the current
system. The Limine menu has no recovery or safe-graphics entry.

The repository includes MBR/GPT parsing, FAT32 fixture-backed operations,
bounded recovery records, and a firmware-update safety foundation. These are
not a disk installer, a recovery environment, or a firmware flashing
implementation. Firmware table discovery, vendor catalog access, firmware
staging, a platform flashing backend, post-reboot verification, and
hardware-verified recovery remain unavailable; see [firmware.md](./firmware.md).
Do not flash firmware or use a physical disk for testing.

## Desktop and watermark

The desktop shell provides a software framebuffer renderer, bounded windows,
taskbar/launcher, icon interactions, Explorer interface, cursor rendering, and
theme/wallpaper foundations. Login, lock-screen, multi-monitor, virtual
desktop, dynamic display scaling, full-screen application, and persistent user
profile behavior are not implemented.

The native feedback control is restricted to NepOS-registered windows and is
enabled by default in beta builds. Reports and drafts remain in memory for the
current boot; screenshot capture requires explicit consent. There is no
configured online or email backend. See [feedback-system.md](./feedback-system.md)
for the feature boundary and limitations.

The bottom-right watermark is composited between desktop icons and application
windows. It uses package version metadata and the build channel selected by
`NEPOS_BUILD_CHANNEL` (`development`, `beta`, `rc`, or `stable`; default
`development`). Stable builds omit it. It is not a separate process and does
not add input handling. The current shell has no login, installer, recovery, or
full-screen mode to validate suppression in those environments.

## Security, privacy, and licensing

The kernel has no product-key or activation flow. Account, credential, update,
and permission primitives are in-memory APIs and are not a persistent login
boundary; the current desktop has no login screen or user isolation.

The root `LICENSE` now selects Apache-2.0 for project-owned NepOS source and
clearly separates third-party terms. The project copyright holder still must
be verified before public release. Full findings are in
[THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md). Cargo dependency license
expressions are declared in registry metadata and locked in `Cargo.lock`;
direct runtime dependencies include Argon2, ed25519-dalek, Limine, subtle,
and zeroize. This list is not a substitute for shipping notices required by
the complete locked dependency graph.

## Known limitations and troubleshooting

- No storage, USB host, physical network, Wi-Fi, Bluetooth, audio, battery,
  printer, scanner, or graphics acceleration driver is active.
- Account and settings stores are volatile. User login, independent
  applications, service boot management, process isolation, and persistent
  profiles are unavailable.
- Network, audio, hardware diagnostics, and firmware APIs must not be read as
  proof of detected or compatible hardware.
- For boot diagnostics, connect the serial console to COM1 (`-serial stdio` in
  QEMU). Boot failures and unsupported hardware are reported there; there is no
  graphical recovery/log viewer.
- QEMU, Limine, and `xorriso` are required to reproduce ISO generation and
  emulator boot testing. The verified QEMU run does not establish physical
  hardware compatibility or validate installation/recovery features.
