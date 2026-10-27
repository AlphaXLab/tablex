# TableX QA report

Hands-on pass on Linux (XFCE, X11, 1920×1200, `WINIT_X11_SCALE_FACTOR=1`, lavapipe). The app was driven with real mouse and keyboard input (`xdotool`), not by reading the UI code alone. Base is `main` at `ecaf325`. Branch `cursor/qa-sweep-8c0c`. Pull request: https://github.com/AlphaXLab/tablex/pull/32

The boolean cell chevron, and the TRUE / FALSE / NULL / DEFAULT menu another agent is adding, were **skipped**.

Screenshots live in `artifacts/screenshots/`.

## Counts

Rows in the results table:

| Result | Rows |
| --- | ---: |
| Pass | 49 |
| Fail, fixed in this branch | 8 |
| Skipped (owned elsewhere) | 1 |
| Not tested on this VM | 15 |

The eight fail rows are six bugs. Escape is one bug, listed three times (Settings, New Workspace, and the other dialogs that share the handler). Bugs found: 6. Fixed in this branch: 6. Left unfixed: 0.

The missing-zenity toast is in the code and was not re-clicked, because zenity is installed on this VM now. Escape was re-clicked on Settings and New Workspace. Save As, Export, Users, Customize Toolbar, the connection form, and delete confirm call the same helper and were not each re-clicked after the rebuild.

## Environment

| Engine | How to connect | Seed |
| --- | --- | --- |
| PostgreSQL 16 | `127.0.0.1:5432`, user `postgres`, password `postgres`, database `tablex_shop`, SSL disable | `customers` (bool, nullable bool, enum `customer_tier`, date, timestamptz, jsonb, numeric default), `orders` (FK, enum, timestamp, date, jsonb), `order_items`, `products`, `events` (12,000 rows), view `customer_orders`, function `customer_count`, schema `analytics.daily_rollups` |
| MySQL 8.0 | `127.0.0.1:3306`, user `tablex`, password `tablex`, database `tablex_shop`, SSL disable | Same shape (native `ENUM`, `JSON`, `BOOLEAN`). Second database `tablex_analytics.daily_rollups` |
| SQLite | file `/tmp/tablex-qa/shop.db` | Same shape (`CHECK` enums, JSON stored as text, 12,000 `events`) |

Import fixtures: `/tmp/tablex-qa/import/people.csv`, `people.tsv`, `people.json`, `extra.sql`. Saved connections used an isolated `XDG_DATA_HOME=/tmp/tablex-qa/xdg`.

Connect times after save, with SSL disable: Postgres about 1.4s, MySQL about 1.5s. A 20–25s stall reported in an earlier pass was not reproduced.

## macOS-only, not tested here

No macOS SDK was downloaded. The `aarch64-apple-darwin` target is not installed, so that typecheck was not run.

- Native menu bar (AppKit) and the TableX app-menu name (`CFBundleName` / `scripts/run-mac.sh`)
- Unified title bar, traffic lights, and the full-screen top inset after a Space swipe (`apps/tablex/src/macos.rs`, `fullscreen_inset.rs`)
- Linking `aarch64-apple-darwin` or `x86_64-apple-darwin`

Linux uses Ctrl where the menu says ⌘. The window has a system title bar, so client coordinates and frame coordinates differ (client origin was `(1, 57)` while the frame sat at Y=85).

## Results

