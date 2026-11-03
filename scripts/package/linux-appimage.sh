#!/usr/bin/env bash
# Build dist/TableX-<version>-x86_64.AppImage from an already-built release binary.
#
#   BIN=target/x86_64-unknown-linux-gnu/release/tablex scripts/package/linux-appimage.sh
#
# Uses the official appimagetool (downloaded once into .cache/ unless
# APPIMAGETOOL points at one). Its type-2 static runtime does not need libfuse2.
# On first run TableX registers a per-user launcher whose Exec is the
# AppImage file ($APPIMAGE), so the dock shows the TableX logo.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

VERSION="${VERSION:-$(scripts/version.sh get)}"
OUT_DIR="${OUT_DIR:-dist}"
BIN="${BIN:-${TARGET_DIR:-target}/x86_64-unknown-linux-gnu/release/tablex}"
[[ -x "$BIN" ]] || { echo "linux-appimage: binary not found: $BIN" >&2; exit 1; }

TOOL="${APPIMAGETOOL:-$ROOT/.cache/appimagetool-x86_64.AppImage}"
if [[ ! -x "$TOOL" ]]; then
  mkdir -p "$(dirname "$TOOL")"
  echo "==> downloading appimagetool"
  curl -fsSL -o "$TOOL" \
    https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$TOOL"
fi

APPDIR="$OUT_DIR/TableX.AppDir"
rm -rf "$APPDIR"
install -d "$APPDIR/usr/bin" "$APPDIR/usr/share/applications"
install -m 0755 "$BIN" "$APPDIR/usr/bin/tablex"
strip --strip-unneeded "$APPDIR/usr/bin/tablex" 2>/dev/null || true

# Exec=tablex inside the AppImage; TableX writes the real per-user launcher.
cp assets/icons/tablex.desktop "$APPDIR/tablex.desktop"
cp assets/icons/tablex.desktop "$APPDIR/usr/share/applications/tablex.desktop"
install -m 0644 assets/icons/linux/tablex-256.png "$APPDIR/tablex.png"
ln -sf tablex.png "$APPDIR/.DirIcon"
for size in 16 24 32 48 64 128 256 512; do
  install -d "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps"
  install -m 0644 "assets/icons/linux/tablex-${size}.png" \
    "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/tablex.png"
done

cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/tablex" "$@"
APPRUN
chmod 0755 "$APPDIR/AppRun"

OUT="$OUT_DIR/TableX-${VERSION}-x86_64.AppImage"
rm -f "$OUT"
# --appimage-extract-and-run: works on builders without FUSE (CI containers).
ARCH=x86_64 "$TOOL" --appimage-extract-and-run --no-appstream "$APPDIR" "$OUT"
chmod +x "$OUT"
rm -rf "$APPDIR"
ls -lh "$OUT"
echo "AppImage packaging done"
