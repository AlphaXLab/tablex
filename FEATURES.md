# TableX — Features in this build

What this branch does. **Working** means you can use it. **Stub** means the control is visible and shows a toast. **Not in this build** means it is absent.

**Engines:** PostgreSQL · MySQL / MariaDB · SQLite · SQL Server · Redis  
**UI:** egui / eframe (native, no Electron) · dark & light themes · Lucide vector icons  
**Stack:** Rust · Tokio off the UI thread · sqlx + rustls · tiberius · redis-rs · russh

---

## 1. Welcome / connection manager

| Feature | Status |
| --- | --- |
| Saved connections list (JSON in OS data dir) | Working |
| Grouped connections | Working |
| Engine badges (`Pg`, `My`, `Sl`, `Ms`, `Rd`) | Working |
| Environment tags (`local`, `development`, `staging`, `production`) | Working |
| Status color swatches | Working |
| Search connections | Working |
| Double-click / Enter to connect | Working |
| Create / edit connection form (TablePlus-style) | Working |
| Import connection from URL (`postgres://`, `mysql://`, `mariadb://`, `sqlserver://` / `mssql://`, `redis://` / `rediss://`, `sqlite://`) | Working |
| SSL modes: `disable`, `prefer`, `require`, `verify-ca`, `verify-full` | Working |
| SQL Server Encrypt + Trust server certificate | Working |
| Redis DB index (0–15) + optional ACL user/password + TLS | Working |
| Open demo SQLite database (seeded customers / orders) | Working |
| Dark / light theme toggle (persisted; default dark) | Working |
| Backup / Restore (SQLite file ↔ `.bak` beside it) | Working |
| Import data (opens wizard; Redis is not a target) | Working |
| Passwords in OS keychain | Working (macOS Keychain, Linux secret-service, Windows Credential Vault, with `0600` file fallback) |
| SSH tunnels / jump hosts (password, private key, SSH agent) | Working |
| Test / Connect with readable errors (DB and SSH distinct) | Working |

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
| Import ▸ From JSON… | Working (JSON array, optional root field) |
| Import ▸ From Excel… | Working (one source per sheet) |
| Import ▸ From SQL Dump… | Working (native file picker, transaction, progress, cancel) |
| Open Import Job… / Save Import Job… | Working (`~/.config/tablex/jobs/*.tablex-import`) |
| Close | Working |

#### Edit

| Item | Status |
| --- | --- |
| Undo / Redo | Working for pending table cell edits (Cmd/Ctrl+Z, Shift+Cmd/Ctrl+Z or Ctrl+Y). Disabled in the Edit menu when the stack is empty. Text fields / SQL editor keep egui’s built-in text undo while focused. Add Row / row-delete staging still TODO |
| Commit / Discard | Working for uncommitted cell edits on the open table (needs a primary key). Redis: Commit applies string / rebuilt hash·list·set·zset values |
| Preview | Stub |
| Add Row / Duplicate Rows | Stub |
| Cut / Paste / Paste to Selected Cells | Stub |
| Copy / Copy Selected Cells | Working (selected row as TSV) |
| Delete | Working when rows are selected (confirm, then `DELETE`). Redis: deletes the selected key |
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
| Run Current Query | Working (Redis: Redis command console) |
| Run All Queries | Working (respects read-only) |
| View Using Encoding | Stub |
| Reload Workspace / Reload Current Tab | Working |
| Reconnect / Disconnect | Working (SSH tunnel closed on disconnect) |

#### Navigate

| Item | Status |
| --- | --- |
| Open Anything | Working (focuses sidebar search) |
| New Tab / Close Tab | Working |
| Show Table Data / Show Table Structure | Working (Structure hidden for Redis) |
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
| Redis: DB indexes `db0`…`db15` with a `keys` browser | Working |
| `+` menu: New Query, New Group, Table, View, Function/Procedure | Working (SQLite has no functions; Redis hides table DDL). Groups are session-only |
| Pin to top | Working for the session (not saved) |
| New query (Queries) | Working |
| Session History statements | Working |
| Right-click a table or view | Working (menu below) |

### Right inspector

| Feature | Status |
| --- | --- |
| Table metadata when no row is selected | Working |
| Selected row field list / editor | Working |
| Redis key value editor (string, hash, list, set, zset; stream read-only) | Working |
| Commit / Discard pending edits | Working |

---

## 3. Table / Redis browser

| Feature | Status |
| --- | --- |
| Data grid with filters, column visibility, sort, pagination | Working |
| SQL Server uses `OFFSET … FETCH NEXT` (not `LIMIT`) | Working |
| Structure view (columns, types, nullability, keys) | Working (SQL engines) |
| Index view | Working (SQL engines) |
| Redis key browser (`key`, `type`, `ttl`, `size`, `preview`) via `SCAN` | Working |
| Row insert / edit / delete (SQL; primary key required for edits) | Working |
| Export current result / tables | Working |
| SQL Query tab | Working |
| Redis command console (rejects `KEYS`) | Working |

---

## 4. Drivers & security

| Feature | Status |
| --- | --- |
| PostgreSQL / MySQL / SQLite via sqlx 0.9 + rustls | Working |
| SQL Server via tiberius + rustls | Working |
| Redis via redis-rs (Tokio + rustls) | Working |
| Verify CA / Verify Full (Postgres); VerifyCa / VerifyIdentity (MySQL) | Working |
| SQL Server encrypt + trust / CA pin | Working |
| Redis TLS (`Require` / `VerifyCa` / `VerifyFull`) | Working |
| SSH local port-forward (russh) for all network engines | Working |
| SSH auth: password, private key (+ passphrase), SSH agent | Working |
| Readable connect errors (login failed, SSH auth failed, TLS) | Working |

---

## 5. Known gaps / stubs

- OS keychain for secrets
- known_hosts UI for SSH (host keys are accepted for the session)
- Redis: no Structure/Index; import target disabled; add-key UI is limited
- Several toolbar/menu items remain stubs (see above)

See [README.md](README.md) for build and connection URL examples.
