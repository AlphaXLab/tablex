# TableX QA report

Hands-on pass against `main` at `ecaf325` on Linux (XFCE, X11, 1920×1200, `WINIT_X11_SCALE_FACTOR=1`). The boolean cell chevron / TRUE-FALSE-NULL-DEFAULT menu is **skipped**: agent `bc-373f87b7` is already fixing that.

This file is updated as checks finish. Screenshot paths are under `/opt/cursor/artifacts/screenshots/` and are also copied into `artifacts/screenshots/` in this repo when a failure is recorded.

## Environment

| Engine | How to connect | Seed |
| --- | --- | --- |
| PostgreSQL 16 | `127.0.0.1:5432`, user `postgres`, password `postgres`, database `tablex_shop`, SSL disable | `customers` (bool, nullable bool, enum `customer_tier`, date, timestamptz, jsonb, numeric default), `orders` (FK, enum, timestamp, date, jsonb), `order_items`, `products`, `events` (12,000 rows), view `customer_orders`, function `customer_count`, schema `analytics.daily_rollups` |
| MySQL 8.0 | `127.0.0.1:3306`, user `tablex`, password `tablex`, database `tablex_shop`, SSL disable | Same shape (native `ENUM`, `JSON`, `BOOLEAN`). Second database `tablex_analytics.daily_rollups` |
| SQLite | file `/tmp/tablex-qa/shop.db` | Same shape (`CHECK` enums, JSON stored as text, 12,000 `events`) |

Import fixtures: `/tmp/tablex-qa/import/people.csv`, `people.tsv`, `people.json`, `extra.sql`.

## macOS-only, not tested here

No macOS SDK was downloaded. These need a Mac:

- Native menu bar (AppKit) and the TableX app-menu name (`CFBundleName` / `scripts/run-mac.sh`)
- Unified title bar, traffic lights, and the full-screen top inset after a Space swipe (`apps/tablex/src/macos.rs`, `fullscreen_inset.rs`)
- `aarch64-apple-darwin` / `x86_64-apple-darwin` link (typecheck only, if the toolchain is already present)

## Results

Testing is in progress. The table below is filled as each check is exercised in the running app.

| Area | Check | Result | Notes |
| --- | --- | --- | --- |
| Setup | App launches on Linux with lavapipe | Pass | Window 1440×900. First launch panicked on missing `libxkbcommon-x11.so`; that is a host library, not an app bug. Welcome screenshot: `/opt/cursor/artifacts/screenshots/00-welcome.png` |
| Bool chevron | Hover flicker and menu | Skipped | Known open item, fixed on another branch |

## Failures

None recorded yet.

## Fixes

None yet.
