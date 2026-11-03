#!/usr/bin/env bash
# TableX Linux installer, shipped as install.sh inside the release tarball.
#
#   ./install.sh               install for the current user (~/.local, no sudo)
#   sudo ./install.sh --system install for all users (/usr/local)
#   ./install.sh --uninstall   remove a user install   (add --system for /usr/local)
#   ./install.sh --prefix DIR  install under DIR/{bin,share}
#
# Installs bin/tablex, the tablex.desktop launcher and hicolor icons so GNOME,
# KDE and other docks show the TableX logo. TableX also self-registers a
# launcher on first run, so this script is optional.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
MODE=install
PREFIX=""
SYSTEM=0

usage() { sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --uninstall|-u) MODE=uninstall ;;
    --system) SYSTEM=1 ;;
    --prefix) shift; PREFIX="${1:?--prefix needs a directory}" ;;
    --prefix=*) PREFIX="${1#--prefix=}" ;;
    -h|--help) usage; exit 0 ;;
    *) echo "install.sh: unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [[ -z "$PREFIX" ]]; then
  if [[ "$SYSTEM" == 1 ]]; then
    PREFIX=/usr/local
  else
    PREFIX="$HOME/.local"
  fi
fi

BIN_DIR="$PREFIX/bin"
if [[ "$SYSTEM" == 0 && "$PREFIX" == "$HOME/.local" ]]; then
  DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
else
  DATA_DIR="$PREFIX/share"
fi
APPS_DIR="$DATA_DIR/applications"
ICON_DIR="$DATA_DIR/icons/hicolor"
SIZES=(16 24 32 48 64 128 256 512)

refresh_caches() {
  command -v update-desktop-database >/dev/null 2>&1 \
    && update-desktop-database -q "$APPS_DIR" 2>/dev/null || true
  # Only refresh an existing cache; creating one in ~/.local can hide icons later.
  if [[ -f "$ICON_DIR/icon-theme.cache" ]] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$ICON_DIR" 2>/dev/null || true
  fi
}

if [[ "$MODE" == uninstall ]]; then
  rm -f "$BIN_DIR/tablex" "$APPS_DIR/tablex.desktop"
  for size in "${SIZES[@]}"; do
    rm -f "$ICON_DIR/${size}x${size}/apps/tablex.png"
  done
  if [[ "$SYSTEM" == 0 ]]; then
    # Launcher TableX registers itself on first run.
    user_data="${XDG_DATA_HOME:-$HOME/.local/share}"
    if grep -qs '^X-TableX-Generated=true' "$user_data/applications/tablex.desktop"; then
      rm -f "$user_data/applications/tablex.desktop"
      for size in "${SIZES[@]}"; do
        rm -f "$user_data/icons/hicolor/${size}x${size}/apps/tablex.png"
      done
    fi
  fi
  refresh_caches
  echo "TableX removed from $PREFIX (your connections and settings were kept)."
  exit 0
fi

[[ -x "$HERE/bin/tablex" ]] || { echo "install.sh: $HERE/bin/tablex not found" >&2; exit 1; }

install -d "$BIN_DIR" "$APPS_DIR"
install -m 0755 "$HERE/bin/tablex" "$BIN_DIR/tablex"

for size in "${SIZES[@]}"; do
  src="$HERE/share/icons/hicolor/${size}x${size}/apps/tablex.png"
  if [[ -f "$src" ]]; then
    install -d "$ICON_DIR/${size}x${size}/apps"
    install -m 0644 "$src" "$ICON_DIR/${size}x${size}/apps/tablex.png"
  fi
done

# Point Exec at the installed binary, quoted per the Desktop Entry spec:
# inside quotes escape \ " ` $ with a backslash, double %, then escape every
# backslash again for the string-value layer.
exec_q="$BIN_DIR/tablex"
exec_q="${exec_q//\\/\\\\}"
exec_q="${exec_q//\"/\\\"}"
exec_q="${exec_q//\`/\\\`}"
exec_q="${exec_q//\$/\\\$}"
exec_q="${exec_q//%/%%}"
exec_q="${exec_q//\\/\\\\}"
tmp="$(mktemp)"
EXEC_LINE="Exec=\"$exec_q\"" awk '
  /^Exec=/ { print ENVIRON["EXEC_LINE"]; next }
  { print }
' "$HERE/share/applications/tablex.desktop" > "$tmp"
install -m 0644 "$tmp" "$APPS_DIR/tablex.desktop"
rm -f "$tmp"

refresh_caches

echo "TableX installed:"
echo "  binary:   $BIN_DIR/tablex"
echo "  launcher: $APPS_DIR/tablex.desktop"
echo "  icons:    $ICON_DIR/*/apps/tablex.png"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "Note: $BIN_DIR is not on your PATH; launch TableX from the app grid or run $BIN_DIR/tablex." ;;
esac
if [[ "$SYSTEM" == 1 ]]; then
  echo "Uninstall with: sudo $0 --uninstall --system"
else
  echo "Uninstall with: $0 --uninstall"
fi
