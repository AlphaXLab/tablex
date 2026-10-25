# Releasing TableX

Workspace version lives in every `Cargo.toml` under `apps/` / `crates/` and in
`apps/tablex/Info.plist` (`CFBundleShortVersionString` / `CFBundleVersion`).
Keep them identical. The welcome screen and macOS About box read
`CARGO_PKG_VERSION`.

## Cut a release

```bash
# 1. Bump + commit (and optionally tag)
scripts/bump-version.sh 0.2.0 --tag

# 2. Push the commit and the tag (tag push triggers Release workflow)
git push origin HEAD
git push origin v0.2.0
```

Or in one shot:

```bash
scripts/bump-version.sh 0.2.0 --tag --push
```

The `Release` workflow builds **macOS (universal)**, **Linux x64**, and
**Windows x64** as independent jobs (`fail-fast` equivalent: separate jobs, no
cross-cancel). On a `vX.Y.Z` tag it verifies the Cargo/Info.plist version
matches the tag, then publishes **GitHub Release** `TableX vX.Y.Z` with
auto-generated notes, packages, and `SHA256SUMS.txt`.

### Artifact names

| File | Contents |
| --- | --- |
| `TableX-X.Y.Z-macos-universal.dmg` | `TableX.app` (arm64+x86_64 lipo) |
| `TableX-X.Y.Z-macos-universal.zip` | same `.app` as zip |
| `TableX-X.Y.Z-linux-x64.tar.gz` | binary + `.desktop` + hicolor icons |
| `TableX-X.Y.Z-windows-x64.zip` | `tablex.exe` (`.ico` embedded via winres) |
| `SHA256SUMS.txt` | checksums for the above |

### Build one platform only

Actions → **Release** → **Run workflow** → choose `macos` / `linux` /
`windows` (or `all`). Artifacts upload with **3-day** retention (org Free-plan
artifact storage). Do **not** enable “draft release” unless you intend a
throwaway dry-run — delete that draft afterwards. Never push a real release
tag from a feature branch.

## Unsigned macOS builds

Release DMGs are **unsigned** until `APPLE_CERTIFICATE`,
`APPLE_SIGNING_IDENTITY`, and related secrets are configured (the packaging
script skips codesign/notarization cleanly when they are absent).

To open an unsigned `TableX.app` on a fresh Mac:

1. Open the DMG and drag **TableX** to Applications (or run in place).
2. Right-click **TableX** → **Open** → confirm **Open** (Gatekeeper).
3. Or clear the quarantine flag:  
   `xattr -dr com.apple.quarantine /Applications/TableX.app`

## CI notes

- **CI** workflow: clippy + test on Linux and Windows for every PR/push to
  `main`. **macOS CI (clippy/test) runs on `main` pushes and manual dispatch
  only** (not on every PR) because macOS minutes bill at 10×.
- **Package macOS (smoke)** builds the universal `.dmg`/`.zip` when a PR has
  the `build-macos` label (Actions → re-run after labeling), or via
  `workflow_dispatch` with `platform=macos|all`. Use that before merging
  packaging changes if the Release workflow is not yet on `main`.
- `cargo fmt --check` is omitted while the tree is not fmt-clean.
- Workflow artifacts use `retention-days: 3`. Release binaries live on **GitHub
  Releases** (preferred over Actions artifact storage on the Free plan).
