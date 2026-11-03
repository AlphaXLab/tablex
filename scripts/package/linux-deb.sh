#!/usr/bin/env bash
# Build dist/TableX_<version>_amd64.deb from an already-built release binary.
#
#   BIN=target/x86_64-unknown-linux-gnu/release/tablex scripts/package/linux-deb.sh
#
# Plain dpkg-deb (no cargo-deb): /usr/bin/tablex, the launcher in
# /usr/share/applications and hicolor icons. TableX sees that system launcher
# and does not write its own per-user one.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

VERSION="${VERSION:-$(scripts/version.sh get)}"
OUT_DIR="${OUT_DIR:-dist}"
BIN="${BIN:-${TARGET_DIR:-target}/x86_64-unknown-linux-gnu/release/tablex}"
ARCH=amd64
[[ -x "$BIN" ]] || { echo "linux-deb: binary not found: $BIN" >&2; exit 1; }

# Debian versions may not contain '-' without a revision; map 1.2.3-beta.1 -> 1.2.3~beta.1.
DEB_VERSION="${VERSION//-/\~}"

# Minimum glibc from the binary's versioned symbols.
GLIBC_MIN="$(objdump -T "$BIN" | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)"
# Everything else (X11 / Wayland / EGL / xkbcommon / fontconfig) is dlopen()ed
# by winit + glow/wgpu at runtime, so dpkg-shlibdeps cannot see it: list it.
DEPENDS="libc6 (>= ${GLIBC_MIN:-2.31}), libgcc-s1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrender1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libegl1, libgl1, libfontconfig1"
RECOMMENDS="libvulkan1, xdg-desktop-portal"

PKG="$OUT_DIR/deb/tablex_${DEB_VERSION}_${ARCH}"
rm -rf "$PKG"
install -d "$PKG/DEBIAN" "$PKG/usr/bin" "$PKG/usr/share/applications" \
  "$PKG/usr/share/doc/tablex"

install -m 0755 "$BIN" "$PKG/usr/bin/tablex"
strip --strip-unneeded "$PKG/usr/bin/tablex" 2>/dev/null || true

awk '/^Exec=/ { print "Exec=/usr/bin/tablex"; next } { print }' \
  assets/icons/tablex.desktop > "$PKG/usr/share/applications/tablex.desktop"
chmod 0644 "$PKG/usr/share/applications/tablex.desktop"

for size in 16 24 32 48 64 128 256 512; do
  install -d "$PKG/usr/share/icons/hicolor/${size}x${size}/apps"
  install -m 0644 "assets/icons/linux/tablex-${size}.png" \
    "$PKG/usr/share/icons/hicolor/${size}x${size}/apps/tablex.png"
done

{
  echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
  echo "Upstream-Name: TableX"
  echo "Source: https://github.com/AlphaXLab/tablex"
  echo
  echo "Files: *"
  echo "Copyright: AlphaX Lab"
  echo "License: MIT"
  sed 's/^$/./; s/^/ /' LICENSE
} > "$PKG/usr/share/doc/tablex/copyright"
chmod 0644 "$PKG/usr/share/doc/tablex/copyright"

# Debian policy wants a changelog for every package.
{
  echo "tablex (${DEB_VERSION}) unstable; urgency=medium"
  echo
  echo "  * TableX ${VERSION}. Release notes: https://github.com/AlphaXLab/tablex/releases"
  echo
  echo " -- AlphaX Lab <kyawsithu@outlook.com>  $(date -R -u ${SOURCE_DATE_EPOCH:+-d @$SOURCE_DATE_EPOCH})"
} | gzip -9n > "$PKG/usr/share/doc/tablex/changelog.gz"
chmod 0644 "$PKG/usr/share/doc/tablex/changelog.gz"

INSTALLED_KB="$(du -sk --exclude=DEBIAN "$PKG" | cut -f1)"
cat > "$PKG/DEBIAN/control" <<CONTROL
Package: tablex
Version: ${DEB_VERSION}
Architecture: ${ARCH}
Maintainer: AlphaX Lab <kyawsithu@outlook.com>
Installed-Size: ${INSTALLED_KB}
Depends: ${DEPENDS}
Recommends: ${RECOMMENDS}
Section: database
Priority: optional
Homepage: https://github.com/AlphaXLab/tablex
Description: Native database client for PostgreSQL, MySQL, SQLite and more
 TableX is a fast native database client in the style of TablePlus, with
 PostgreSQL, MySQL, SQLite, SQL Server and Redis support.
CONTROL

for script in postinst postrm; do
  cat > "$PKG/DEBIAN/$script" <<'MAINT'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -f /usr/share/icons/hicolor/index.theme ]; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
exit 0
MAINT
  chmod 0755 "$PKG/DEBIAN/$script"
done

DEB="$OUT_DIR/TableX_${VERSION}_${ARCH}.deb"
rm -f "$DEB"
dpkg-deb --root-owner-group -Zxz --build "$PKG" "$DEB"
rm -rf "$OUT_DIR/deb"
ls -lh "$DEB"
echo "deb packaging done"
