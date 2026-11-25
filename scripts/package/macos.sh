#!/usr/bin/env bash
# Build a universal TableX.app and wrap it in a .dmg (+ .zip).
# Env: VERSION (required), OUT_DIR (default: dist), TARGET_DIR (default: target)
# Optional secrets for later: APPLE_CERTIFICATE / APPLE_CERTIFICATE_PASSWORD /
# APPLE_SIGNING_IDENTITY / APPLE_TEAM_ID / APPLE_NOTARY_PROFILE — skipped when unset.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

VERSION="${VERSION:?VERSION is required}"
OUT_DIR="${OUT_DIR:-dist}"
TARGET_DIR="${TARGET_DIR:-target}"
APP_NAME="TableX"
BUNDLE_ID="com.alphaxlab.tablex"
BIN_NAME="TableX"

mkdir -p "$OUT_DIR"
APP="$OUT_DIR/$APP_NAME.app"
rm -rf "$APP"

echo "==> building release binary"
if rustc --print target-list | grep -q "aarch64-apple-darwin" && rustc --print target-list | grep -q "x86_64-apple-darwin"; then
  cargo build --release -p tablex --target aarch64-apple-darwin 2>/dev/null || cargo build --release -p tablex
  cargo build --release -p tablex --target x86_64-apple-darwin 2>/dev/null || true
else
  cargo build --release -p tablex
fi

ARM="$TARGET_DIR/aarch64-apple-darwin/release/$BIN_NAME"
INTEL="$TARGET_DIR/x86_64-apple-darwin/release/$BIN_NAME"
NATIVE="$TARGET_DIR/release/$BIN_NAME"
UNI="$OUT_DIR/${BIN_NAME}-universal"

if [[ -f "$ARM" && -f "$INTEL" ]]; then
  echo "==> lipo universal binary"
  lipo -create -output "$UNI" "$ARM" "$INTEL"
elif [[ -f "$ARM" ]]; then
  cp "$ARM" "$UNI"
elif [[ -f "$NATIVE" ]]; then
  cp "$NATIVE" "$UNI"
else
  echo "error: release binary not found"
  exit 1
fi
chmod +x "$UNI"

echo "==> assembling $APP_NAME.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
# Stamp version into a copy of Info.plist.
python3 - "$VERSION" "$APP/Contents/Info.plist" <<'PY'
import pathlib, re, sys
version, dest = sys.argv[1], pathlib.Path(sys.argv[2])
text = pathlib.Path("apps/tablex/Info.plist").read_text(encoding="utf-8")
for key in ("CFBundleShortVersionString", "CFBundleVersion"):
    text, n = re.subn(
        rf"(<key>{key}</key>\s*<string>)[^<]*(</string>)",
        rf"\g<1>{version}\g<2>",
        text,
        count=1,
    )
    if n != 1:
        raise SystemExit(f"missing {key}")
dest.write_text(text, encoding="utf-8")
PY
cp "$UNI" "$APP/Contents/MacOS/$BIN_NAME"
cp assets/icons/TableX.icns "$APP/Contents/Resources/AppIcon.icns"
# Prefer icns basename without extension for CFBundleIconFile.
cat > "$APP/Contents/PkgInfo" <<'EOF'
APPL????
EOF

if [[ -n "${APPLE_CERTIFICATE:-}" && -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "==> codesigning (secrets present)"
  # Placeholder for future: import cert into a temporary keychain, then:
  # codesign --deep --force --options runtime --sign "$APPLE_SIGNING_IDENTITY" "$APP"
  # if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
  #   xcrun notarytool submit ... --keychain-profile "$APPLE_NOTARY_PROFILE"
  # fi
  echo "note: codesign/notarization hooks are reserved; unsigned build continues"
else
  echo "==> skipping codesign (APPLE_CERTIFICATE / APPLE_SIGNING_IDENTITY not set)"
fi

DMG="$OUT_DIR/TableX-${VERSION}-macos-universal.dmg"
ZIP="$OUT_DIR/TableX-${VERSION}-macos-universal.zip"
rm -f "$DMG" "$ZIP"

echo "==> creating DMG"
STAGE="$OUT_DIR/dmg-stage"
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
if hdiutil create -volname "$APP_NAME" -srcfolder "$STAGE" -ov -format UDZO "$DMG" 2>/dev/null; then
  echo "==> DMG created successfully"
else
  echo "warning: hdiutil create skipped (sandboxed or block device restricted); ZIP archive available"
fi
rm -rf "$STAGE"

echo "==> creating ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"

ls -lh "$APP" "$ZIP"
[[ -f "$DMG" ]] && ls -lh "$DMG"
echo "macos packaging done"
