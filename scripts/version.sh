#!/usr/bin/env bash
# Print or verify the workspace TableX version (apps/tablex/Cargo.toml).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION_FILE="$ROOT/apps/tablex/Cargo.toml"

version_from_cargo() {
  sed -n 's/^version = "\([^"]*\)"/\1/p' "$VERSION_FILE" | head -1
}

plist_string() {
  local key="$1"
  local file="$2"
  python3 - "$key" "$file" <<'PY'
import re, sys
key, path = sys.argv[1], sys.argv[2]
text = open(path, encoding="utf-8").read()
m = re.search(rf"<key>{re.escape(key)}</key>\s*<string>([^<]*)</string>", text)
print(m.group(1) if m else "")
PY
}

cmd="${1:-get}"
case "$cmd" in
  get)
    version_from_cargo
    ;;
  check)
    expected="${2:-}"
    if [[ -z "$expected" ]]; then
      echo "usage: $0 check <X.Y.Z>" >&2
      exit 2
    fi
    expected="${expected#v}"
    actual="$(version_from_cargo)"
    if [[ "$actual" != "$expected" ]]; then
      echo "error: Cargo version is $actual but expected $expected" >&2
      echo "Bump with: scripts/bump-version.sh $expected" >&2
      exit 1
    fi
    while IFS= read -r file; do
      v="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$file" | head -1)"
      if [[ "$v" != "$actual" ]]; then
        echo "error: $file has version $v (want $actual)" >&2
        exit 1
      fi
    done < <(find "$ROOT/crates" "$ROOT/apps" -name Cargo.toml | sort)
    plist="$ROOT/apps/tablex/Info.plist"
    for key in CFBundleShortVersionString CFBundleVersion; do
      pv="$(plist_string "$key" "$plist")"
      if [[ "$pv" != "$actual" ]]; then
        echo "error: Info.plist $key is '$pv' (want $actual)" >&2
        exit 1
      fi
    done
    echo "ok: version $actual"
    ;;
  *)
    echo "usage: $0 [get|check <X.Y.Z>]" >&2
    exit 2
    ;;
esac
