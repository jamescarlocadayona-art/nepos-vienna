# NepOS bundled fonts

These are unmodified variable TrueType files from the Google Fonts repository:

| Family | File | OpenType font version | Axes | Source revision |
|---|---|---:|---|---|
| Inter | `inter/Inter[opsz,wght].ttf` | 262210 | `opsz`, `wght` | `e1d6480102fed30739fead0faee463101f892c8f` |
| Open Sans | `open-sans/OpenSans[wdth,wght].ttf` | 196805 | `wdth`, `wght` | `db398e70ce14719a0c99da39fd257c0c75dfae02` |

SHA-256:

- Inter: `29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031`
- Open Sans: `36643644f318a812aab2d2ed3bb98f8cf0872527f835fe9398d95fe6b9adb878`

Font files and their complete SIL Open Font License 1.1 texts are kept together
in each family directory. The source files are not modified. The variable weight
axis includes regular, medium, semibold, and bold values. The kernel font
manager loads these bundled files directly from the image and rasterizes their
glyph outlines; no filesystem font service is required. See
[`docs/bash-and-typography.md`](../../docs/bash-and-typography.md) for runtime
architecture, fallback policy, supported rendering features, and limitations.
