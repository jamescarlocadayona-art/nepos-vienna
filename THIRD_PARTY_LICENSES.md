# NepOS Vienna Third-Party License Inventory

**Document version:** 1.0  
**Effective date:** 2027-01-01  
**Last updated:** 2027-01-01

This inventory is a release-audit aid, not a guarantee of compatibility or
ownership. A final binary or ISO must be checked against its exact build inputs.
Original third-party terms control.

## Rust dependencies

The following packages are present in `Cargo.lock`. License expressions below
come from cached crate manifest metadata. The original upstream package source
must be checked before release because Cargo manifests do not always include
the full copyright holder in package metadata.

| Component | Version | Author/copyright | License | Official source | Status |
|---|---:|---|---|---|---|
| argon2 | 0.6.0 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/password-hashes | Preserve upstream LICENSE/NOTICE |
| base64ct | 1.8.3 | Not declared in manifest | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats | Preserve upstream notices |
| bitflags | 2.13.4 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags | Preserve upstream notices |
| blake2 | 0.11.0 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | Preserve upstream notices |
| block-buffer | 0.10.4 / 0.12.3 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | Preserve upstream notices |
| cfg-if | 1.0.5 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | Preserve upstream notices |
| cmov | 0.5.4 | Not declared in manifest | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | Preserve upstream notices |
| cpufeatures | 0.2.17 / 0.3.2 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils | Preserve upstream notices |
| crypto-common | 0.1.7 / 0.2.2 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | Preserve upstream notices |
| ctutils | 0.4.9 | Not declared in manifest | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | Preserve upstream notices |
| curve25519-dalek | 4.1.4 | Dalek contributors; exact holder in upstream license | BSD-3-Clause | https://github.com/dalek-cryptography/curve25519-dalek | Preserve BSD text and copyright |
| curve25519-dalek-derive | 0.1.1 | Dalek contributors | MIT/Apache-2.0 | https://github.com/dalek-cryptography/curve25519-dalek | Preserve upstream notices |
| digest | 0.10.7 / 0.11.3 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits | Preserve upstream notices |
| ed25519 | 2.2.3 | Not declared in manifest | Apache-2.0 OR MIT | https://github.com/RustCrypto/signatures | Preserve upstream notices |
| ed25519-dalek | 2.2.0 | Dalek contributors; exact holder in upstream license | BSD-3-Clause | https://github.com/dalek-cryptography/curve25519-dalek | Preserve BSD text and copyright |
| fiat-crypto | 0.2.9 | Upstream manifest/source verification required | Locked, not cached for audit | https://crates.io/crates/fiat-crypto | **Manual review** |
| generic-array | 0.14.7 | Not declared in manifest | MIT | https://github.com/fizyk20/generic-array | Preserve upstream MIT notice |
| hybrid-array | 0.4.16 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array | Preserve upstream notices |
| libc | 0.2.192 | Rust libc contributors; exact holder in upstream | Locked, upstream text required | https://github.com/rust-lang/libc | **Manual review** |
| limine Rust crate | 0.5.0 | Limine contributors; exact holder in upstream | MIT OR Apache-2.0 | https://github.com/limine-bootloader/limine-rs | Distinguish from Limine boot binaries |
| proc-macro2 | 1.0.113 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 | Preserve upstream notices |
| quote | 1.0.47 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/dtolnay/quote | Preserve upstream notices |
| rustc_version | 0.4.1 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/djc/rustc-version-rs | Preserve upstream notices |
| semver | 1.0.28 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/dtolnay/semver | Preserve upstream notices |
| sha2 | 0.10.9 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes | Preserve upstream notices |
| signature | 2.2.0 | Not declared in manifest | Apache-2.0 OR MIT | https://github.com/RustCrypto/traits | Preserve upstream notices |
| subtle | 2.6.1 | Dalek contributors; exact holder in upstream license | BSD-3-Clause | https://github.com/dalek-cryptography/subtle | Preserve BSD text and copyright |
| syn | 2.0.119 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | Preserve upstream notices |
| typenum | 1.20.1 | Not declared in manifest | MIT OR Apache-2.0 | https://github.com/paholg/typenum | Preserve upstream notices |
| unicode-ident | 1.0.27 | Unicode contributors; see upstream | MIT OR Apache-2.0 AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident | **Verify Unicode data notice** |
| version_check | 0.9.5 | Not declared in manifest | MIT/Apache-2.0 | https://github.com/SergioBenitez/version_check | Preserve upstream notices |
| zeroize | 1.9.2 | Not declared in manifest | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils | Preserve upstream notices |

The Rust toolchain and build-only host tools are not Rust dependencies in the
lock graph; they are listed separately below.

## Bootloader