| Area | Check | Result | Notes |
| --- | --- | --- | --- |
| Launch | App window on lavapipe | Pass | 1440×900. First launch needed `libxkbcommon-x11` on the host. `artifacts/screenshots/00-welcome.png` |
| Welcome | Saved connections list, groups, badges | Pass | Three cards: QA SQLite Shop, QA Postgres, QA MySQL. `00-welcome.png` |
| Welcome | Search connections (`mysql`, no-match `zzz`) | Pass | List filters. No screenshot kept. |
| Welcome | Hover a connection card | Pass | No flicker that dropped the card. |
| Welcome | Double-click connects | Pass | Opens the workspace for that engine. |
| Connection | Create SQLite, Postgres, and MySQL | Pass | All three saved and listed. |
| Connection | Test, then connect | Pass | `postgres-connected.png`, `mysql-connected.png` |
| Connection | Edit (rename QA SQLite to QA SQLite Shop) | Pass | Welcome list showed the new name. |
| Connection | Delete with confirm (throwaway connection) | Pass | Card left the list after confirm. |
| Connection | Connection → Edit, then cancel | Pass | Saved connection unchanged. |
| Connection | Import from URL, SSL verify, SSH, SQL Server, Redis, Backup, Restore | Not tested | No SQL Server, Redis, or SSH host on this VM. SSL was left on disable. |
| Sidebar | Search `order` | Pass | Tables list narrows to order tables. |
| Sidebar | Kind filter (tables / views / functions) | Pass | Views include `customer_orders`. |
| Sidebar | Schema picker | Pass | Postgres lists All schemas and `analytics`. `schema-menu.png`, `schema-analytics.png` (`daily_rollups`) |
| Sidebar | Table context menu | Pass | Open, structure, copy name, pin, export, import, clone, truncate, delete, ER diagram. Destructive items were not run. |
| Sidebar | Queries tab, History tab, pin persisted across restart | Not tested | Context menu shows Pin. It was not clicked, and History was not opened. |
| Grid | Select one row, Shift range, Ctrl toggle | Pass | Footer reports the selection count. |
| Grid | Scroll the 12,000-row `events` table | Pass | Rows keep loading while scrolled. |
| Grid | Drag a column separator to resize | Fail, fixed | Separator clicks were stolen by the next header. See Failures. `resize-before.png`, `resize-after.png`, `resize-after-fixed.png` |
| Grid | Header sort ascending and descending | Pass | Order of the name column flips. |
| Grid | Inline edit a text cell, Escape cancels | Pass | Name editor closes and the old value stays. |
| Grid | Inline edit notes, click Commit | Pass | SQLite `customers.id=1` notes became `QA note`, then the seed text was restored outside the app. `edit-staged.png`, `commit-log.png` |
| Grid | Click away to stage, then Ctrl+Z undo | Pass | Commit button disappears. `undo-done.png` |
| Grid | Ctrl+S as the commit shortcut | Not tested | The Commit button wrote the row. The shortcut itself was not the path used. |
| Grid | Redo | Not tested | Undo was the path exercised. |
| Grid | Copy selected row (Ctrl+C) | Pass | Clipboard received a TSV row (id, name, email, bools, enums, dates, JSON). |
| Grid | Paste, paste into cells, cut, duplicate, select all | Not tested | Menu items exist. They were not driven. |
| Grid | Add row (Ctrl+I) stages Commit / Discard | Pass | `add-row.png` |
| Grid | Discard clears the staged add | Pass | `after-discard.png` |
| Grid | Delete selected rows, confirm | Not tested | Not clicked. |
| Grid | Inline edit of bool, enum, date, json, null, default | Not tested | Text and notes were edited. Other types were visible in the seed. Bool chevron skipped. A date cell right-click opened a value menu; the edit was not committed. |
| Grid | Boolean cell chevron flicker and menu | Skipped | Owned by agent `bc-373f87b7`. |
| Filters | Column combo opens | Pass | `filter-col-menu.png` (name, email, active, opted_in). An earlier miss was a bad click. |
| Filters | Operator menu | Pass | Contains, IS NULL, IS NOT NULL, Raw SQL. |
| Filters | Apply `name` Contains `Ada` | Pass | Ada Lovelace rows. `filter-ada.png`. The statement log shows `WHERE "name" LIKE '%Ada%'`. |
| Columns | Hide `email`, then Clear and Apply | Pass | `columns-email-hidden.png`, `columns-restored.png` |
| Pager | Limit 10, offset 10, then next page | Pass | Offset 10 starts at id 11. Next page starts at id 21. `limit-offset.png`, `page-next.png` |
| Tabs | Data tab | Pass | Used for the grid checks above. |
| Structure | Open structure for `customers` | Pass | Columns, types, nullability. |
| Structure | Footer row count | Fail, fixed | Structure reused the data page total (`1-12 of 48`). See Failures. `structure.png`, `structure-after-fix.png` |
| Structure | Add-column dialog, empty name keeps Run disabled | Pass | Dialog opened and was cancelled. No DDL was applied. |
| Structure | Add or drop an index | Not tested | Index tab was not edited. |
| SQL | Click the editor and type | Pass | Keystrokes were dropped until the editor body had focus. `sql-typed.png` |
| SQL | Run current statement (Ctrl+Enter) | Pass | `SELECT` of Ada Lovelace returned three rows. `sql-ran.png` |
| SQL | Run all, multiple result tabs | Not tested | One statement only. |
| SQL | Cancel a running query | Not tested | No long query was cancelled. |
| SQL | Autocomplete (Ctrl+Space) | Not tested | |
| SQL | Find / replace bar (Ctrl+F on a query tab) | Pass | Find, Replace, Replace All, Close. Next / previous were not stepped. `sql-find.png` |
| SQL | Beautify (Ctrl+I) | Pass | Toast `Beautified SQL.` The rewritten text was not compared line by line. |
| SQL | Save As | Pass | Wrote `/tmp/SQL_Query.sql` with the typed statement. `sql-saved.png` |
| SQL | The `line, column, location` strip | Pass | Cursor status, not a parse error. |
| Log | Exact SQL for the filter | Pass | `LIKE '%Ada%'` is in the log. The committed `UPDATE` was confirmed in SQLite; the log line was not clearly readable in the screenshot. |
| Log | Wheel-up overscroll | Fail, fixed | The log rubber-banded into blank space. See Failures. `log-scrolled-up.png`, `log-after-overscroll.png` |
| Import | File → Import submenu | Pass | CSV, JSON, Excel, SQL dump, TSV. `import-menu.png` |
| Import | CSV through zenity, then Run | Pass | Table `people`, 4 rows, in 9 ms. `import-csv-added.png`, `import-ran.png` |
| Import | Add files when zenity is missing | Fail, fixed | `rfd` returned nothing and the button looked dead. See Failures. Toast not re-clicked after zenity was installed. |
| Import | JSON, TSV, SQL dump, Excel | Not tested | Only CSV was run. |
| Export | Dialog (CSV / JSON / SQL, path, header, delimiter) | Pass | `export.png`. The file was not written. |
| Export | Write the export file | Not tested | |
| Split | Split pane right | Pass | `split-again.png` |
| Split | Ctrl+W on the last tab of the active pane | Fail, fixed | Panic, process exited. See Failures. `after-close-tab.png` is the retest (process still up). |
| ER | Generate diagram | Pass | `ER diagram — main`, 6 tables, 4 relationships. `er-diagram.png` |
| Users | SQLite database users | Pass | Explains OS file permissions. `db-users.png`. Postgres and MySQL `CREATE USER` / `GRANT` were not run. |
| Toolbar | Customize Toolbar dialog | Pass | Opens. Rows were not reordered or saved. `customize-toolbar.png` |
| Workspaces | New Workspace (Ctrl+N) | Pass | Dialog opens. A second workspace was not created or switched. `new-workspace.png` |
| Settings | Open (Ctrl+,) | Pass | Theme and read-only. `settings-before-esc.png`. Read-only was not used to block a write. |
| Theme | Light, then back to dark | Pass | Light canvas sampled white / `243,244,246`. Dark restored `30,30,30`. `theme-light.png` |
| Layout | Narrow window 1100×760, then restore | Pass | Menu, toolbar, sidebar, and the SQL tab stay usable. `narrow-1100.png` |
| Dialogs | Escape closes Settings | Fail, fixed | Retested. `settings-before-esc.png`, `settings-after-esc.png` |
| Dialogs | Escape closes New Workspace | Fail, fixed | Same bug. Retested: the word Workspace left the OCR after Escape. |
| Dialogs | Escape closes Save As, Export, Users, Customize Toolbar, connection form, delete confirm | Fail, fixed | Same missing Escape handler. Save As was the original repro (dialog stayed up over a finished query). Those six windows share `consume_escape` and were not each re-clicked after the rebuild. |
| Chrome | Quick Look, Metrics, Open Anything, font size, line comment, fullscreen, reload, disconnect | Not tested | Not clicked in this pass. FEATURES.md still marks several of these as stubs; the menu in this build is ahead of that file. |
| Drivers | SQL Server, Redis, SSH tunnel, verify-ca / verify-full | Not tested | No servers and no CA material exercised. |

