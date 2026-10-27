# TableX QA report

Hands-on pass on Linux (XFCE, X11, 1920×1200, `WINIT_X11_SCALE_FACTOR=1`, lavapipe). The app was driven with real mouse and keyboard input (`xdotool`), not by reading the UI code alone. Base is `main` at `ecaf325`. Branch `cursor/qa-sweep-8c0c`. Pull request: https://github.com/AlphaXLab/tablex/pull/32

PR #33 (the boolean cell menu) merged during this pass. This branch was rebased onto that main. After the rebase, a name-column drag moved the email header from x=439 to x=536, Ctrl+X copied `1\tone\talpha` and staged the delete (then Discard), and the structure footer read `1-12 of 12 rows`. `rebase-resize-after.png`, `rebase-cut.png`, `rebase-structure-footer.png`. `cargo test --workspace` passed.

The boolean cell chevron, and the TRUE / FALSE / NULL / DEFAULT menu another agent is adding, were **skipped**.

Screenshots live in `artifacts/screenshots/`.

## Counts

Rows in the results table:

| Result | Rows |
| --- | ---: |
| Pass | 72 |
| Fail, fixed in this branch | 10 |
| Blocked (no Docker) | 2 |
| Skipped (owned elsewhere) | 1 |
| Not tested on this VM | 1 |

The ten fail rows are nine bugs. Escape is one bug: Settings and New Workspace stay in the fail list as the original repros, and the later re-click of Save As, Export, Users, Customize Toolbar, the connection form, and delete confirm is a pass. Bugs found: 9. Fixed in this branch: 9. Left unfixed: 0.

