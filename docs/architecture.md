# NepOS Vienna kernel architecture

## Boot and initialization

Limine loads the x86_64 ELF and provides the memory map, higher-half direct map (HHDM), and four-level paging mode. Optional Limine requests collect the RSDP and framebuffer. `_start` establishes the Rust entry call. Initialization order is: serial diagnostics; validate required boot responses; initialize physical frame metadata and the fixed early heap; install GDT and IDT; detect CPU capabilities and enable NX only when supported; remap and mask the legacy PIC; report hardware metadata; if a supported framebuffer is available, initialize the polled PS/2 input path and enter the software desktop loop. If the framebuffer or input controller is unavailable, the kernel reports the limitation and halts.

Limine is selected for both legacy BIOS and UEFI. The generated ISO has been boot-tested with QEMU SeaBIOS and OVMF UEFI; both firmware paths reached desktop initialization at 1280x800. This does not verify physical hardware or PS/2 interaction.

## Modules

- `arch/x86_64`: CPU identification and port I/O, GDT, normalized exception and PIC IRQ stubs, IDT, paging, and legacy PCI configuration access.
- `boot`: Limine protocol requests and required/optional response access.
- `acpi`: bounded physical-memory reads through the HHDM; RSDP, RSDT/XSDT, and SDT validation; MADT/FADT/MCFG parsing.
- `pci`: configuration-access interface and bus/device/function enumeration.
- `hardware`: Limine memory summary and validated framebuffer metadata.
- `graphics`: format conversion, alpha/color math, checked RGB framebuffer output, clipped software drawing, bitmap text, BMP decoding, display/output contracts, a dirty-region back buffer, and accelerator/compositor extension points.
- `desktop`: bounded window manager, independent app surfaces, separate surface-composition engine, Aero theme palette, movable desktop icons, launcher/search/recent list, taskbar, notification interfaces, wallpaper selection, and shell event routing. The Files window hosts a Longhorn-inspired Explorer view with navigation history, location shortcuts, search, item selection, and an `ExplorerDataSource` interface. `ThemeKind` reserves Basic and Classic; only the initial Aero palette is implemented.
- `desktop_runtime`: kernel-owned framebuffer, window-surface allocation, CMOS clock sampling, and event-driven redraw loop.
- `hal`: device-resource reservations, checked mapped-MMIO window, port-I/O contract, and driver registration/binding/shutdown lifecycle.
- `devices`: block, input, PS/2, and USB host-controller contracts.
- `drivers/ps2`: 8042 keyboard and optional three-button mouse polling driver; no IRQ delivery is required.
- `drivers/rtc`: CMOS time/date reader used by the taskbar.
- `hardware_runtime`: startup reporting of RAM map, framebuffer metadata, ACPI tables, and PCI devices.
- `memory/physical`: frame allocation restricted to firmware-declared usable memory.
- `memory/heap`: bounded early heap with alignment, split, coalesce, and invalid-free checks.
- `drivers/serial`: COM1 output for early boot diagnostics.
- `kernel`: panic path and startup sequence.
- `task`: process/task metadata foundation only; no scheduler or context switching.
- `security`: no-std account, permission, credential, and logical-session primitives. Password verifiers use Argon2id v1.3 with 19 MiB default memory cost, per-credential salts from the RDRAND provider, constant-time digest comparison, zeroizing password buffers, and caller-provided zeroized workspace.
- `services`: bounded no-std service lifecycle/dependency manager, capability-gated administrative operations, kernel-only service message broker, volatile scoped configuration, bounded log history, and account-scoped notifications.
- `storage`: bounded block-device registry, PCI storage-controller classification, MBR/GPT partition parsers, FAT32 volume operations, and mount-table/VFS path/handle contracts.
- `network`: bounded packet parsers and structures for Ethernet, IPv4, IPv6, ARP, ICMP, UDP and TCP; loopback device, route table, DHCP/DNS state, socket table and firewall rule interfaces. No physical network driver or application syscall integration is present.
- `network/hardware`: PCI network-class/vendor identification and explicit Ethernet link-capability types. Intel/Realtek/AMD/Virtio/generic controllers are architecture-prepared only; no vendor register driver or physical link claim is made. Jandy, Ruijie, and Reyee status is documented separately.
- `audio`: bounded PCM format/buffer/stream/mixer primitives, WAV PCM header parsing, device capability interfaces, gain/balance effects, account-gated recording state, sample-rate conversion, and system-sound configuration. No HDA/AC97/USB/QEMU hardware driver or codec decoder is active.
- `network/access`: connectivity evidence evaluation, captive-session lifecycle, URL/redirect validation, zeroizing credential storage, network profiles, and proxy configuration. It does not render or submit portal pages: no browser engine or HTTP/TLS probe service exists.
- `settings`: fixed-capacity system/user setting registry, validated typed values, import/export snapshots, change sequencing, Aero/Basic/Classic theme selection, category/classic control-panel models, and desktop shell application. Persistence is not yet backed by the storage filesystem.
- `cursor` and `peripherals`: bounded built-in cursor rendering, CUR/SVG parsing, cursor themes/roles and pointer settings; and fixed-capacity device lifecycle/USB class identification. No USB host controller or Bluetooth/print/camera hardware driver is implemented.

