# Firmware inventory and update foundation

Phase 19 adds a bounded firmware-update core in `src/firmware.rs`. It parses
SMBIOS structure strings and UEFI ESRT entries supplied by a caller, represents
firmware inventory and signed update metadata, checks the payload SHA-256 and
Ed25519 signature, compares resource ID, hardware revision, current/target
versions, and update method, and requires authenticated system-configuration
permission plus explicit confirmation before an update can be handed to a
backend. Safety checks require known AC power, sufficient staging capacity,
and the manifest's minimum battery level for laptops. Firmware status events
can be sent through NepOS notifications without including device identifiers.

The signature covers a fixed-size, little-endian `NPFW` metadata format with a
format version byte. A signing key must already be explicitly trusted through
the existing update-key model. Firmware payload authenticity is not inferred
from a filename, source URL, or checksum alone.

## Current limitations

- NepOS does not yet obtain SMBIOS/ESRT table addresses from boot firmware or
  populate the inventory from a running machine. The parsers accept supplied
  buffers only; no BIOS/UEFI mode or hardware values have been detected.
- There is no firmware catalog client, download transport, firmware storage
  area, capsule writer, vendor tool integration, or `FirmwareUpdateBackend`
  implementation. The API can validate and schedule only through a future
  platform backend; it cannot flash firmware today.
- Update history and authorization state are bounded in-memory data. They are
  not persisted across reboot, and the post-reboot success/failure result is
  not automatically read from ESRT.
- The Settings category exposes validated firmware preference values, but no
  settings UI, automatic check/download service, or desktop confirmation
  workflow consumes them yet.
- Firmware Update Center, Firmware Detection Service, Firmware Safety
  Manager, and Firmware Recovery Manager are registered in Collection II as
  `AwaitingSubsystem`; these are catalog entries, not launchable `.napp`
  implementations.

Do not install firmware until the platform discovery path, trusted vendor
metadata/provisioning, persistent staging, explicit user confirmation UI,
reboot coordination, post-boot result handling, and a hardware-verified
recovery path are implemented and tested. A recovery-required notification is
not itself a recovery mechanism.
