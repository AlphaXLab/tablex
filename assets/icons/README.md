# TableX logo — final (Concept A "Grid X")

A 5x5 data grid in which the selected cells form an X; teal centre cell = the active cell; tinted header row = table header.

## Palette
| Role | Hex |
|---|---|
| Squircle gradient top → bottom | #2E3038 → #1A1B20 |
| Grid cells (dark) | #3A3E48 |
| Header row (dark) | #4B5468 |
| X cells / wordmark text on dark | #F4F6F9 |
| Teal accent (dark bg) | #2DD4BF |
| On light bg: X cells / text | #1E2026 / #16181D |
| On light bg: cells / header | #E3E6EC / #C9D0DC |
| On light bg: teal cell / "X" letter | #14B8A6 / #0F9F8F |
| Wordmark dark background | #17181C |

Font: Inter SemiBold (Inter variable, wght 640, opsz 32), converted to outlines (no font dependency). The "X" in the wordmark is set in teal.

## Files
- appicon.svg: master macOS icon (1024 canvas, 824 px squircle body, Big Sur grid); appicon-1024.png (transparent outside the squircle)
- svg/appicon-16|24|32|48|64.svg: hand-tuned small sizes, pixel-snapped
  - 16: 3x3 grid, 3 px cells, no header row
  - 24: 3x3 grid, 4 px cells
  - 32: 5x5 grid, 4 px cells, no header row
  - 48/64: 5x5 grid with header row, integer cells
- TableX.iconset/: icon_16x16 … icon_512x512@2x (16 and 16@2x/32 and 32@2x use the hand-tuned art)
- TableX.icns: built with icnsutil (PNG-based ic04/ic05/ic07–ic14 + TOC; validated with `icnsutil test`)
- TableX.ico: Windows icon with 16, 24, 32, 48, 64, 128 and 256 px frames (all hand-tuned up to 64)
- linux/tablex-{16,24,32,48,64,128,256,512}.png: window/hicolor icons
- favicon.svg (32-px grid art), favicon-32.png, favicon.ico (16/32/48)
- mark.svg (for light bg), mark-on-dark.svg: mark only, transparent
- wordmark-dark.svg/.png, wordmark-light.svg/.png (with background); wordmark-*-transparent.svg/.png
- preview.png: overview sheet
- src/: generators (build.py builds everything; preview.py builds the preview)

Rebuild: `python3 src/build.py && python3 src/preview.py` (needs cairosvg, fonttools, uharfbuzz, shapely, pillow, icnsutil).

## App packaging
- **Runtime / Dock** (`cargo run`): `apps/tablex` loads `tablex-512.png` (fallback `tablex-256.png`) via `ViewportBuilder::with_icon`.
- **macOS**: `TableX.icns` + PNG sizes listed in `apps/tablex` `[package.metadata.bundle]`.
- **Windows**: `TableX.ico` embedded by `apps/tablex/build.rs` (`winres`, Windows-only).
- **Linux**: `tablex.desktop` plus `linux/tablex-*.png` for hicolor / packagers; welcome UI uses the 256 PNG texture.
