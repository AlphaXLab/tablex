# TableX — Features in this build

What this branch does. **Working** means you can use it. **Stub** means the control is visible and shows a toast. **Not in this build** means it is absent.

**Engines (v1):** PostgreSQL · MySQL / MariaDB · SQLite  
**UI:** egui / eframe (native, no Electron) · dark & light themes · Lucide vector icons  
**Stack:** Rust · Tokio off the UI thread · sqlx + rustls

---

## 1. Welcome / connection manager

| Feature | Status |
| --- | --- |
| Saved connections list (JSON in OS data dir) | Working |
| Grouped connections | Working |
| Engine badges (`Pg`, `Ms`, `Sl`) | Working |
| Environment tags (`local`, `development`, `staging`, `production`) | Working |
| Search connections | Working |
| Double-click / Enter to connect | Working |
| Create / edit connection form | Working |
| Import connection from URL (`postgres://`, `mysql://`, `mariadb://`, `sqlite://`) | Working |
| SSL modes: `disable`, `prefer`, `require` | Working |
| Open demo SQLite database (seeded customers / orders) | Working |
| Dark / light theme toggle (persisted; default dark) | Working |
| Backup / Restore (SQLite file ↔ `.bak` beside it) | Working |
| Import data (opens wizard) | Working |
| Passwords in OS keychain | Not in this build (JSON file only; TODO) |
| SSH tunnels / jump hosts | Not in this build |

---

## 2. Workspace chrome

### Toolbar (left → right)

| Control | Status |
| --- | --- |
| Plug — open connection list | Working |
| Circled X — disconnect | Working |
| Eye — Quick Look | Stub (toast) |
| List + arrow — Import | Working (opens wizard) |
| Padlock — read-only session toggle | Working (blocks writes & imports; browsing OK) |
| Database stack — schema filter | Working |
| Dim **SQL** label + connection status pill | Working (env · engine · DB/file · TLS when applicable · open table/query). The pill fills the gap before the right-hand icons. |
| Metrics (bar chart) | Stub (toast) |
| Refresh | Working |
| Search — Open Anything | Working (focuses sidebar search) |
| More (…) — Backup, Restore, Cancel queries, User management, Workspace overview, Customize toolbar, Theme | Backup / Restore / Theme working. Cancel, user management, overview, and customize are stubs |
| Toggle left sidebar / statement log / right inspector | Working (accent when the panel is open) |

### Menu bar (core menus only)

**File · Edit · View · Connection · Navigate**  
On macOS the same items are the system menu bar. (Not included yet: Tools, Theme/Plugins, Help.)

Shortcuts: **Ctrl** on Linux/Windows, **Cmd** on macOS. While a text field is focused, most shortcuts are skipped (except line comment and run current query). Shift chords stay specific: Shift+Ctrl+Z does not also fire Ctrl+Z.

#### File

| Item | Status |
| --- | --- |
| Open… | Working |
| Open Recent | Working |
| Save As… | Stub |
| New Workspace | Stub |
| New SQL Viewer | Working |
| Backup… | Working |
| Restore… | Working |
| Export ▸ Export Tables… (Shift+Ctrl+E / ⇧⌘E) | Working (dialog below) |
| Export ▸ Export this Table with Column Selection… | Working (same dialog, one table, column checklist) |
| Import ▸ From CSV… | Working (wizard) |
| Import ▸ From JSON… | Working (wizard entry; JSON import source still “coming soon” in wizard) |
| Import ▸ From SQL Dump… | Working (native file picker, transaction, progress, cancel) |
| Close | Working |

#### Edit

| Item | Status |
| --- | --- |
| Undo / Redo | Stub |
| Commit / Discard | Working for uncommitted cell edits on the open table (needs a primary key) |
| Preview | Stub |
| Add Row / Duplicate Rows | Stub |
| Cut / Paste / Paste to Selected Cells | Stub |
| Copy / Copy Selected Cells | Working (selected row as TSV) |
| Delete | Working when rows are selected (confirm, then `DELETE`) |
| Select All | Stub |
| Toggle Line Comment | Working (SQL Query tab) |
| Toggle Block Comment | Stub |
| Increase / Decrease Font Size | Working |
| Find… | Working on table tab (opens Filters) |
| Find and Replace… / Find Next / Find Previous | Stub |
| Find Items in left sidebar… | Working |
| Transformations / Speech | Not in this build |

#### View

| Item | Status |
| --- | --- |
| Toggle Left Sidebar | Working |
| Toggle Right Sidebar | Working |
| Toggle Bottom Sidebar (statement log) | Working |
| Toggle Query Results Pane | Working |
| Enter Full Screen | Working (F11 on Linux here) |

#### Connection

