# NepOS Peripheral and Cursor Integration

## Implemented

- Bounded peripheral registry with register, initialize, error, status, and remove lifecycle operations.
- USB device class identification for HID, mass storage, audio, video, printer, hub, and unknown classes.
- PS/2 keyboard/mouse integration reuses the existing controller and input decoders.
- Cursor manager with visibility, position, theme, role, and 50-200 percent scaling.
- Built-in software arrow, hand, and generic role cursors integrated above desktop content.
- Windows `.cur` directory/header parsing, bounds and hotspot validation, and 24/32/8/1-bit DIB decode scaffolding.
- Safe SVG subset parsing for dimensions, viewBox, hotspot metadata, external resource rejection, and script/event rejection.
- Cursor-related settings keys for theme, size, pointer speed, acceleration, scroll speed, handedness, and visibility.
- Aero, Classic, Modern, High Contrast, and Minimal cursor theme identifiers.

## Unsupported or unverified

- No UHCI/OHCI/EHCI/xHCI register-level controller exists.
- No USB descriptor enumeration or USB HID protocol parser exists beyond existing PS/2 input.
- No Bluetooth controller, pairing, camera, printer, scanner, game-controller, or flash-device driver exists.
- No hardware cursor acceleration, multi-monitor cursor scaling, or animation is implemented.
- SVG support validates and records a safe subset; it does not implement general SVG path/gradient rasterization.
- CUR decoding is format-tested but not physical-device or real-file validated.
- Peripheral hot-plug lifecycle tests use in-memory records, not a USB bus or QEMU.
