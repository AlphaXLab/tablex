#!/usr/bin/env bash
# Build release binary + TableX.app, launch each, capture window screenshots.
# Run on a Mac (Sithu / CI Mac). Produces PNGs under target/mac-verify/.
#
# Usage:
#   ./scripts/mac-verify-titlebar.sh
# Optional:
#   SETTLE_SECS=3 ./scripts/mac-verify-titlebar.sh   # wait longer before capture
#   SKIP_BUILD=1 ./scripts/mac-verify-titlebar.sh    # reuse existing binaries
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "scripts/mac-verify-titlebar.sh must run on macOS" >&2
  exit 1
fi

SETTLE_SECS="${SETTLE_SECS:-2}"
OUT_DIR="${OUT_DIR:-target/mac-verify}"
APP="$OUT_DIR/TableX.app"
BIN="target/release/tablex"
mkdir -p "$OUT_DIR"

kill_tablex() {
  # Best-effort; ignore if not running.
  pkill -x tablex 2>/dev/null || true
  # .app process name is still the executable (tablex).
  sleep 0.3
}

window_id_for_pid() {
  local pid="$1"
  # Resolve CGWindowID without pyobjc — Swift + CoreGraphics on every Mac.
  if ! command -v swift >/dev/null 2>&1; then
    return 1
  fi
  swift - "$pid" <<'SWIFT'
import CoreGraphics
import Foundation

guard CommandLine.arguments.count > 1, let pid = Int32(CommandLine.arguments[1]) else {
    exit(1)
}
let opts: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
guard let info = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) as? [[String: Any]] else {
    exit(1)
}
for w in info {
    guard let owner = w[kCGWindowOwnerPID as String] as? Int32, owner == pid else { continue }
    guard (w[kCGWindowLayer as String] as? Int) == 0 else { continue }
    guard let bounds = w[kCGWindowBounds as String] as? [String: Any] else { continue }
    let width = (bounds["Width"] as? NSNumber)?.doubleValue ?? 0
    let height = (bounds["Height"] as? NSNumber)?.doubleValue ?? 0
    guard width >= 400, height >= 300 else { continue }
    if let number = w[kCGWindowNumber as String] as? NSNumber {
        print(number.intValue)
        exit(0)
    }
}
exit(1)
SWIFT
}

capture_launch() {
  local label="$1"
  local launch_cmd="$2"
  local shot="$OUT_DIR/${label}.png"
  local log="$OUT_DIR/${label}.log"

  kill_tablex
  echo "==> launching ($label): $launch_cmd"
  # shellcheck disable=SC2086
  eval $launch_cmd >"$log" 2>&1 &
  local pid=$!
  sleep "$SETTLE_SECS"

  # If we launched via `open`, the shell pid is not the app; resolve by process name.
  local app_pid
  app_pid="$(pgrep -nx tablex || true)"
  if [[ -z "$app_pid" ]]; then
    echo "error: tablex process not found after launch ($label). Log: $log" >&2
    cat "$log" >&2 || true
    return 1
  fi

  local wid=""
  if wid="$(window_id_for_pid "$app_pid")"; then
    echo "==> screencapture -l $wid → $shot"
    screencapture -l "$wid" "$shot"
  else
    echo "warn: could not resolve window id for pid $app_pid; capturing frontmost window" >&2
    screencapture -w "$shot" || screencapture -x "$shot"
  fi

  kill_tablex
  # Also kill the background shell job if still around.
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  echo "wrote $shot"
}

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  echo "==> cargo build --release -p tablex"
  cargo build --release -p tablex

  echo "==> assembling $APP"
  rm -rf "$APP"
  mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
  cp apps/tablex/Info.plist "$APP/Contents/Info.plist"
  cp "$BIN" "$APP/Contents/MacOS/tablex"
  chmod +x "$APP/Contents/MacOS/tablex"
  if [[ -f assets/icons/TableX.icns ]]; then
    cp assets/icons/TableX.icns "$APP/Contents/Resources/AppIcon.icns"
  fi
  printf 'APPL????' > "$APP/Contents/PkgInfo"
fi

if [[ ! -x "$BIN" ]]; then
  echo "missing $BIN — build first or unset SKIP_BUILD" >&2
  exit 1
fi
if [[ ! -x "$APP/Contents/MacOS/tablex" ]]; then
  echo "missing $APP — build first or unset SKIP_BUILD" >&2
  exit 1
fi

# 1) Bare binary (menu bar likely shows lowercase "tablex")
capture_launch "bare-binary" "'$BIN'"

# 2) Bundled .app (menu bar should show "TableX"; title bar should be unified)
capture_launch "app-bundle" "open '$APP'"

cat <<EOF

Done. Inspect:
  $OUT_DIR/bare-binary.png
  $OUT_DIR/app-bundle.png

Expect for app-bundle.png:
  - menu bar app name: TableX (not lowercase tablex)
  - no separate opaque title-bar strip above the toolbar
  - traffic lights inside the 40pt toolbar; Queries/History + toolbar fully visible

Bare binary may still show lowercase "tablex" in the menu bar — that is expected;
use TableX.app / scripts/run-mac.sh for the correct name. See docs/macos-chrome.md.
EOF