| Item | Status |
| --- | --- |
| New… / Edit… | Working |
| Open a Database… | Working |
| Open a Connection… | Working |
| Run Current Query | Working |
| Run All Queries | Working (respects read-only) |
| View Using Encoding | Stub |
| Reload Workspace / Reload Current Tab | Working |
| Reconnect / Disconnect | Working |

#### Navigate

| Item | Status |
| --- | --- |
| Open Anything | Working (focuses sidebar search) |
| New Tab / Close Tab | Working |
| Show Table Data / Show Table Structure | Working |
| Select Next / Previous Tab | Working |
| Select Tab 1–9 | Working |
| Select Next / Previous Pane | Stub |
| Go Back / Go Forward | Stub |
| Select Next / Previous Workspace | Stub |
| Split Pane Right | Stub |

### Left sidebar

| Feature | Status |
| --- | --- |
| Tabs: Items / Queries / History | Working |
| Search placeholder **Search for item...** | Working |
| Magnifying glass + sliders filter (Functions / Tables / Views) | Working |
| Tree sections: Functions, Tables, Views | Working |
| `+` menu: New Query, New Group, Table, View, Function/Procedure | Working (SQLite has no functions, so that item is disabled there). Groups are session-only |
| Pin to top | Working for the session (not saved) |
| New query (Queries) | Working |
| Session History statements | Working |
| Right-click a table or view | Working (menu below) |

### Right inspector

| Feature | Status |
| --- | --- |
| Search for field… | Working |
| No row selected → table meta (data size, index size, total size, rows, comment) | Working |
| Row selected → editable field values | Working (NULL toggle, text fields). Commit / Discard in the inspector and in Edit. Writes need a primary key and are blocked while read-only |

---

## 3. Table tabs

Layout (top → bottom): **grid → one footer row (Data \| Structure \| Index, then Filters, Columns, pager) → statement log**. The grid is clipped above the footer and the log, so they do not paint over the rows.

| Feature | Status |
| --- | --- |
| Open table / view as its own tab | Working |
| Sticky header, zebra rows, grid lines, resizable columns | Working |
| NULL in italics; row selection | Working |
| Default page size 300 | Working |
| Pager `<` / gear / `>` | Working |
| Limit / Offset popover + **Go** (reloads `LIMIT`/`OFFSET`) | Working |
| Row count text (`1–N of M rows`) | Working |
| **Filters** (Ctrl/Cmd+F): column, operator (`=`, `<>`, `<`, `>`, Contains, `IS NULL`, `IS NOT NULL`), value, Apply, Clear | Working (AND of checked rows) |
| **Columns** (Ctrl/Cmd+Alt+F): show/hide columns, Clear all, Apply | Working |
| Header click sort: desc → asc → off | Working |
| **Data** mode | Working |
| **Structure** mode (name, type, nullability, default, key hints) | Working (read-only) |
| **Index** mode (index list; SQLite PK as `PRIMARY`) | Working (read-only) |
| **+ Row** / **+ Column** / **+ Index** | Stub (toast) |
| Bottom statement log | Working. Each entry is a timestamp on its own line and the SQL indented under it. Failed statements stay red |
| Inline cell edit | Working (double-click a cell, or edit in the right inspector). Commit writes `UPDATE`s for dirty cells. Needs a primary key |
| Delete selected rows | Working (confirm) |
| Duplicate rows | Stub |
| Foreign-key follow / Quick Look | Not in this build (Quick Look toast only) |
| Export | Working (File menu and the sidebar Export submenu) |

---

## 4. SQL Query (separate center view)

Opened from **New query** in the Queries sidebar — **not** a global console under table grids.

| Feature | Status |
| --- | --- |
| Editor with line numbers | Working |
| Lexical SQL highlighting | Working |
| Caret strip (line, column, location) | Working |
| Row limit: No limit · 100 · 500 · 1,000 · 5,000 | Working |
| Beautify | Working |
| Run Current (Ctrl/Cmd+Enter) | Working |
| Result grid for row-returning statements | Working |
| Per-query-tab statement log | Working |
| Run All Queries | Working |
| Autocomplete / full language service | Not in this build |
| Cancel running query | Not in this build |

---

## 5. Import wizard (DbGate-inspired)

Full-screen: source left · target right · flow arrow · mapping grid · **Generate script** · **Run**.

| Feature | Status |
| --- | --- |
| Source: CSV (paths, delimiter auto-detect, header row) | Working |
| Source: another database / current connection (tables or query preview) | Working |
| Source: JSON / NDJSON, Excel, XML, Query, Archive | Visible, labeled coming soon |
| Target: current or saved connection (PG / MySQL / SQLite) | Working |
| Mapping: Create table or Append rows | Working |
| Generate script (`CREATE TABLE` / `INSERT`, no execute) | Working |
| Run (executes script one statement at a time; stops on first error) | Working |
| Read-only blocks Run | Working |
| Preview / script row cap (~2,000 per source) | Working |
| Sidebar **Import ▸ From CSV…** | Working (opens this wizard with that table as the target, Append rows) |

