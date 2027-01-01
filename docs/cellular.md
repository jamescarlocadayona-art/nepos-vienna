# NepOS Vienna Cellular Foundation

## Implemented core APIs

- Fixed-capacity modem records with explicit transport and capability metadata, reported registration state, signal bounds, operator text, and disconnect handling.
- Backend contracts for radio control, network selection, packet-data setup, SMS submission, SIM unlocking, and voice-call actions.
- Permission-gated radio, APN, mobile-data, SIM identity, private-message, and call-control APIs.
- SIM slot state, retry counters, preferred SIM selection, and one-shot PIN/PUK unlock calls. Unlock codes are passed to a backend and are not retained or retried by the manager.
- Per-SIM APN profiles with default selection, IPv4/IPv6 choice, PAP/CHAP selection, add/remove operations, and redacted credentials that are zeroized when released.
- Roaming restrictions, bounded usage counters, warning thresholds, and a cellular quick-settings snapshot with an explicit unavailable state.
- GSM 7-bit default-alphabet and UCS-2 single-message encoding with size checks.
- Bounded account-scoped message records, status tracking, deletion, and redaction of message bodies and phone numbers in `Debug` output. Message data is zeroized when deleted or dropped.
- Voice-call state transitions require a modem descriptor marked voice-capable and a backend that performs the requested operation.
- Cellular settings keys and seven Application Collection II catalog records. The seven application records explicitly remain `AwaitingSubsystem`.

## Hardware and persistence limitations

This repository currently has no cellular bus enumeration, modem driver, AT/MBIM/QMI implementation, ModemManager service, radio hardware, or verified cellular device. A modem record can only be registered by a future trusted hardware/backend integration; the current tests use in-memory state and are not modem tests.

The backend traits are integration seams, not working hardware drivers. No operator scan, network registration, mobile data connection, SMS delivery/receive, voice call, MMS, or voicemail operation is available until a compatible backend and hardware are implemented and tested. Voice support must be reported by the backend; LTE/5G data capability alone does not imply voice service.

APN and voicemail secrets are bounded, redacted, and zeroized on release, but the current implementation keeps them in RAM. NepOS has no persistent encrypted secret store yet, so credentials are not persisted and this foundation does not claim encrypted-at-rest storage. Messages and usage counters are also bounded in-memory data, not persistent history or carrier-billed usage.

The Settings category and keys use the existing bounded in-memory SettingsManager; reboot persistence is unavailable. The quick-settings snapshot is data only, not a clickable panel. No contacts database, incoming-SMS poller, call-history store, ringtone player, or user-facing dialler/messaging UI exists yet. The registered application entries communicate this explicitly rather than opening empty shells.
