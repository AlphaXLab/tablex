# TableX vs TablePlus audit

Measurements are from the running app at `WINIT_X11_SCALE_FACTOR=1` (1 CSS pixel = 1 pt) and from the Retina references in `uploads/tableplus-ref.tgz` (DPI 144, so divide pixels by 2). TablePlus shortcut names follow [Shortcut keys](https://docs.tableplus.com/utilities/shortcut-keys). On Linux, Command is Ctrl.

The top toolbar spacing is intentionally unchanged (open PR #27). The macOS native title bar is out of scope. The grid value menu and the sidebar value menu still share `value_menu.rs` `items()`.

## Visual

| Area | TablePlus (measured) | TableX after | Result |
| --- | --- | --- | --- |
| Grid row pitch | 48 px @2× = 24 pt | Bands at y=127, 151, 175, 199 on `after-grid.png`: 24 px each | Fixed |
| Header band | 48 px @2× = 24 pt, fill (29,29,29) `#1d1d1d` | y=103–126 (24 px), pixel (29,29,29) | Fixed |
| Base row | (30,30,30) `#1e1e1e` | (30,30,30) | Fixed |
| Zebra row | (41,41,41) `#292929` | (41,41,41) on odd rows | Fixed |
| Horizontal rules | Color change only, no extra stroke | No per-row stroke | Fixed |
| Sidebar background | (37,37,37) `#252525` | (37,37,37) at (40,200) | Fixed |
| Body text | ~`#dedede` | Value-menu and grid glyphs sample (222,222,222) | Fixed |
| Sidebar row pitch | Often 40 px @2× = 20 pt | Relation rows allocated at 20 pt | Fixed in code; not re-measured row-by-row |
| Welcome buttons | 76 px fill @2× = 38 pt, gap ~11 pt | Button fill at x=240 is 36 px, gap 16 px (`after-welcome.png`) | Not exact. `wide_button` targets 38 pt; the painted fill reads 36 and the gap is still 16. Left as a remainder so the toolbar and welcome structure stay put |
| Welcome left panel | Divider ~288 pt | `exact_size` 288 | Fixed in code |
| Connection sheet | Reference image 503×392 (no DPI) | Outer span x=471–967 = 497 px on `after-connection.png`. Content width constant is 480 | Close. Password row stays inside the fixed width |
| Context / overflow rows | Tighter than the old 28 pt rows | Menu rows allocated at 22 pt. Value menu stays 26 | Fixed in code |
| Footer | One row (Data, Structure, +Row, Filters, Columns, count, pager) | One row, “1-4 of 4 rows” on `after-grid.png`. Old two-row complaint is gone | Fixed (already one row; reconfirmed) |
| In-window File/Edit/View menu | macOS system menu | Linux egui menu bar kept | Not changed. Native macOS title bar skipped |
| Toolbar icon pitch | Separate PR | `TOOLBAR_*` and `toolbar()` spacing not edited | Not in this PR |

Selection fill is `#3a6284`. That is a chosen dark-theme blue, not a pixel sampled from a TablePlus selection shot.

## Behavior

Evidence files are under `/tmp/tablex-shots/` unless noted. Shortcuts below are the Linux chords actually sent.

| Check | Expected (TablePlus) | Actual | Result | Evidence |
| --- | --- | --- | --- | --- |
| Ctrl+E new SQL tab | ⌘E opens a SQL tab | New SQL tab opened | Pass | `beh2-ctrl-e.png` |
| Ctrl+T new tab | ⌘T new tab | New SQL tab opened | Pass | `beh2-ctrl-t.png` |
| Ctrl+Enter run current | ⌘Return runs the statement at the cursor. On a table with the editor unfocused, TablePlus opens a SQL tab; here a table reloads | Query tab ran the statement under the cursor (city New York). Table tab reloads | Pass | `beh2-run-current.png` |
| Ctrl+Shift+Enter run all | ⌘Shift+Return runs every statement | The script is one `execute`. The grid shows the last result set only | Not fixed. The engine returns one result set, so multiple result tabs are not available | `beh2-run-all.png` |
| Ctrl+R | Docs: ⌘R reloads the workspace. It is not Run | Not remapped to Run. Run stays on Ctrl+Enter / Ctrl+Shift+Enter | Pass against the docs. The request’s “⌘R runs” does not match the TablePlus shortcut page | — |
| Ctrl+I beautify (SQL tab) | ⌘I beautifies SQL | Toast “Beautified SQL.” with broken SELECT/FROM/WHERE | Pass | `beh2-beautify.png` |
| Ctrl+F find (SQL tab) | ⌘F finds in the editor | Find bar opened; cursor moved | Pass | `beh2-find.png` |
| SQL error | Error text, statement not applied | Banner `(code: 1) no such column: nope` | Pass | `beh2-sql-error.png` |
| Autocomplete | Suggestion popup while typing | No completion UI | Not fixed. There is no completion index or popup | — |
| Cancel query | ⌘. / overflow “Cancel running queries…” | Overflow action toasts “Canceling running queries isn't in this version yet.” | Not fixed. `EngineHandle` can cancel an import, not a statement | code path in `workspace.rs` |
| Ctrl+F filters (table) | ⌘F opens filters on table data | Filter row opened | Pass | `beh5-f.png` |
| Several filter rows | AND of conditions, Apply and Clear | `city Contains o` AND `city <> London` → “1 of 2 rows”, Grace (New York) visible. Clear restored “1 of 4 rows” | Pass | `beh5-applied.png`, `beh5-cleared.png` |
| Operators | = <> < > Contains IS NULL IS NOT NULL | Those labels are in the operator menu | Pass | `beh5-op-big.png` |
| Raw SQL filter | A raw predicate ANDed in | Operator “Raw SQL” was clipped by the default combo height. Combo height is now 280. `id = 1` → “1-1 of 1 rows”, Ada only | Pass after the fix | `beh6-rawapply.png` |
| Limit / offset | Popover, Go | Limit 2 offset 2 → “3-4 of 4 rows” earlier; after restart the popover shows Limit 300, Offset, Go | Pass | `beh3-page.png`, `after-limit.png` |
| Header sort | Click cycles the sort | Name header reordered rows | Pass | `beh3-sort.png` |
| Column resize | Drag the header edge | Name separator moved from x=402 to x=500; later columns shifted with it | Pass | `beh5-resize.png` vs `beh5-resize2.png` |
| Inline edit, Tab, Esc | Return/Tab edits; Esc cancels | Tab moved the editor; Esc closed it and kept the pending name | Pass | `beh3-tab.png`, `beh3-esc.png` |
| Ctrl+S commit | ⌘S commits | Toast “Committed.” SQLite had the new name (later restored to Grace Hopper) | Pass | `beh3-commit.png` |
| Undo / redo | ⌘Z / ⌘Shift+Z | Commit button left after undo and came back after redo | Pass | `beh3-undo.png`, `beh3-redo.png` |
| Discard | ⌘Shift+Delete, or the Discard button | Button toast “Discarded uncommitted edits.” | Pass | `beh5-empty-discard.png` |
| Ctrl+Backspace delete rows | Delete or ⌘Delete deletes rows, not the table | A delete was staged (Commit appeared). Row count stayed 4 after Discard | Pass | `beh3-delete.png` |
| Select all | ⌘A | “4 of 4 rows selected” | Pass | `beh2-selectall.png` |
| Copy TSV | Copy | Clipboard `2\tGrace Hopper\tgrace@example.com\tNew York` via the Copy event (egui-winit swallows Ctrl+C) | Pass | clipboard after `beh3-copy.png` |
| Copy as CSV | Menu item | `2,Grace HopperZ,grace@example.com,New York` | Pass | clipboard |
| Copy as SQL INSERT | Menu item | `INSERT INTO "customers" (...) VALUES ('2', ...)` | Pass. Integer literals are quoted as text | clipboard |
| Paste, NULL vs empty | Paste rows; NULL is not an empty string | Pasting `9\tPat\t\tNULL` onto a selected row staged id/name, left email empty, and painted city as NULL | Pass | `beh3-paste-grid.png` |
| Duplicate row | ⌘D | A second copy of the selected loaded row was staged | Pass when a loaded row is selected | `beh2-dup2.png` |
| Set NULL / Empty / DEFAULT | Value menu, same items in the grid and the sidebar | Menu shows NULL, Empty, DEFAULT, Manual Input, Copy, Open in Editor. NULL is grey on NOT NULL text columns (name/email/city are NOT NULL in the demo). Empty staged Commit; Discard restored the cell | Pass | `beh5-vm3c.png`, `beh5-empty.png` |
| Add column with SQL preview | Preview ALTER, then run | Dialog preview `ALTER TABLE "customers" ADD COLUMN "note" TEXT`. Run added the column (later dropped) | Pass | `beh3-schema-sql.png` |
| Drop column | Preview DROP COLUMN, then run | Preview text was the right statement. A Run returned SQLite `no such column: ""note""`, which is what SQLite prints after the column is already gone. The column is not in the table now. Rename and index changes have unit tests and the same dialog, and were not clicked again after that | Drop is not a clean pass. Rename / add index / drop index were not re-clicked in the UI | `beh3-drop-sql.png`, `table_sql.rs` tests |
| Sidebar search | Filters the tree | “order” hid customers and left `customer_orders` | Pass | `beh3-search.png` |
| Sidebar context | Open, copy name, export/import, truncate/drop with confirm | Menu: Open in new tab, Open structure, item overview, Copy name, Pin to top, Export, Import, New, Copy Script As, Clone, Truncate, Delete, Generate diagram. Copy name put `customers` on the clipboard. Truncate opened `DELETE FROM "orders";` with Cancel; counts stayed 4 and 5 | Pass | `after-ctx.png`, `beh3-trunc-confirm.png` |
| Schema switch | Pick a schema | Toolbar schema menu showed “All schemas” and “main” while the demo was connected. Saving a different connection used to point this menu at the unsaved profile (“Connect to list schemas.”). Focus now follows the open tab | Pass after the fix | `beh6-main2.png` |
| Connection SSL / SSH fields | SSL mode, key/cert/CA, Over SSH | PostgreSQL sheet shows SSL mode PREFERRED, Key/Cert/CA, and Over SSH (host, port 22, auth, password) | Pass | `beh3-conn.png`, `beh3-ssh.png` |
| Test / Save / persistence | Test, Save, still there after restart | SQLite “Audit SQLite” tested (“Connection successful”), saved, and was on the welcome list after a process restart next to “Demo SQLite” | Pass | `beh5-test.png`, `beh6-welcome.png`, `connections.json` |
| Connect to Postgres | Connect | Not completed. This VM rejects password auth for user postgres, so Test/Connect against Postgres was not a fair check | Not run | — |
| Export | File → Export writes a real file | Ctrl+Shift+E, path `/tmp/tablex-export/customers.csv`, file contained the four customer rows including “New York” | Pass | `beh4-export-done.png`, the csv |
| Import round trip | Import that file and read the rows back | The xdg file portal did not open (portal package left unconfigured in this VM). Dropping `customers.csv` from Thunar onto Import previewed 4 rows. Run created a table and inserted Ada, Grace HopperZ, Margaret, Katherine with the same emails and cities. The extra table was dropped afterward | Pass via drop. The Add files dialog itself did not appear here | `beh4-drop.png`, `beh4-import-run.png`, sqlite |
| Refresh keeps scroll | Reload does not jump to the top | Scroll state is stored per tab. The demo has four rows, so there is nothing to scroll. Not visually proven | Not proven. Not treated as a failure | — |
| Read-only, metrics, quick look, many Edit/File stubs | Each label does the named thing | Save As, Workspaces, Cut, Find and Replace, Block Comment, Encoding, Select Pane, Go Back/Forward, Split Pane, Quick Look, Settings, Generate diagram, user management, and cancel-queries still toast that they are not in this version | Not fixed. Each one is a product surface of its own, larger than the grid/filter/SQL gaps fixed here | menu model |

Welcome still has “Import data…”, which the TablePlus welcome shot does not list (Backup, Restore, Create connection). It was left in place.

## What this PR changes

- Dark grid chrome: 24 pt rows and header, `#1e1e1e` / `#292929` / `#1d1d1d` / `#252525`, no extra horizontal rules. Row layout spacing is 0 so the 24 pt pitch is not padded by the 4 pt theme gap.
- Grid editing: Tab/Shift+Tab and Enter move the editor; Esc cancels; copy TSV/CSV/SQL INSERT; paste with NULL vs empty; duplicate; select all.
- Filters: Raw SQL operator, taller operator menu, filters kept across a structure visit.
- Structure dialog: add/rename/drop column and add/drop index, with the SQL shown before Run.
- SQL tab: Ctrl+E, find bar, beautify on Ctrl+I.
- Saving a connection no longer steals the open tab’s connection (schema menu, export, sidebar).

Toolbar layout constants and `toolbar()` spacing are untouched.
