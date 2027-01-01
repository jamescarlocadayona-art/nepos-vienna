# NepOS Vienna Application Collection II

## Catalog

Collection II registers 100 applications across personalization, communication, security, file, education, business, creative, hardware, and game categories. Status values distinguish implemented Rust APIs, existing-subsystem interfaces, and work awaiting a real device or network transport.

Desktop launchable variants include Theme Studio, Password Vault, Calculator, Sudoku, Vector, Finance, Periodic Table, Hardware Diagnostics, and Game Center. They reuse the existing bounded window manager and Aero surface rendering.

## Implemented foundations

- Exact cents-based money, configurable tax basis points, and expense reporting.
- Offline periodic-table records for Hydrogen through Copper.
- SHA-256 file checksum and duplicate comparison helpers.
- Sudoku row, column, and 3x3 box validation plus solving.
- 100-entry searchable application catalog.
- 10 optional package records in `assets/packages/`.

## Package packs

Essentials, Accessibility, MediaPack, CreativePack, EducationPack, BusinessPack, SecurityPack, NetworkPack, GamePack, and DeveloperPack are represented as `.npkg` metadata. They are optional package metadata and not claims of installed executable payloads.

## Explicit limitations

Communication, PDF, codec, Bluetooth, battery, and online-provider applications depend on missing hardware, network protocols, or decoder implementations. The catalog marks these states explicitly. Security interfaces do not claim encryption or secure deletion until a real storage backend is integrated. Financial tax calculations use caller-provided basis points and do not represent a country-specific tax system.