SQL Server and Redis are blocked because `docker` is not on this VM. PR #33 merged during this pass, and this branch was rebased onto that main. The one row still not driven is font size, line comment, fullscreen, reload, and disconnect. The bool chevron stays skipped.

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
| Connection | Import from URL | Pass | `postgres://postgres:postgres@127.0.0.1:5432/tablex_shop?sslmode=verify-ca` filled host, user, password, database, and SSL mode. |
| Sidebar | Search `order` | Pass | Tables list narrows to order tables. |
| Sidebar | Kind filter (tables / views / functions) | Pass | Views include `customer_orders`. |
| Sidebar | Schema picker | Pass | Postgres lists All schemas and `analytics`. `schema-menu.png`, `schema-analytics.png` (`daily_rollups`) |
| Sidebar | Table context menu | Pass | Open, structure, copy name, pin, export, import, clone, truncate, delete, ER diagram. Destructive items were not run. |
| Sidebar | Queries tab, History tab, pin for the session | Pass | New query added SQL Query 5 and 6 to the Queries list. Clicking a listed query focused it (`SELECT ssl`). History listed statement times; clicking one opened a tab titled History with `SELECT current_user`. Pin to top moved `products` above `customers`. After a restart `products` was back under `orders`. `sidebar-queries.png`, `sidebar-new-query.png`, `sidebar-history.png`, `sidebar-history-opened.png`, `sidebar-pinned.png`, `pin-after-restart.png` |
| Grid | Select one row, Shift range, Ctrl toggle | Pass | Footer reports the selection count. |
| Grid | Scroll the 12,000-row `events` table | Pass | Rows keep loading while scrolled. |
| Grid | Drag a column separator to resize | Fail, fixed | Separator clicks were stolen by the next header. See Failures. `resize-before.png`, `resize-after.png`, `resize-after-fixed.png` |
| Grid | Header sort ascending and descending | Pass | Order of the name column flips. |
| Grid | Inline edit a text cell, Escape cancels | Pass | Name editor closes and the old value stays. |
| Grid | Inline edit notes, click Commit | Pass | SQLite `customers.id=1` notes became `QA note`, then the seed text was restored outside the app. `edit-staged.png`, `commit-log.png` |
| Grid | Click away to stage, then Ctrl+Z undo | Pass | Commit button disappears. `undo-done.png` |
| Grid | Ctrl+S as the commit shortcut | Pass | Mixed add, edit, duplicate, and staged delete on `qa_rows`. Toast `Committed.` SQLite then had ids 1, 4, 5, and 9. `mixed-before-commit.png`, `mixed-committed.png` |
| Grid | Redo (Ctrl+Y and Ctrl+Shift+Z) | Pass | Undo hid Commit. Ctrl+Y put the staged note back. A later edit of `alpha` to `alpha-redo`: Ctrl+Z hid Commit, Ctrl+Shift+Z showed Commit and `alpha-redo` again. `redo-after-undo.png`, `redo-after-redo.png`, `redo-shift-z.png` |
| Grid | Copy selected row (Ctrl+C) | Pass | Clipboard received a TSV row (id, name, email, bools, enums, dates, JSON). |
| Grid | Paste over a selected row | Pass | Clipboard `9\tpaste-name\tpaste-note`. Toast `Pasted 1 row. Commit to save.` After the mixed commit, id 9 is that row. `paste-over-row.png` |
| Grid | Duplicate row (Ctrl+D) and add row (Ctrl+I) | Pass | Duplicate omitted the primary key and SQLite assigned id 5. Add row staged an empty id 4. Both were in the Ctrl+S commit. `duplicate-staged.png` |
| Grid | Cut (Ctrl+X) | Fail, fixed | egui delivers Ctrl+X as `Event::Cut`, so the shortcut map never saw it. After the fix, clipboard was `1\tone\talpha` and the toast was `Cut rows. Commit to delete them.` `cut-after-fix.png` |
| Grid | Add row (Ctrl+I) stages Commit / Discard | Pass | `add-row.png` |
| Grid | Discard clears the staged add | Pass | `after-discard.png` |
| Grid | Delete selected rows (Ctrl+Backspace) | Pass | Stages a strikethrough delete. Row `two/beta` was gone from `qa_rows` after the mixed Ctrl+S commit. `delete-staged.png` |
| Grid | Inline edit of enum, date, null, and default | Pass | Bool chevron skipped. Postgres `customers`: tier `active` → `churned` on id 1 (double-click, Ctrl+S). Date picker set id 2 `signup_date` to `2019-03-15`. NULL cleared id 3 notes. DEFAULT set id 3 credit from `4.50` to `0.00`. Seed values were restored after the check. `edit-enum-committed.png`, `edit-date-picker.png`, `edit-date-committed.png`, `edit-null-staged.png`, `edit-default-staged.png`, `edit-null-default-committed.png` |
| Grid | JSON editor Apply | Fail, fixed | Apply closed without writing when the right-clicked row was not selected. See Failures. After the fix, id 4 `meta` committed `"vip": true`. `edit-json-editor.png`, `edit-json-retest-applied.png`, `edit-json-committed.png` |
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
| Structure | Add index `qa_name_idx` on `qa_rows(name)` | Pass | Dialog preview was `CREATE INDEX`. `sqlite_master` had the index. Toast `Committed.` `index-dialog.png`, `index-created.png` |
| Structure | Drop that index | Pass | Preview was `DROP INDEX`. Footer went to `1-1 of 1 rows`. `sqlite_master` no longer lists the index. `index-dropped.png` |
| SQL | Click the editor and type | Pass | Keystrokes were dropped until the editor body had focus. `sql-typed.png` |
| SQL | Run current statement (Ctrl+Enter) | Pass | `SELECT` of Ada Lovelace returned three rows. `sql-ran.png` |
| SQL | Run all, multiple result tabs | Pass | Two statements. Result 1 is the `qa_rows` id/name rows. Result 2 is `COUNT(*)` = 4. The Connection menu item was easy to miss; Ctrl+Shift+Enter produced both tabs. `sql-run-all.png`, `sql-result-1.png` |
| SQL | Cancel `SELECT pg_sleep(30)` | Pass | Postgres showed the statement active. Stop in the query strip. Toast `Query cancelled.` Both backends went idle, and the server log says `canceling statement due to user request`. `pg-sleep-cancel.png` |
| SQL | Autocomplete for keywords, tables, and columns | Pass | Ctrl+Space after `SEL` opens the popup (blue row under the editor). A column popup OCR'd `notes - main.customers` and `Note - main.qa_rows`. `sql-complete-keyword.png`, `sql-complete-column.png` |
| SQL | Find / replace bar (Ctrl+F on a query tab) | Pass | Find, Replace, Replace All, Close. Next / previous were not stepped. `sql-find.png` |
| SQL | Beautify (Ctrl+I) | Pass | Toast `Beautified SQL.` The rewritten text was not compared line by line. |
| SQL | Save As | Pass | Wrote `/tmp/SQL_Query.sql` with the typed statement. `sql-saved.png` |
| SQL | The `line, column, location` strip | Pass | Cursor status, not a parse error. |
| Log | Exact SQL for the filter | Pass | `LIKE '%Ada%'` is in the log. The committed `UPDATE` was confirmed in SQLite; the log line was not clearly readable in the screenshot. |
| Log | Wheel-up overscroll | Fail, fixed | The log rubber-banded into blank space. See Failures. `log-scrolled-up.png`, `log-after-overscroll.png` |
| Import | File → Import submenu | Pass | CSV, JSON, Excel, SQL dump, TSV. `import-menu.png` |
| Import | CSV through zenity, then Run | Pass | Table `people`, 4 rows, in 9 ms. `import-csv-added.png`, `import-ran.png` |
| Import | Add files when zenity is missing | Fail, fixed | `rfd` returned nothing and the button looked dead. See Failures. Toast not re-clicked after zenity was installed. |
| Import | JSON | Pass | `qa.json` previewed Ada/Grace. Toast imported 2 rows. Table `qa`. `import-json-added.png`, `import-json-ran.png` |
| Import | TSV | Pass | `qa.tsv` appended Linus/Guido into `qa`. An earlier pick of `people.tsv` appended into `people` instead. `import-tsv-added.png`, `import-tsv-ran.png` |
| Import | Excel | Pass | `qa.xlsx` sheet People created `qa_people` (SheetAda, SheetGrace), 2 rows in 6 ms. `import-xlsx-ran.png` |
| Import | SQL dump | Fail, fixed | The file dialog imported `qa_dump.sql`. The first run created empty `qa_sql_import` and toasted `Imported 2 statements.` BEGIN and the INSERT were on different pooled connections. After the fix the same file left `(1, 'from-sql')`. `import-sql-fixed.png` |
| Export | Dialog (CSV / JSON / SQL, path, header, delimiter) | Pass | `export.png`. The file was not written in the first pass. |
| Export | Write CSV, JSON, and SQL | Pass | `/tmp/tablex-qa/export/qa_rows.csv` has the header and four rows. JSON has the same rows with JSON nulls. SQL is `CREATE TABLE "qa_rows"` plus one `INSERT` of those rows. `export-csv.png`, `export-json.png`, `export-sql.png` |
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
| Dialogs | Escape closes Save As, Export, Users, Customize Toolbar, the connection form, and delete confirm | Pass | Re-clicked after the Escape rebuild. Each title left the window. Delete confirm was `Delete "QA SQLite Shop"?` and the saved connection is still in `connections.json`. `escape-export-open.png`, `escape-export-closed.png`, `escape-users-open.png`, `escape-users-closed.png`, `escape-toolbar-open.png`, `escape-toolbar-closed.png`, `escape-form-open.png`, `escape-form-closed.png`, `escape-delete-open.png`, `escape-delete-closed.png` |
| Chrome | Quick Look, Metrics, Open Anything | Pass | Ctrl+Shift+P toasts `Quick Look is on.` and opens the inspector, then `Quick Look is off.` Metrics toasts `Last result: 48 rows in 6 ms. 12 column(s), 48 row(s)`. Ctrl+P focuses the sidebar search; typing `prod` leaves only `products`. `quick-look.png`, `quick-look-off.png`, `metrics-toast.png`, `open-anything.png` |
| Chrome | Font size, line comment, fullscreen, reload, disconnect | Not tested | Not clicked in this pass. |
| Backup | File → Backup on SQLite | Pass | Toast `Backed up 1191936 bytes to /tmp/tablex-qa/shop.db.bak`. The copy lists the same tables as the live file, including `qa_people` and `qa_sql_import`. `backup-toast.png` |
| Restore | File → Restore after a marker insert | Pass | Inserted `backup-marker`, then Restore. The row is gone. Toast `Restored from /tmp/tablex-qa/shop.db.bak. Connect again to open it.` Reconnect showed ids 1, 4, 5, and 9. `restore-toast.png`, `restore-reconnected.png` |
| SSH | Postgres through a local sshd | Pass | sshd on `127.0.0.1:2222`, user `ubuntu`, key `/tmp/tablex-qa/ssh/id_ed25519`. Test toast `Connection successful`. Saved connection `QA SSH` has `over_ssh`. sshd logged `Accepted publickey for ubuntu`. A following `SELECT current_user` returned `postgres`, and the pill has no TLS marker. `ssh-test.png`, `ssh-connected.png` |
| SSL | verify-ca with a local CA | Pass | Server cert from `/tmp/tablex-qa/certs`, CA `ca.crt`. Form SSL mode `VERIFY CA`, button label `ca.crt`. Test: `Connected successfully in 1 ms`. After Connect, the pill reads `PostgreSQL 16.15 : TLSv1.3` and `SELECT ssl FROM pg_stat_ssl` returned `true`. `verify-ca-result.png`, `verify-ca-ssl-query.png` |
| Drivers | SQL Server | Blocked | `docker` is not installed (`docker: command not found`). SQL Server was not started. |
| Drivers | Redis | Blocked | Same reason. Redis was not started. |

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

