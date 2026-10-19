# TableX — Features in this build

Inventory of what ships on `main` after [PR #2](https://github.com/AlphaXLab/tablex/pull/2) (squash merge `8b24cf9`, 2026-10-20).  
Scope: **working** vs **visible but stubbed** vs **not in this build**.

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
| Database stack — schema / tree filter | Working |
| Dim **SQL** label + connection status pill | Working (env · engine · DB/file · TLS when applicable · open table/query) |
| Refresh | Working |
| Theme (sun/moon) | Working |
| Toggle left sidebar | Working |
| Toggle right inspector | Working |

### Menu bar (core menus only)

**File · Edit · View · Connection · Navigate**  
(Not included yet: Tools, Theme/Plugins, Help.)

Shortcuts: **Ctrl** on Linux/Windows, **Cmd** on macOS. While a text field is focused, most shortcuts are skipped (except line comment and run current query).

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
| Export ▸ Export Tables… | Stub |
| Export ▸ Export this Table with Column Selection… | Stub |
| Import ▸ From CSV… | Working (wizard) |
| Import ▸ From JSON… | Working (wizard entry; JSON import source still “coming soon” in wizard) |
| Import ▸ From SQL Dump… | Stub |
| Close | Working |

#### Edit

| Item | Status |
| --- | --- |
| Undo / Redo | Stub |
| Commit / Discard / Preview | Stub |
| Add Row / Duplicate Rows | Stub |
| Cut / Paste / Paste to Selected Cells | Stub |
| Copy / Copy Selected Cells | Working (selected row as TSV) |
| Delete / Select All | Stub |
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
| New query (Queries) | Working |
| Session History statements | Working |

### Right inspector

| Feature | Status |
| --- | --- |
| Search for field… | Working |
| No row selected → table meta (data size, index size, total size, rows, comment) | Working |
| Row selected → field values | Working |

---

## 3. Table tabs

Layout (top → bottom): **grid → Filters/Columns/pager footer → Data \| Structure \| Index + add button → statement log**.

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
| Bottom statement log (`SELECT`, `COUNT(*)`, size/comment queries) | Working |
| Inline cell edit / multi-row commit / duplicate / delete | Not in this build |
| Foreign-key follow / Quick Look | Not in this build (Quick Look toast only) |
| Export from table | Not in this build |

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
| Unit tests (URL parse, quoting, CSV planning, connection file) | Working |
| Integration tests (temp SQLite via driver + engine, CSV import) | Working |
| Bundled Inter + JetBrains Mono (OFL) | Working |
| Lucide icons (ISC) | Working |

---

## 8. Explicitly out of scope for this build

- Redis, MongoDB, and other non-SQL engines  
- SSH tunnels and jump hosts  
- ER diagrams / Metrics Board / Process List / User Management (TablePlus Tools)  
- Inline editing, commit/discard workflow, multi-row write  
- Full Export UX  
- OS keychain for secrets  
- Custom CA / `verify-full` hostname pinning  
- Native OS file picker (paths are typed / pasted)  
- Virtualized unlimited grids (paging used instead)  
- Plugin system  

---

## Quick “what can I do today?”

1. Save PG / MySQL / SQLite connections (or open the demo DB).  
2. Browse tables with Filters, Columns, sort, Limit/Offset, Structure, Index, and a statement log.  
3. Run SQL in a dedicated Query tab (Beautify, limits, results + log).  
4. Import CSV or copy from another DB via the wizard (Generate script or Run).  
5. Toggle read-only, theme, and sidebars; use the core menus for the wired actions above.

Anything marked **Stub** shows a toast that it is not in this version yet.
