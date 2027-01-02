# NepOS Peripheral and Cursor Integration

## Implemented

- Bounded peripheral registry with register, initialize, error, status, and remove lifecycle operations.
- USB device class identification for HID, mass storage, audio, video, printer, hub, and unknown classes.
- xHCI USB Mass Storage BOT support for one directly connected storage device per controller; QEMU BIOS/UEFI sector write, flush, readback, and persistence verification.
- PS/2 keyboard/mouse integration reuses the existing controller and input decoders.
- Cursor manager with visibility, position, theme, role, and 50-200 percent scaling.
- Built-in software arrow, hand, and generic role cursors integrated above desktop content.
- Windows `.cur` directory/header parsing, bounds and hotspot validation, and 24/32/8/1-bit DIB decode scaffolding.
- Safe SVG subset parsing for dimensions, viewBox, hotspot metadata, external resource rejection, and script/event rejection.
- Cursor-related settings keys for theme, size, pointer speed, acceleration, scroll speed, handedness, and visibility.
- Aero, Classic, Modern, High Contrast, and Minimal cursor theme identifiers.

## Unsupported or unverified

- A polling xHCI driver enumerates one directly connected mass-storage device; hub support and hot-plug re-enumeration are unavailable.
- USB HID protocol support is not implemented; keyboard and mouse input still use the existing PS/2 path.
- No Bluetooth controller, pairing, camera, printer, scanner, or game-controller driver exists.
- No hardware cursor acceleration, multi-monitor cursor scaling, or animation is implemented.
- SVG support validates and records a safe subset; it does not implement general SVG path/gradient rasterization.
- CUR decoding is format-tested but not physical-device or real-file validated.
- Peripheral hot-plug lifecycle tests use in-memory records, not a USB bus or QEMU.