## Implemented boundaries and limitations

### Phase 15 security and update architecture

- `security::SecurityManager` centralizes firewall configuration, app permission grants, privacy preferences, security event monitoring, update management, and recovery records. These remain fixed-capacity, kernel-in-memory services.
- Authentication and sessions use the existing Argon2id account/session primitives. Password hashes never leave the private credential verifier API. Lockouts, role checks, session epochs, and capability checks are enforced by the account store.
- The network firewall is a bounded rule table. `SocketTable::bind_filtered` and `connect_filtered` reject denied inbound/outbound ports, so firewall decisions are in the software socket path. No physical NIC enforcement is claimed.
- Application package manifests validate names, entries, dependencies, payload sizes, and SHA-256 payload metadata. Ed25519 publisher verification is available for update payloads through trusted-key records. SHA-256 is integrity checking, not publisher authenticity.
- Update metadata supports AutoUpdate, MicroUpdate, GlideUpdate, and SubUpdate workflows, version validation, download resume state, verification failure states, update history, and recovery records. GlideUpdate means component-delta replacement only; no atomic filesystem or boot transaction is claimed.
- Security events are stored in a bounded ring and mirrored to the existing severity log API. Credential values and private keys are not part of event records.
- Recovery points are bounded records for package/configuration/driver restoration and safe-mode diagnosis. Real boot rollback, startup repair, secure firmware, and full-disk encryption remain unavailable.

