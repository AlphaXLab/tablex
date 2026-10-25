# macOS title bar and app menu name

## Desired look (TablePlus-style)

- No separate opaque title-bar row
- Traffic lights vertically centered in our 40pt toolbar, at the left
- Toolbar fully visible (egui content starts at `y = 0`)
- Menu bar application name reads **TableX**

## What egui-winit 0.37 / winit 0.30 already do

`ViewportBuilder::with_titlebar_shown(false)` maps to winit
`with_titlebar_transparent(true)`, which at window creation sets:

- `NSWindow.titlebarAppearsTransparent = YES`
- `NSWindow.titleVisibility = NSWindowTitleHidden` (via `with_title_shown(false)`)
- `NSFullSizeContentViewWindowMask` (via `with_fullsize_content_view(true)`)

`eframe::Frame::set_traffic_lights_position` recenters the buttons in our toolbar
every frame (AppKit resets them on layout).

## Why that was not enough on macOS 26 Tahoe

`fullsize_content_view` took effect (content drew under the chrome), but Tahoe still
paints an opaque `NSTitlebarBackgroundView` / glass fill. The 40pt toolbar sat
**behind** that row and looked clipped.

`apps/tablex/src/macos.rs` re-applies the transparent flags every frame and, matching
Ghostty’s Tahoe path, hides the private titlebar background / glass views and clears
the `NSTitlebarView` layer. On Ventura–Sequoia it hides the titlebar
`NSVisualEffectView` material instead.

## App menu name

| How you launch | Bold menu-bar name |
| --- | --- |
| `TableX.app` (`CFBundleName` / `CFBundleDisplayName` = `TableX` in `apps/tablex/Info.plist`) | **TableX** |
| Release `.dmg` / `.app` from packaging | **TableX** |
| Bare `target/release/tablex` or `cargo run` | Usually **tablex** (executable basename). `NSProcessInfo.setProcessName` does **not** change it on recent macOS. We retitle the first main-menu item after muda installs it; that may stick on some versions but is not reliable on Tahoe. |

**Dev recommendation:** use `scripts/run-mac.sh`, which builds a thin `TableX.app` and opens it so the menu bar matches production.

## Verify on a Mac

```bash
./scripts/mac-verify-titlebar.sh
```

That builds the release binary and a `.app`, launches each, and writes
`screencapture -l <windowid>` PNGs under `target/mac-verify/`. Check that the `.app`
shot has no opaque title-bar strip and that the menu bar says TableX.