### 7. Ctrl+X does not cut grid rows

egui-winit turns Ctrl+X into `Event::Cut` and does not also emit `Key::X`. Copy and Paste were handled. Cut was not, so the clipboard stayed on the previous paste and the row was not staged.

1. Open `qa_rows` and click a row once so the cell editor is not focused.
2. Press Ctrl+X.
3. Before the fix the clipboard is unchanged and the row is not marked for delete.

After the fix the clipboard is `1\tone\talpha` and the toast is `Cut rows. Commit to delete them.` `cut-after-fix.png`.

### 8. SQL dump reports success and drops the INSERT

`qa_dump.sql` is `CREATE TABLE` plus `INSERT`. The import wraps those in `BEGIN` / `COMMIT`, and each statement checked out a new pooled connection. The table was created and the toast said `Imported 2 statements.` `SELECT * FROM qa_sql_import` returned no rows.

1. Connect to SQLite `shop.db`.
2. File → Import → From SQL Dump, and choose `qa_dump.sql`.
3. The toast says the import finished. The table exists and is empty.

The engine now keeps `BEGIN` / `COMMIT` on one connection (`begin_commit_uses_one_sqlite_connection`). The same file then returns `(1, 'from-sql')`. `import-sql-fixed.png`.

### 9. JSON editor Apply drops the edit when the row is not selected

