# NepOS Phase 16 assets and integration

## Visual asset directories

- `assets/icons/`: 23 original self-contained application SVGs.
- `assets/wallpaper/`: repository PNG assets and `metadata.json`.
- `assets/wallpapers/`, `assets/sounds/`, `assets/themes/`, `assets/fonts/`, `assets/cursors/`: reserved integration directories for assets that exist in later implementation phases.
- Existing wallpaper PNG files are detected as assets, but NepOS currently decodes only uncompressed 24/32-bpp BMP images. PNG display remains unsupported by the image decoder.

## Icon specification

Application SVGs use a `0 0 64 64` viewBox, transparent backgrounds, gradients, and rounded Aero-inspired shapes. No script, event, external URL, or embedded remote resource is permitted. SVG loading is not yet implemented in the renderer; the Rust asset registry and validation API prepare metadata and reject unsafe SVG content.

## Wallpaper Manager

`desktop::wallpaper::WallpaperManager` tracks the current account-scoped wallpaper and bounded history. `WallpaperFit` supports Fit, Fill, Stretch, Center, and Tile. Apply and restore operations are exposed through existing account capabilities. Persistence and real PNG/BMP filesystem loading remain limited by the current storage and image decoder.

## NepOS Spotlight

`spotlight::SpotlightManager` provides bounded cache metadata, duplicate suppression, size and resolution validation, manual approval, and rotation interval configuration. It does not perform network discovery until a provider adapter and API configuration are available. Legitimate future adapters include Unsplash, Wikimedia Commons, and NASA; providers require documented terms, attribution, optional API configuration, and no embedded secrets.

Spotlight downloads must remain user-controlled. Automatic replacement is disabled unless Spotlight mode is explicitly enabled. Failed, offline, cancelled, duplicate, oversize, and unapproved requests return explicit states.

## Known limitations

- No remote HTTP provider implementation or API secrets are included.
- PNG/JPEG/WebP decoding is not implemented beyond format detection.
- SVG renderer integration is prepared but not active.
- Multiple-monitor wallpaper state and persistent settings require storage-service integration.
- Desktop boot, QEMU, QEMU input, physical storage/network/audio, and hardware compatibility remain external validation work.