- CPU identification uses CPUID and reports vendor, family/model/stepping, brand, logical processor count where available, and supported features. Unsupported leaves/features are not assumed.
- Exception vectors 0-31 have dedicated stubs that normalize CPU error-code/no-error-code frames. PIC vectors 32-47 have dedicated return stubs. Other vectors use a terminal fallback. The PIC starts fully masked; local interrupts remain disabled, and no handler is registered by the kernel startup path.
- PCI enumeration scans segment 0 through legacy configuration mechanism 1 and reads the standard 256-byte config space. MCFG is parsed; an ECAM accessor exists for a caller-provided mapping, but no mapping or extended config-space scan is performed.
- ACPI checks RSDP and table checksums and bounds before interpreting root, MADT, FADT, and MCFG records. It reports metadata only; APIC, ACPI power management, and interrupt overrides are not activated.
- The memory report classifies Limine map entries; physical frames are allocated only from `USABLE` ranges. Bootloader-reclaimable and device memory are not reclaimed or remapped.
- Framebuffer metadata is validated and used through an unsafe adapter that requires the Limine-provided mapping to remain writable and exclusively owned. Pixel formats with 16, 24, and 32 bits per pixel are supported. The adapter initializes the described range with volatile writes before reading pixels.
- The generic renderer supports clipped pixels, lines, outline/filled rectangles and circles, rounded rectangles, simple shadows, color conversion, alpha blending, bitmap fonts, image blits, and region copies. `SoftwareBackBuffer` provides caller-backed off-screen rendering with dirty-region presentation.
- The built-in `BasicFont` covers uppercase ASCII letters, digits, space, and selected punctuation; `BitmapFont` accepts caller-owned glyph data. TrueType font loading/rendering is not implemented.
- BMP decoding is implemented for uncompressed 24/32-bpp images. PNG and JPEG signatures can be detected, but decoding returns `UnsupportedFormat`; no image library dependency was added.
- Display refresh is unknown from current boot information, dynamic resolution changes return `Unsupported`, and multi-monitor enumeration is not implemented. `GraphicsAccelerator` is an extension interface only; the working implementation is software rendering.
- The window manager supports four simultaneous windows, each with a separate 240x136 software surface backed by the bounded kernel heap. Geometry, title-bar drag, lower-right resize, focus, Z-order, minimize, maximize, restore, close, and taskbar switching are implemented. These are kernel UI windows, not isolated user processes.
- The shell uses the existing RGB framebuffer and software renderer. Its Aero palette uses alpha blending, glossy title bars, rounded borders, and shadows. Background blur and timed animations are disabled because no accelerated compositor or timer exists. Three built-in vector wallpapers are selectable; loading user image files is not implemented.
- The application catalog contains four built-in shell apps. The launcher supports filtering, categories, recent launches, keyboard activation, and a settings shortcut. It is not connected to a filesystem, package manager, process scheduler, or user profile service.
- Explorer is integrated only into the Files app; its pointer and keyboard input are routed to that focused window without changing the desktop shell layout. No storage driver or filesystem is available, so Explorer reports unavailable storage and does not fabricate drives or file entries. The data-source interface is an extension seam, not a mounted filesystem.
- The security module provides bounded in-memory account management, salted Argon2id verification, account status/permission checks, password changes, exponential attempt delays, and lockable/expiring logical sessions. Password hashes are private and omitted from account summaries. The verifier fails closed when RDRAND is unavailable or the caller does not supply the full Argon2 workspace. The account store is volatile: it has no filesystem-backed repository and is not wired into boot or the desktop. The RDRAND path has compile coverage but no hardware/emulator validation. This is not persistent logon security.
- The current GDT, task metadata, and desktop are ring-0 only. Permission checks protect calls that explicitly use the security service; they do not isolate arbitrary kernel-mode applications. User-mode processes, syscall boundaries, a scheduler, persistent profile directories, login/lock UI, and a trusted monotonic-clock provider are not implemented. Session timeout parameters currently depend on the caller supplying monotonic milliseconds.
- The Phase 6 service manager validates descriptors, starts dependencies before dependents, stops in reverse dependency order, reports lifecycle state, and supports health checks with bounded retry backoff. It consumes caller-supplied monotonic milliseconds and is not yet instantiated by kernel boot or connected to an interactive service console.
- Service-manager administrative calls and account-scoped configuration/log reads, notification access, preference updates, and dismissal check Phase 5 account capabilities. Kernel producer/write APIs remain trusted kernel interfaces. These are kernel API checks, not process isolation: all current applications still execute in ring 0.
- IPC uses bounded messages and per-endpoint sender allowlists between registered kernel services only. It is not exposed to applications, does not transfer shared memory, and cannot provide user-space memory isolation before a scheduler, address spaces, and syscall boundary exist.
- Configuration scopes separate system, service, and user values in bounded volatile memory. There is no filesystem-backed persistence or schema registry yet. Log history is a bounded in-memory ring with optional timestamps and severity; current `kprintln!` output still writes directly to polled COM1, and durable storage/rotation are unavailable.
- Notifications support bounded history, recipient filtering, user preferences, priority, and dismissal. The notification center is not wired into the desktop renderer. The service core does not claim independent background execution: task metadata is not a scheduler, and no timer-driven monitoring loop is active.
- The storage registry validates block sizes and byte ranges before calling a `BlockDevice`. MBR parsing is signature-checked and GPT parsing validates header, entry-size, entry-count, and usable LBA ranges. Partition parsing does not read or write real disks without a hardware-backed block device.
- FAT32 mount, cluster-chain read/write, 8.3 directory operations, file create/read/delete, directory create, and free-cluster reporting use a bounded implementation and fixture disks. FAT32 LFN reconstruction, timestamps, journaling, crash recovery, and native NepOSFS remain incomplete. exFAT, ext2, and NTFS compatibility are not implemented.
- The VFS mount table normalizes absolute paths and rejects `..` mount escape, longest-prefix mount lookup, read/write handles, mount capacity, and owner checks. It does not provide persistent mounted volumes or an active Explorer data source until a real filesystem and block driver are connected.
- The PS/2 path polls the 8042 controller for translated set-1 keyboard input and optional mouse packets. It does not generate synthetic input. The PIC remains masked and local interrupts remain disabled. Controller initialization ran during the QEMU desktop boots, but keyboard/mouse event handling has not been exercised; physical devices remain unverified.
- Network, battery, and volume indicators are interfaces only and display unavailable status without a corresponding device/service. The power menu reports that system power control is unavailable; ACPI shutdown/reboot is not implemented.
- The driver framework reserves declared resources and manages driver lifecycle, but storage, USB, SATA/AHCI, and NVMe hardware drivers remain contracts only.
- The kernel enters the desktop only when a validated framebuffer and working PS/2 keyboard initialization are available. The ISO reached this path under QEMU with SeaBIOS and OVMF UEFI and emitted the expected desktop-startup message over COM1. Input behavior and graphics performance were not tested; physical hardware remains unverified.

## Deferred work

APIC/IOAPIC routing, enabling and testing interrupt delivery, timer driver, USB and storage implementations, ECAM mapping and enumeration, TrueType/PNG/JPEG decoding, dynamic display modes, GPU drivers, background blur, timed animations, multi-monitor support, SMP bring-up, reclaiming bootloader memory, heap growth, scheduler, userspace, reboot coordination, ACPI power control, and NepOS service integration remain future work.