---

## 5b. Export

Opened from **File ▸ Export** or a table’s **Export** submenu. Shift+Ctrl+E (⇧⌘E on macOS) opens Export Tables from either place.

| Feature | Status |
| --- | --- |
| Choose tables (current one starts selected) | Working |
| Export this table with a column checklist | Working |
| CSV (header row, delimiter, NULL text) | Working |
| JSON (NULL as JSON null, or as the NULL text) | Working |
| SQL INSERT, optional CREATE TABLE | Working |
| Output file, or a folder when more than one table is selected | Working. Browse opens a native dialog (zenity on Linux, the system panel on macOS). The path can also be typed |
| Reads up to 100,000 rows per table | Working (toast says when a table was truncated) |

## 5c. Import a SQL dump

**Import ▸ From SQL Dump…** picks a `.sql` file and runs it on the focused connection.

| Feature | Status |
| --- | --- |
| Split on semicolons outside quotes, `--` / `#` / `/* */` comments, and `$tag$` bodies | Working (PostgreSQL, MySQL, SQLite dumps) |
| Run inside a transaction, then commit | Working. If the file already has `BEGIN` / `COMMIT`, those statements run as written |
| Progress bar and Cancel | Working. Cancel rolls back when TableX opened the transaction. The current statement finishes first; the engine has no mid-statement cancel |
| Stop at the first error and show the line | Working |
| Console log | Working, summarized (`-- import file — N statements`, a line every 50 statements, then the result). The dump itself is not copied into the log |
| Read-only | Blocks the import |

## 5d. Sidebar table menu

Right-click one table or view. Shift-click and Ctrl/Cmd-click change the selection used by Truncate and Delete.

| Item | Status |
| --- | --- |
| Open in new tab / Open structure | Working |
| Item overview (rows, sizes, comment, DDL) | Working |
| Copy name (every selected name) | Working |
| Pin to top / Unpin | Working for the session |
| Export ▸ Export Tables… / Export this Table with Column Selection… | Working |
| Import ▸ From CSV… / From SQL Dump… | Working |
| New ▸ Table, View, Function/Procedure, New Group | Same as the sidebar `+` menu |
| Copy Script As ▸ CREATION, DROP, TRUNCATE, Laravel Migration | Working (copied to the clipboard). TRUNCATE is commented out on SQLite. Laravel is a PHP migration from the column catalog |
| Clone… | Working (`CREATE TABLE … AS SELECT` plus indexes) |
| Truncate… / Delete… | Working after confirm. Views are skipped. SQLite uses `DELETE FROM` |
| Generate diagram ▸ ER diagram | Stub (toast) |

---

## 6. Drivers & engine

| Feature | Status |
| --- | --- |
| List schemas / tables / views | Working |
| Page rows with quoted identifiers | Working |
| Ad-hoc SQL execution | Working |
| Background Tokio pool per open connection | Working |
| Multiple saved connections; tabs remember connection | Working |
| Postgres & MySQL in product UI | Working |
| Postgres & MySQL in automated test suite | Not started in CI (needs a server) |

---

## 7. Build, run, tests

```bash
cargo build
cargo test
cargo run
```

| Feature | Status |
| --- | --- |
| Unit tests (URL parse, quoting, CSV planning, connection file, SQL dump splitter, CSV/SQL exporters) | Working |
| Integration tests (temp SQLite via driver + engine, CSV import) | Working |
| Bundled Inter + JetBrains Mono (OFL) | Working |
| Lucide icons (ISC) | Working |

---

## 8. Explicitly out of scope for this build

- Redis, MongoDB, and other non-SQL engines  
- SSH tunnels and jump hosts  
- ER diagrams / Metrics Board / Process List / User Management (TablePlus Tools)  
- OS keychain for secrets  
- Custom CA / `verify-full` hostname pinning  
- Native file picker for every path (export and SQL dump use one; other paths are still typed)  
- Cancel a single statement while it is running  
- Virtualized unlimited grids (paging used instead)  
- Plugin system  

---

## Quick “what can I do today?”

1. Save PG / MySQL / SQLite connections (or open the demo DB).  
2. Browse tables with Filters, Columns, sort, Limit/Offset, Structure, Index, and a statement log.  
3. Run SQL in a dedicated Query tab (Beautify, limits, results + log).  
4. Import CSV or copy from another DB via the wizard (Generate script or Run). Import a `.sql` dump from the File menu or a table’s Import submenu.  
5. Export tables to CSV, JSON, or SQL (Shift+Ctrl+E), including a column checklist for one table.  
6. Edit cells in the grid or the right inspector, then Commit. Toggle read-only, theme, and sidebars.

Anything marked **Stub** shows a toast that it is not in this version yet.
