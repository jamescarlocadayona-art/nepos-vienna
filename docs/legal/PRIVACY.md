# NepOS Vienna Privacy Policy

**Document version:** 1.0  
**Effective date:** 2027-01-01  
**Last updated:** 2027-01-01

This policy describes the privacy behavior visible in the inspected
repository. It does not claim that a future distribution, third-party
application, or external service will behave identically.

## Data collection

The inspected core currently defines in-memory privacy preferences and
feedback reports. It does not contain a configured personal-account database,
cloud telemetry endpoint, or persistence backend. The repository cannot prove
that no additional software or third-party package collects data.

## Diagnostic and crash data

Crash rendering creates a local crash report with stop code and optional
instruction-pointer details and emits selected values to the serial console.
A diagnostic preference exists and defaults to disabled. NepOS does not
automatically transmit crash reports in the inspected implementation.

## Optional feedback

Beta feedback is enabled by default by build policy, but the implementation
keeps reports and drafts only in memory and exports an anonymous text report.
It records the trusted NepOS application name, window title, NepOS version,
and build number. No comment is sent automatically. Screenshot capture requires
explicit confirmation and is reduced to bounded BMP data. No screenshot,
comment, or report is uploaded because no feedback backend is configured.

## Update checks

The update subsystem contains in-memory discovery, download, integrity,
signature, and recovery primitives. The inspected source does not implement a
network update endpoint or prove that automatic checks occur. Any future
update check should be identifiable, configurable, and respectful of offline
mode.

## Telemetry and consent

NepOS privacy defaults are restrictive: camera, microphone, notifications,
diagnostics, and network application access are disabled in the security
manager's restrictive profile. Optional diagnostics and feedback require
clear user consent or a subsequent opt-in setting. The system must not enable
automatic screenshot or crash-report uploads.

## Storage and retention

Most settings, feedback, security events, diagnostics, and account data are
currently volatile and may be lost on reboot. No durable file or database
retention period is implemented. If persistence is added, this policy must
identify storage location, format, encryption, and retention period.

## Export and deletion

The feedback API can prepare bounded text export, but the desktop does not
currently write that export to a user-visible file. Reports and drafts can be
removed through their in-memory center APIs; restart removes volatile data.
Future export and deletion controls must cover persisted settings, logs,
diagnostics, feedback, and any third-party data subject to its provider.

## Third-party services

Third-party applications and external services may have independent data
collection. NepOS does not claim control over such services. Their privacy
terms and licenses must be presented separately.

## Offline operation

Offline use does not require network access. In the inspected implementation,
network-backed feedback submission and update delivery are not configured.
Offline operation should remain available; network features must not
silently become mandatory.

## Changes

Future collection or transmission will require an updated effective date,
clear disclosure, and appropriate consent. This policy must be synchronized
with the implemented settings and backend endpoints.

**Professional review required:** Privacy-law obligations, age restrictions,
consent models, data-subject rights, and retention requirements should be
reviewed for applicable jurisdictions.

## Change history

| Version | Date | Change |
|---|---|---|
| 1.0 | 2027-01-01 | Initial repository-aligned privacy policy |