Right-click → JSON Editor… opens the cell text, but Apply wrote only `selected_rows`. A right-click does not select the row, so Apply closed the dialog and left `meta` unchanged.

1. Open Postgres `customers` and right-click a `meta` cell without selecting the row first.
2. Choose JSON Editor…, change `"vip": false` to `true`, and click Apply.
3. The dialog closes. The cell still shows `"vip": false`, and Commit does not include that column.

After the fix the editor remembers the opened row. The same steps on id 4 staged `"vip": true`, and Commit stored `{"n": 4, "vip": true, "tags": ["qa", "even"]}`. `edit-json-retest-applied.png`, `edit-json-committed.png`. The seed value was restored afterwards.

## Fixes and retests

| Bug | Change | Retest |
| --- | --- | --- |
| Column resize | Header sort clicks stop short of the separator. Resize handles are registered last, on `column.right() ± 7px`. Double-click still fits the column. | Slow drag moved the separator from x=430 to x=520. `resize-after-fixed.png`. Unit tests: `separator_point_is_inside_the_resize_handle`, `drag_on_the_painted_separator_resizes_the_column`, `header_and_body_separators_align`. |
| Structure footer | Structure and index footers use the structure row count. Data mode still uses the data page. | Footer reads `1-12 of 12 rows`. `structure-after-fix.png`. |
| Log overscroll | `statement_log` sets `rubber_band = false` before the `ScrollArea`. | After a long wheel-up the top of the log stays on screen. `log-after-overscroll.png`. |
| Close-tab panic | `close_tab` calls `panes.collapse_empty` before later shortcut code. The Escape path re-reads `active_table_index()` instead of the index captured at the start. | Ctrl+W after a split left the process running. `after-close-tab.png`. Unit test: `closing_the_live_pane_restores_the_sibling`. |
| Escape | `consume_escape` on Save As, Settings, Export, Users, Customize Toolbar, New Workspace, the connection form, and delete confirm. The table Delete / Truncate dialog uses it too. Filter panels still take Escape first. | Settings and New Workspace as before. After the rebuild, Escape closed Export, Database users, Customize Toolbar, the connection form, and `Delete "QA SQLite Shop"?`. The connection is still saved. `escape-*-open.png` / `escape-*-closed.png`. |
| Cut | `cut_from_platform` handles `Event::Cut` when a table row is selected and a text field is not focused. | Ctrl+X copied `1\tone\talpha` and staged the delete. `cut-after-fix.png`. |
| SQL dump transaction | `BEGIN`, the following statements, and `COMMIT` share one `ImportTxn` instead of a new pooled connection each time. Postgres and MySQL run their session prelude on that connection. | `qa_dump.sql` inserts `(1, 'from-sql')`. `import-sql-fixed.png`. Unit test: `begin_commit_uses_one_sqlite_connection`. |
| JSON editor Apply | The editor stores the row it was opened on. Apply writes that row, or the whole selection when the opened row is already in it. | Id 4 `meta.vip` became `true` after Apply and Commit. `edit-json-committed.png`. Unit test: `field_editor_writes_the_opened_row_when_nothing_is_selected`. |
| Silent Add files | If `zenity --version` fails, Add files toasts `File dialogs need zenity, which is not installed.` | CSV import with zenity installed still previews and loads 4 rows. The toast branch was not re-clicked, because zenity is on this VM now. |

The boolean chevron was not modified.

## Not a product bug

- The filter column combo does open when the click lands on the control. The first miss was a stale window origin (frame Y=85 vs client Y=57).
- Postgres connect is about 1.4s with `ssl_mode` disable, not a 20s timeout.
- `line N, column N, location N` under the SQL editor is the cursor, not a parse error.
- A welcome card that OCR skipped on one frame was readable after a clean restart. The group header still said `Connections 3`.
