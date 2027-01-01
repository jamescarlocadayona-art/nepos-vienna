# NepOS Feedback System

The desktop feedback control is available only for windows backed by the trusted
NepOS `AppId` registry. It is not injected into external applications.
`NEPOS_BUILD_CHANNEL=beta` enables feedback by default; other channels start
disabled. The Settings app has a Window Feedback toggle. An authenticated
profile API can also read or set `SettingKey::FeedbackEnabled`. Like the
existing settings store, the current shell preference is volatile.

The dialog supports bug reports, feature suggestions, UI/design feedback,
performance feedback, and general comments. It records the registered app,
window title, NepOS version, and build number from centralized build metadata.
Reports are anonymous. Comments are limited to 512 bytes.

Screenshot capture is opt-in: the user must choose the attachment control and
confirm the privacy prompt. Captures are reduced to at most 96x54 pixels and
15,606 BMP bytes. There is no automatic capture or upload.

## Current implementation limits

- Reports and drafts are bounded in-memory collections (four reports and two
  drafts) and are lost on restart. The current storage/VFS integration does not
  provide a durable feedback destination.
- The Feedback Center can review reports and drafts and prepare a bounded text
  export through its API. The desktop currently does not write that export to a
  file because the VFS does not expose a writable user-data path to the shell.
- `FeedbackBackend` is an API extension point only. No endpoint, email
  transport, network submission, or backend configuration is present; reports
  are saved locally and no mail is sent.
- Screenshot attachments are retained in local report memory but are not yet
  shown in a visual preview or persisted to disk.

Do not treat the current in-memory report status as durable storage or as proof
that a remote service received anything.
