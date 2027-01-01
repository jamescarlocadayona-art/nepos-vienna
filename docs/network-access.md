# NepOS Network Access and Captive Portals

## Implemented

- Central `NetworkAccessManager` connectivity state machine.
- Evidence-based state evaluation for internet, no internet, captive portal, authentication, and network unavailable.
- Captive portal session lifecycle: detected, opening, authenticating, authenticated, failed, expired, and closed.
- Restricted portal URL validation and same/cross-host confirmation.
- Portal browser capability reporting. Browser engines are not implemented.
- Session expiration and clock rollback checks.
- Zeroizing bounded credential buffers.
- Network profile storage with account authorization, proxy configuration, static IPv4 metadata, and credential-saving flags.
- Manual proxy and PAC/System mode representations. PAC execution is not implemented.
- Piso/Vendo compatibility is browser-workflow only. No vendor-specific portal API or payment bypass exists.

## Security boundaries

- Credential values are never formatted by the credential buffer.
- Credentials and vouchers must be supplied only through a future isolated portal browser or trusted UI.
- HTTPS certificate status is represented and must remain verified; no TLS disablement or certificate bypass exists.
- Cross-host redirects require explicit confirmation.
- The network manager does not automatically reuse credentials between networks.
- HTTP/DNS probe evidence is insufficient by itself; internet state requires verified HTTP/TLS evidence or a tested service-specific probe.

## Limitations

- No browser engine or webview is present, so an actual captive portal cannot be rendered.
- No HTTP client/TLS stack or real DNS/HTTP probe transport is active.
- No local captive portal server or physical Wi-Fi test was performed.
- DHCP lease data, latency, packet-loss probes, and update-download gating require the missing process and network runtime integrations.
- Enterprise WPA2/WPA3 authentication and proxy credential storage require verified Wi-Fi and cryptographic implementations.