## Failures

### 1. Column resize clicks the next header

Drag on the painted separator between two columns does not change the width. The resize handle was registered before the next column’s sort button, and that button won the hit test along the boundary.

1. Open any table (SQLite `customers`).
2. Press on the vertical separator in the header and drag slowly to the right.
3. The column width stays put. A click there can also sort the next column.

Evidence: `artifacts/screenshots/resize-before.png`, `artifacts/screenshots/resize-after.png`.

### 2. Structure footer shows the data page

On the Structure tab the footer still says `1-12 of 48 rows` for `customers`, which is the data page, not the 12 structure rows.

1. Open `customers`.
2. Switch to Structure.
3. Read the footer.

Evidence: `artifacts/screenshots/structure.png`.

### 3. Statement log blanks on a long scroll-up

The log `ScrollArea` has rubber-band scrolling. Wheeling up past the top parks the offset in empty space, so the SQL disappears until you scroll back.

1. Open a table so the log has several statements.
2. Wheel up inside the log for longer than the content height.
3. The log body goes blank.

Evidence: `artifacts/screenshots/log-scrolled-up.png` (content visible before the overscroll), `artifacts/screenshots/log-after-overscroll.png` (after the fix the top line stays visible).

### 4. Ctrl+W panics when the active pane’s last tab closes