| Component | Version | Author/copyright | License | Source | Redistribution conditions |
|---|---|---|---|---|---|
| Limine bootloader binaries | 8.7.0 (verified ISO build) | Limine contributors; exact holder verification required | **Unclear/manual review** | https://github.com/limine-bootloader/limine | Preserve upstream copyright and license; verify each copied BIOS/UEFI binary |
| Limine Rust protocol crate | 0.5.0 | Limine contributors | MIT OR Apache-2.0 | https://github.com/limine-bootloader/limine-rs | Dual-license notice retained with redistribution |

The repository does not include Limine source or a Limine copyright/licensing
file. Do not assume the binary and Rust crate licenses are identical. Add the
exact upstream LICENSE and NOTICE files for the selected Limine 8.x release
before binary publication.

## Fonts

| Component | Version/source | Copyright holder | License | Required attribution |
|---|---|---|---|---|
| Inter variable TTF | Font version 262210; source revision `e1d6480102fed30739fead0faee463101f892c8f` | 2020 The Inter Project Authors | SIL Open Font License 1.1 | Preserve copyright notice and OFL text; no reserved-name modification has been identified |
| Open Sans variable TTF | Font version 196805; source revision `db398e70ce14719a0c99da39fd257c0c75dfae02` | 2020 The Open Sans Project Authors | SIL Open Font License 1.1 | Preserve copyright notice and OFL text; no reserved-name modification has been identified |

Complete OFL texts are preserved in `assets/fonts/inter/OFL.txt` and
`assets/fonts/open-sans/OFL.txt`.

## Graphics, cursor and multimedia assets

| Component | Status | Author/copyright | License | Required action |
|---|---|---|---|---|
| 23 original NepOS SVG icons | Repository artwork | Copyright holder not separately verified | **Missing/project ownership unknown** | Verify ownership and explicitly license or label as project-owned |
| 13 NepOS SVG cursors | Repository artwork | Copyright holder not separately verified | **Missing/project ownership unknown** | Verify ownership and select Apache or a separate asset license |
| Wallpapers in `assets/wallpaper/` | PNG files | Exact origin and copyright status unknown | **Manual review** | Remove or obtain verified rights before release |
| AAC ringtones/message tones | 31 workspace files; not marked packaged | Attribution and license fields are null | **Unclear licensing** | Do not distribute until rights and license are documented |
| BMP/WAV decoder implementations | Project source | Project ownership not verified | Apache-2.0 applicability pending holder verification | Apply project license only to original code |

No automatic screenshot upload or remote multimedia service is implemented.

## Applications and packages

Ten `assets/packages/*.npkg` files are metadata records; their payload fields
are zero bytes. Their publisher field says "NepOS Vienna". This is not proof
of an external or project copyright holder. **Manual review required** before
claiming that the package catalog or future payloads are original third-party
software.

The source's collection catalog is a NepOS registry of implemented APIs and
interface-only entries. It does not establish a license for third-party
applications.

## Drivers

The repository implements software and limited hardware discovery foundations
for PS/2, PCI, AHCI, VirtIO, network, framebuffer, ACPI, cellular and other
interfaces. No separately bundled proprietary driver binary is identified.
Firmware/BIOS blobs, physical NIC firmware, GPU firmware, USB device
firmware, and machine-specific files are not currently verified. **Do not
redistribute an unverified proprietary firmware image.**

## Build and test tools

| Component | Use | License status |
|---|---|---|
| xorriso | ISO creation | GPL family build tool; do not confuse build-tool licensing with NepOS code |
| GNU Limine utility | BIOS installation | Verify exact Limine release license |
| QEMU 8.2.2 / SeaBIOS / OVMF | Testing only | Not vendored; verify before separate redistribution |
| Python tools in `tools/` | Initramfs/tests | Project-owned status pending holder verification |

## GNU Bash planned port

The repository documents a future GNU Bash 5.3 port, but it is not included.
No Bash source or executable is in the distribution inventory. If added,
GPL-3.0-or-later source corresponding to the binary must be provided and
GPL copyright notices preserved.

## Organized license texts

- Apache-2.0: `licenses/APACHE-2.0.txt`
- MIT: `licenses/MIT.txt`
- BSD-3-Clause: `licenses/BSD-3-Clause.txt`
- SIL OFL 1.1: also preserved in each font directory
- Unicode: upstream package and Unicode 3.0 notice require manual audit

## Missing, incompatible or unclear items

1. The NepOS copyright holder has not been independently verified.
2. Limine binary source/license for the exact 8.7.0 build is missing.
3. Exact Rust upstream copyright and NOTICE files are not vendored.
4. Fiat-crypto and libc require source-manifest and package-license verification.
5. Wallpapers and AAC tones have unknown provenance and rights.
6. SVG icons/cursors have no separately documented asset license.
7. `.npkg` entries and future payloads need license declarations.
8. Unicode 3.0 bundled data notice must be included if redistributed data is used.

## License notice maintenance

Final binary builds must generate or preserve third-party notices from the
exact dependency graph. Cargo dependencies can change without this static
document changing. Update this file, the lock audit, and `licenses/` whenever
dependencies or bundled assets change.
