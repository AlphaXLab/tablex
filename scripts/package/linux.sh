#!/usr/bin/env bash
# Package the Linux x86_64 build as a tar.gz (binary + .desktop + icons +
# install.sh), a .deb and an AppImage. Set LINUX_FORMATS (default "deb appimage")
# to choose which of the last two to build; the tar.gz is always built.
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

# Desktop file; install.sh rewrites Exec= to the installed path. (Version= is
# the Desktop Entry spec version, not the app version, so leave it at 1.0.)
cp assets/icons/tablex.desktop "$STAGE/share/applications/tablex.desktop"

for size in 16 24 32 48 64 128 256 512; do
  src="assets/icons/linux/tablex-${size}.png"
  if [[ -f "$src" ]]; then
    dest="$STAGE/share/icons/hicolor/${size}x${size}/apps"
    mkdir -p "$dest"
    cp "$src" "$dest/tablex.png"
  fi
done

install -m 0755 scripts/package/linux-install.sh "$STAGE/install.sh"

cat > "$STAGE/README.txt" <<EOF
TableX ${VERSION} (Linux x86_64)

Run:
  ./bin/tablex

TableX registers its own launcher and icon (~/.local/share/applications/
tablex.desktop) the first time it runs, so the dock shows the TableX logo.
Set TABLEX_NO_DESKTOP_INTEGRATION=1 to opt out.

Install (copies the binary, launcher and icons):
  ./install.sh                 just for you, into ~/.local (no sudo)
  sudo ./install.sh --system   for all users, into /usr/local

Uninstall:
  ./install.sh --uninstall
  sudo ./install.sh --uninstall --system
EOF

TAR="$OUT_DIR/TableX-${VERSION}-linux-${ARCH}.tar.gz"
rm -f "$TAR"
tar -C "$OUT_DIR" -czf "$TAR" "$(basename "$STAGE")"
rm -rf "$STAGE"
ls -lh "$TAR"

FORMATS="${LINUX_FORMATS:-deb appimage}"
BUILT_BIN="$TARGET_DIR/x86_64-unknown-linux-gnu/release/$BIN_NAME"
if [[ " $FORMATS " == *" deb "* ]]; then
  VERSION="$VERSION" OUT_DIR="$OUT_DIR" BIN="$BUILT_BIN" scripts/package/linux-deb.sh
fi
if [[ " $FORMATS " == *" appimage "* ]]; then
  VERSION="$VERSION" OUT_DIR="$OUT_DIR" BIN="$BUILT_BIN" scripts/package/linux-appimage.sh
fi
echo "linux packaging done"
