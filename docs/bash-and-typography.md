# Bash and typography integration status

This document describes what is implemented and what remains unavailable. A
Terminal window does not imply a running Bash process; the fonts are loaded and
rendered by the desktop engine, although visual QEMU verification has not yet
been performed.

## Bash

- **Requested version:** GNU Bash 5.3 is the upstream stable version selected
  for future porting. Bash is not built, bundled, or executable in the current
  system.
- **Target:** the kernel is built for `x86_64-unknown-none`. This target does not
  provide a Linux ABI, libc, POSIX syscall layer, or userspace loader.
- **Integration foundation:** `shell::BashInvocation` carries an executable,
  arguments, environment variables, working directory, and standard input.
  `BashRuntime` fails explicitly with `RuntimeUnavailable`; it does not fake
  command execution or successful exit codes. The GUI Terminal has editable
  command input, bounded command history, backspace, and history navigation.
- **Unsupported today:** real command execution/output/error streams, Bash
  arguments and environment delivery, `cd`, redirection, pipelines, startup
  files, `.sh` scripts, process isolation, permissions, and multiple shell
  processes. The Terminal reports that the command was not executed.
- **Intended paths:** `/usr/bin/bash`, `/etc/bash.bashrc`, and `~/.bashrc`.
  These are documented integration targets only; the filesystem does not
  currently provide them. `.sh` is the intended script extension.
- **Security:** the current terminal cannot execute commands, so it cannot
  access protected files. This is not a substitute for authorization: all
  current applications execute in ring 0, and account checks do not isolate
  arbitrary kernel code.
- **Version and license:** port GNU Bash 5.3 source (upstream release listing:
  <https://ftp.gnu.org/gnu/bash/>) under GPL-3.0-or-later,
  preserve its copyright and license notices, and provide corresponding source
  as required for distributed binaries. No Bash source or binary is included.

A real port still needs a userspace ABI and syscall layer, ELF loader, process
and address-space isolation, scheduler/context switching, file descriptors,
TTY/PTY semantics, filesystem-backed executable/config files, permissions
enforced at the process boundary, and a compatible C/POSIX runtime. NepOS must
not advertise GNU/Linux binary compatibility unless those interfaces are
implemented and tested.

## Fonts

- **Bundled files:** Inter variable TrueType (font version `262210`) and Open
  Sans variable TrueType (font version `196805`), with `opsz`/`wdth` and `wght`
  axes as present in each upstream file. The primary source revisions, exact
  paths, and file hashes are tracked in [`assets/fonts/README.md`](../assets/fonts/README.md).
- **Licenses:** each family directory includes the complete SIL Open Font
  License 1.1 (`OFL.txt`) and upstream attribution. The font files are
  unmodified. Inter is copyright The Inter Project Authors; Open Sans is
  copyright The Open Sans Project Authors.
- **Engine:** `graphics::font_manager::FontManager` embeds the two TTF files
  into the kernel image, validates them with `ttf-parser` 0.25.1, and retains
  the borrowed static font data. It requires no filesystem, userspace service,
  or host font service. `ttf-parser` is built without `std`, with variable-font
  and OpenType layout parsing enabled; `ab_glyph_rasterizer` 0.1.10 is built
  without `std` and uses `libm`.
- **Rendering:** the renderer reads the cmap, horizontal advances, side
  bearings, ascender/descender/line-gap metrics, glyph outlines, and legacy
  horizontal `kern` pairs. TrueType outlines (including variable `gvar`
  outlines) are rasterized into grayscale coverage and alpha blended by the
  existing framebuffer drawing path. Text is measured with actual advances
  and kerning, clipped through the normal raster target, and cached in a
  bounded LRU-like glyph cache (128 entries / 32 KiB). The rasterizer reuses a
  64x64 coverage buffer. CFF/CFF2 parsing is provided by the parser, but only
  the bundled TrueType outlines are exercised by the current tests.
- **Variable axes:** the manager reads axis metadata from each font rather
  than assuming axis availability. It maps Regular/Medium/Semibold/Bold to
  `wght`, uses `wdth=100` when a `wdth` axis exists, and sets `opsz` to the
  current pixel size when available. Other axes retain their font defaults.
- **Fallback and configuration:** Aero/Basic modern themes prefer Inter, then
  Open Sans, then BasicFont; Classic prefers Open Sans, then Inter, then
  BasicFont. Missing/malformed bundled faces are omitted during registration
  and the next available face is used. Missing characters follow the same
  fallback chain, then render the BasicFont replacement glyph. The Settings
  window exposes family selection, text scale (80-120%), weight, preview, and
  restore-default controls. Values are held by the existing in-memory
  `SettingsManager`; this build has no persistent settings backend, so these
  choices do not survive reboot.
- **Desktop migration:** shared font-manager rendering is used by desktop
  icons, taskbar and notification text, Start menu, window titles and controls,
  Settings, Explorer, Terminal, feedback dialogs, and the beta watermark. The
  application surface templates also use the selected font. BasicFont remains
  the verified early-boot/crash/recovery renderer and final fallback.
- **Limits:** this is glyph-level rendering, not full text shaping. GSUB
  substitutions, GPOS pair positioning/mark attachment, bidirectional text,
  grapheme composition, and script shaping (for example Arabic or Indic) are
  not implemented. Legacy `kern` pairs are honored when present. Unicode
  characters use cmap fallback where a bundled font has a glyph; a missing
  character safely becomes the BasicFont question-mark glyph. No claim is made
  that every Unicode block is covered.

### Verification

Validated with the provisioned Rust 1.101.0 toolchain:

- `make test`: **220 passed**; deterministic initramfs checks passed.
- `make build`: release kernel build passed.
- `rustfmt --edition 2021 --check` on the touched Rust files: passed.
- Font tests exercise bundled-face parsing, `wght` axis metadata, family
  selection including available `opsz`/`wdth` axes, missing-font fallback,
  Latin Extended lookup, unsupported-character fallback, variable-weight
  outline changes, scaled metrics, antialiased glyph rasterization, cache
  reuse, and malformed-font rejection. Settings tests cover family, scale,
  weight, and restoring defaults.
- Unit framebuffer tests verify antialiased glyph rasterization for Inter and
  Open Sans, the latter selected by the Classic theme. Desktop rendering code
  selects Inter for Aero/Basic and Open Sans for Classic.
- Current-source BIOS and UEFI boots both reached the desktop-started serial
  marker in QEMU using a temporary ISO with the release kernel's SHA-256
  verified against the ISO payload. This confirms boot to desktop startup, not
  screenshot-level visual inspection. The normal ISO target and AHCI runner
  were unavailable because the Limine installer executable is missing and
  `LIMINE_DIR` is unset.
- Workspace-wide `cargo fmt --all -- --check` reports pre-existing formatting
  differences across multiple files, including untouched files; the changed
  Rust files pass the targeted formatting check.

The Bash status above is unchanged: the terminal cannot execute commands until
the process model, userspace ABI, syscall layer, and executable runtime exist.
