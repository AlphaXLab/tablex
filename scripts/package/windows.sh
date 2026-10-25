#!/usr/bin/env bash
# Package Windows x86_64 tablex.exe (winres .ico already embedded) into a zip.
# Intended for GitHub Actions windows-latest (Git Bash) or a local MSYS shell.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

VERSION="${VERSION:?VERSION is required}"
OUT_DIR="${OUT_DIR:-dist}"
TARGET_DIR="${TARGET_DIR:-target}"
BIN_NAME="tablex.exe"
ARCH="x64"

mkdir -p "$OUT_DIR"
echo "==> building x86_64-pc-windows-msvc"
cargo build --release -p tablex --target x86_64-pc-windows-msvc

STAGE="$OUT_DIR/TableX-${VERSION}-windows-${ARCH}"
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp "$TARGET_DIR/x86_64-pc-windows-msvc/release/$BIN_NAME" "$STAGE/$BIN_NAME"
cp assets/icons/TableX.ico "$STAGE/TableX.ico" 2>/dev/null || true
cat > "$STAGE/README.txt" <<EOF
TableX ${VERSION} (Windows x64)

Double-click tablex.exe to launch. The app icon is embedded in the executable.
EOF

ZIP="$OUT_DIR/TableX-${VERSION}-windows-${ARCH}.zip"
rm -f "$ZIP"
if command -v powershell.exe >/dev/null 2>&1; then
  powershell.exe -NoProfile -Command \
    "Compress-Archive -Path '$STAGE\\*' -DestinationPath '$ZIP' -Force"
elif command -v zip >/dev/null 2>&1; then
  (cd "$OUT_DIR" && zip -r "$(basename "$ZIP")" "$(basename "$STAGE")")
else
  echo "error: need powershell Compress-Archive or zip" >&2
  exit 1
fi
rm -rf "$STAGE"
ls -lh "$ZIP"
echo "windows packaging done"
