# Bash and typography integration status

This document describes what is implemented and what remains unavailable. The
presence of a Terminal window or font asset does not imply a running Bash
process or TrueType desktop rendering.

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
- **Configuration policy:** Aero/Basic modern themes prefer Inter, then Open
  Sans, then the bitmap system-safe font. Classic prefers Open Sans, then
  Inter, then the system-safe font. `FontProfile` exposes this order;
  `FontManager` validates SFNT headers, registers family/weight data, and
  resolves available registrations.
- **Renderer status:** the desktop still draws with `BasicFont`; no system app
  currently rasterizes the bundled TrueType files. `SystemFont` provides a
  bitmap fallback glyph for missing characters, but TrueType family/weight
  selection, font loading from the filesystem, shaping, Unicode coverage,
  scaling, and glyph caching are not integrated. Therefore Inter is not yet
  verified as the modern desktop font, and Open Sans is not yet verified in
  Classic mode.

### Verification

Validated with Rust 1.101.0:

- `cargo test --locked --lib --target x86_64-unknown-linux-gnu`: **217 passed**.
- `cargo build --locked --release --target x86_64-unknown-none`: **passed**.
- Rust formatting checks passed for changed Rust modules. The workspace-wide
  `cargo fmt --all -- --check` reports existing formatting differences in
  unrelated files such as `src/applications.rs`; those were not reformatted.
- FontTools metadata inspection via `fc-scan` confirmed both family names,
  variable-weight styles, and the OpenType version numbers listed above.
- Unit tests cover the configured fallback order, registration/header
  validation, and safe glyph fallback. They do not prove that bundled fonts
  render. Terminal tests cover input, history, rendering, and the explicit
  unavailable-runtime error; they do not prove Bash command execution.
