#!/usr/bin/env bash
# Build (if needed) and launch TableX as a real .app so the menu bar reads "TableX".
# Bare `cargo run` / `./target/release/TableX` also uses "TableX" from the binary name.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

PROFILE="${PROFILE:-release}"
OUT_DIR="${OUT_DIR:-target/mac-run}"
APP="$OUT_DIR/TableX.app"
BIN_SRC="target/$PROFILE/TableX"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "scripts/run-mac.sh must run on macOS" >&2
  exit 1
fi

echo "==> cargo build --$PROFILE -p tablex"
if [[ "$PROFILE" == "release" ]]; then
  cargo build --release -p tablex
else
  cargo build -p tablex
  BIN_SRC="target/debug/TableX"
fi

echo "==> assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp apps/tablex/Info.plist "$APP/Contents/Info.plist"
cp "$BIN_SRC" "$APP/Contents/MacOS/TableX"
chmod +x "$APP/Contents/MacOS/TableX"
if [[ -f assets/icons/TableX.icns ]]; then
  cp assets/icons/TableX.icns "$APP/Contents/Resources/AppIcon.icns"
fi
printf 'APPL????' > "$APP/Contents/PkgInfo"

echo "==> open $APP"
exec open "$APP"
