# NepOS Settings and Control Panel

## Implemented

- Central fixed-capacity settings registry with system/user scopes.
- Setting keys for theme, wallpaper, accent, transparency, desktop icons, taskbar, display, sound, network, cellular radio/data/roaming and preferred network settings, firewall, accessibility, timeout, timezone, and system sounds.
- Value validation for themes, wallpapers, booleans, percentages, display scale, and volume.
- Change sequence and import/export snapshots.
- Aero, Basic, and Classic theme implementations; Aero remains the default.
- Aero Settings window content listing the main system categories.
- Category and classic-icon Control Panel view types.
- Cellular Settings category with validated radio, mobile-data, roaming, preferred-SIM, network-technology, and data-warning keys.
- Fifteen classic control-panel item identifiers.
- Desktop shell integration that applies persisted theme and wallpaper values.
- Account authorization for system/user setting changes and snapshot import.

## Reference

The implementation follows the general top-level control-panel principle: system configuration is separate from application-specific options, category and classic views share the same underlying settings registry, and task flows/property sheets are preferred over duplicate configuration logic.

## Limitations

- SettingsManager is in-memory until a real filesystem-backed persistence implementation is connected.
- Display hardware controls require the existing display subsystem to expose resolution, refresh, orientation, scaling, and brightness capabilities.
- Sound controls require an initialized audio service and hardware driver.
- Network controls require active NIC, DHCP/DNS/proxy, and captive-portal services.
- Cellular settings remain bounded in-memory values until modem drivers and filesystem-backed persistence are connected.
- Storage controls require block devices and mounted volumes.
- Power controls require ACPI hardware support.
- RTC, application package, account UI, and update/recovery operations remain integrated only through the existing or future service interfaces.