With the workspace split, closing the only tab in the focused pane indexes `self.tabs` after it is empty.

1. Open a table and split right (Ctrl+Shift+D).
2. Focus the new pane and leave it with one tab.
3. Press Ctrl+W.
4. The process dies: `index out of bounds: the len is 0 but the index is 0` at `menu.rs` (the Escape handler used a tab index captured before Close Tab).

The crash frame was an empty desktop and was not kept. The retest screenshot is `artifacts/screenshots/after-close-tab.png` (window still open, toast still drawing).

### 5. Escape does not close dialogs

egui windows stay up until their close control is hit. The shortcut handler only ate Escape for the filter, columns, and limit panels.

1. Open Save As, Settings (Ctrl+,), New Workspace (Ctrl+N), Export, Database Users, or Customize Toolbar.
2. Press Escape.
3. The dialog stays. On Save As, a query started behind the dialog still ran and the dialog remained on top.

Evidence: `artifacts/screenshots/settings-before-esc.png`. `artifacts/screenshots/new-workspace.png` is the workspace prompt before Escape (the dim dialog is easy to miss in OCR; the live pass saw the title, then saw it gone).

### 6. Import → Add files does nothing when zenity is missing

`rfd` on Linux shells out to zenity and returns `None` both for cancel and for a missing binary. Add files then does nothing, with no toast.

1. On a machine without `zenity` (`command -v zenity` fails).
2. File → Import → From CSV.
3. Click Add files.
4. No dialog and no message.

After `zenity` was installed, the same button opened a file dialog and the CSV import completed (`import-csv-added.png`, `import-ran.png`). That is the success path, not a shot of the old silent failure.

## Fixes and retests

| Bug | Change | Retest |
| --- | --- | --- |
| Column resize | Header sort clicks stop short of the separator. Resize handles are registered last, on `column.right() ± 7px`. Double-click still fits the column. | Slow drag moved the separator from x=430 to x=520. `resize-after-fixed.png`. Unit tests: `separator_point_is_inside_the_resize_handle`, `drag_on_the_painted_separator_resizes_the_column`, `header_and_body_separators_align`. |
| Structure footer | Structure and index footers use the structure row count. Data mode still uses the data page. | Footer reads `1-12 of 12 rows`. `structure-after-fix.png`. |
| Log overscroll | `statement_log` sets `rubber_band = false` before the `ScrollArea`. | After a long wheel-up the top of the log stays on screen. `log-after-overscroll.png`. |
| Close-tab panic | `close_tab` calls `panes.collapse_empty` before later shortcut code. The Escape path re-reads `active_table_index()` instead of the index captured at the start. | Ctrl+W after a split left the process running. `after-close-tab.png`. Unit test: `closing_the_live_pane_restores_the_sibling`. |
| Escape | `consume_escape` on Save As, Settings, Export, Users, Customize Toolbar, New Workspace, the connection form, and delete confirm. Filter panels still take Escape first. | Settings: Escape removes the Read-only row. `settings-after-esc.png`. New Workspace: Escape closes the prompt. The other dialogs use this helper and were not each re-clicked. |
| Silent Add files | If `zenity --version` fails, Add files toasts `File dialogs need zenity, which is not installed.` | CSV import with zenity installed still previews and loads 4 rows. The toast branch was not re-clicked, because zenity is on this VM now. |

The boolean chevron was not modified.

## Not a product bug

- The filter column combo does open when the click lands on the control. The first miss was a stale window origin (frame Y=85 vs client Y=57).
- Postgres connect is about 1.4s with `ssl_mode` disable, not a 20s timeout.
- `line N, column N, location N` under the SQL editor is the cursor, not a parse error.
- A welcome card that OCR skipped on one frame was readable after a clean restart. The group header still said `Connections 3`.
