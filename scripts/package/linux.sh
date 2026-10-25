#!/usr/bin/env bash
# Package Linux x86_64 binary + .desktop + icons into a versioned tar.gz.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

VERSION="${VERSION:?VERSION is required}"
OUT_DIR="${OUT_DIR:-dist}"
TARGET_DIR="${TARGET_DIR:-target}"
BIN_NAME="tablex"
ARCH="x64"

mkdir -p "$OUT_DIR"
echo "==> building x86_64-unknown-linux-gnu"
cargo build --release -p tablex --target x86_64-unknown-linux-gnu

STAGE="$OUT_DIR/TableX-${VERSION}-linux-${ARCH}"
rm -rf "$STAGE"
mkdir -p "$STAGE/bin" "$STAGE/share/applications" "$STAGE/share/icons/hicolor"

cp "$TARGET_DIR/x86_64-unknown-linux-gnu/release/$BIN_NAME" "$STAGE/bin/$BIN_NAME"
chmod +x "$STAGE/bin/$BIN_NAME"

# Desktop file with an absolute-friendly Exec name; packagers can rewrite Icon=.
sed "s/^Version=.*/Version=$VERSION/" assets/icons/tablex.desktop \
  > "$STAGE/share/applications/tablex.desktop"

for size in 16 24 32 48 64 128 256 512; do
  src="assets/icons/linux/tablex-${size}.png"
  if [[ -f "$src" ]]; then
    dest="$STAGE/share/icons/hicolor/${size}x${size}/apps"
    mkdir -p "$dest"
    cp "$src" "$dest/tablex.png"
  fi
done

cat > "$STAGE/README.txt" <<EOF
TableX ${VERSION} (Linux x86_64)

Run:
  ./bin/tablex

Optional system install:
  sudo cp bin/tablex /usr/local/bin/
  sudo cp share/applications/tablex.desktop /usr/local/share/applications/
  sudo cp -r share/icons/hicolor/* /usr/local/share/icons/hicolor/
  sudo update-desktop-database /usr/local/share/applications || true
EOF

TAR="$OUT_DIR/TableX-${VERSION}-linux-${ARCH}.tar.gz"
rm -f "$TAR"
tar -C "$OUT_DIR" -czf "$TAR" "$(basename "$STAGE")"
rm -rf "$STAGE"
ls -lh "$TAR"
echo "linux packaging done"
