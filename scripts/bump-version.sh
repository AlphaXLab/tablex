#!/usr/bin/env bash
# Bump every workspace crate + Info.plist to X.Y.Z, then optionally tag.
#
#   scripts/bump-version.sh 0.2.0
#   scripts/bump-version.sh 0.2.0 --tag        # also creates annotated tag v0.2.0
#   scripts/bump-version.sh 0.2.0 --tag --push # tag and push commit + tag
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

NEW="${1:-}"
if [[ -z "$NEW" || ! "$NEW" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z]+)?$ ]]; then
  echo "usage: $0 <X.Y.Z> [--tag] [--push]" >&2
  exit 2
fi
shift || true
DO_TAG=0
DO_PUSH=0
for arg in "$@"; do
  case "$arg" in
    --tag) DO_TAG=1 ;;
    --push) DO_PUSH=1 ;;
    *) echo "unknown flag: $arg" >&2; exit 2 ;;
  esac
done

OLD="$(scripts/version.sh get)"
echo "bumping $OLD → $NEW"

while IFS= read -r file; do
  python3 - "$file" "$NEW" <<'PY'
import pathlib, re, sys
path = pathlib.Path(sys.argv[1])
new = sys.argv[2]
text = path.read_text(encoding="utf-8")
# Only the package version line (first `version = "..."` in the file).
updated, n = re.subn(
    r'(?m)^version = "[^"]*"',
    f'version = "{new}"',
    text,
    count=1,
)
if n != 1:
    raise SystemExit(f"could not update version in {path}")
path.write_text(updated, encoding="utf-8")
print(f"  {path}")
PY
done < <(find crates apps -name Cargo.toml | sort)

python3 - "$NEW" <<'PY'
import pathlib, re, sys
new = sys.argv[1]
path = pathlib.Path("apps/tablex/Info.plist")
text = path.read_text(encoding="utf-8")
for key in ("CFBundleShortVersionString", "CFBundleVersion"):
    text, n = re.subn(
        rf"(<key>{key}</key>\s*<string>)[^<]*(</string>)",
        rf"\g<1>{new}\g<2>",
        text,
        count=1,
    )
    if n != 1:
        raise SystemExit(f"could not update {key} in {path}")
path.write_text(text, encoding="utf-8")
print(f"  {path}")
PY

scripts/version.sh check "$NEW"

git add apps/tablex/Cargo.toml apps/tablex/Info.plist crates/*/Cargo.toml
if git diff --cached --quiet; then
  echo "nothing to commit (already at $NEW)"
else
  git commit -m "Release v$NEW"
fi

if [[ "$DO_TAG" -eq 1 ]]; then
  if git rev-parse "v$NEW" >/dev/null 2>&1; then
    echo "tag v$NEW already exists" >&2
    exit 1
  fi
  git tag -a "v$NEW" -m "TableX v$NEW"
  echo "created tag v$NEW"
fi

if [[ "$DO_PUSH" -eq 1 ]]; then
  git push origin HEAD
  if [[ "$DO_TAG" -eq 1 ]]; then
    git push origin "v$NEW"
  fi
fi

echo "done. To cut the GitHub Release: git push origin v$NEW  (triggers .github/workflows/release.yml)"
