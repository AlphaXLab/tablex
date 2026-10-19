# TableX

TableX is a cross-platform native database client, in the spirit of TablePlus. The desktop window is [egui](https://github.com/emilk/egui) / [eframe](https://github.com/emilk/egui/tree/master/crates/eframe) on wgpu. There is no Electron or webview shell.

See [FEATURES.md](FEATURES.md) for a full inventory of what works in this build.

v1 talks to PostgreSQL, MySQL / MariaDB, and SQLite.

## Architecture

The UI is a thin shell over an engine. Database I/O never runs on the frame thread.

```text
apps/tablex            binary. `cargo run` launches the desktop window.
crates/tablex-ui       egui shell: welcome screen, workspace, SQL editor, grid
crates/tablex-engine   Tokio runtime on a background thread; UI polls events
crates/tablex-drivers  sqlx sessions for Postgres, MySQL/MariaDB, and SQLite
crates/tablex-core     connection model, URL parsing, driver trait, JSON store
```

`DatabaseSession` is the shared driver contract: list schemas, list tables and views, fetch a page of rows, and execute ad-hoc SQL. Postgres, MySQL, and SQLite each implement that trait. The engine stores `Arc<dyn DatabaseSession>` and the UI only sees plain result grids (`CellValue::Text` / `Null`).

Identifiers used to open a table are quoted per engine (`"name"` or `` `name` ``). Ad-hoc SQL is sent as raw SQL because that is what a query editor is for. A bad statement returns an error into the tab; it does not crash the window.

## Stack

| Piece | Choice |
| --- | --- |
| Language | Rust (stable; tested with 1.99) |
| UI | egui + eframe 0.37, dark or light theme, wgpu by default |
| Type | Inter and JetBrains Mono, bundled under the SIL Open Font License (`crates/tablex-ui/assets/fonts/`) |
| Async | Tokio, off the UI thread |
| Drivers | sqlx 0.9 with `runtime-tokio` and rustls (`postgres`, `mysql`, `sqlite`) |
| Persistence | JSON file in the OS data directory, mode `0600` on Unix |

Passwords are in that JSON file today. The same file stores the theme (`dark` or `light`). A sun or moon button on the welcome screen and in the workspace toolbar switches it, and the choice is restored on the next launch. The default is dark. TableX does not follow the operating-system appearance.

The window opens on a connection manager: saved connections are grouped, each row has an engine badge (`Pg`, `Ms`, `Sl`) and an environment tag (`local`, `development`, `staging`, `production`). Double-click or Enter connects. Production connections tint the workspace status pill. Backup and Restore copy a SQLite file to and from a `.bak` beside it; server dumps are not in this version.

Once connected, the workspace has a sidebar (Items, Queries, History) and a field inspector. The toolbar’s left cluster opens the connection list, disconnects, reports that Quick Look is not in this version yet, opens Import, toggles read-only, and filters the tree by schema. A dim **SQL** label sits beside the connection pill (environment, engine, database or file, TLS when the SSL mode says so, and the open table or query). The right side keeps refresh, theme, and the sidebar and inspector toggles. Items starts with a **Search for item...** field and a filter for Tables, Views, and Functions. A table opens as its own grid. Under the grid, a footer has **Filters**, **Columns**, a pager (`<`, limit/offset, `>`), and the row count. The next strip switches **Data**, **Structure**, and **Index**, and offers **+ Row** (or **+ Column** / **+ Index**). A statement log under that strip shows the SQL that loaded the table. **SQL Query** stays a separate center view: the editor on top, a strip with the caret position, row limit, Beautify, and Run Current, then results and that query's own log. The SQL editor is not docked under table grids.

**TODO:** store secrets in the OS keychain (macOS Keychain, Windows Credential Manager, Linux Secret Service) and keep only an id in the JSON file.

## Build and run

```bash
cargo build
cargo test
cargo run
```

`cargo run` from the repository root builds the `tablex` binary and opens the window. The first build compiles the bundled SQLite library and wgpu, so it takes a while.

Linux desktop builds need a C compiler and the usual X11/Wayland client libraries (`libxkbcommon`, `libxcb`). The default renderer is wgpu (Vulkan). A software Vulkan driver such as lavapipe is enough to open the window.

### Demo SQLite database

Launch the app and choose **Open demo database**. TableX creates `tablex-demo.db` under the data directory (`~/.local/share/tablex/demo/` on Linux, with the usual per-OS paths elsewhere), seeds customers and orders, and opens the `customers` table plus a sample query. **Ctrl+Enter** or **Cmd+Enter** runs the active query. Delete that file if you want the seed rows created again.

You can also point a SQLite connection at any existing `.db` file. Leave "Create the file if it is missing" off unless you want a new database.

### PostgreSQL and MySQL

**Create connection**, pick the engine, and fill host, port, user, password, database, SSL mode (`disable`, `prefer`, `require`), group, and environment. Prefer tries TLS and then falls back. URL values `verify-ca` and `verify-full` are stored as `require`; v1 does not pin a custom CA.

The form can import a URL:

```text
postgres://USER:PASSWORD@localhost:5432/dbname?sslmode=prefer
mysql://USER:PASSWORD@127.0.0.1:3306/dbname
mariadb://USER:PASSWORD@127.0.0.1:3306/dbname
sqlite:///absolute/path/to/file.db
```

Do not commit real passwords. The app does not ship credentials.

After connecting, Items lists tables and views. Click a relation to open a grid. The default page is 300 rows. The gear between the page arrows edits **Limit** and **Offset**, and **Go** reloads with that page. **Filters** (Ctrl/Cmd+F) builds a WHERE clause from column, operator (`=`, `<>`, `<`, `>`, Contains, IS NULL, IS NOT NULL), and value. Checked rows are ANDed when you press Apply. Clear reloads the full table. **Columns** (Ctrl/Cmd+Alt+F) shows or hides columns; Clear selects every column and Apply reloads. Click a column header to sort descending, then ascending, then clear the sort. Structure loads column name, type, nullability, default, and key hints. Index lists the table's indexes. Both are read-only in this version. **+ Row**, **+ Column**, and **+ Index** are visible and report that writing is not in this version yet. With no row selected, the inspector shows table size, row count, and comment. Select a row to see its fields. The status pill includes the open table or query name. History lists statements from the session.

**New query** in the Queries sidebar opens an SQL Query tab on the current connection. Read-only blocks writes and imports; table browsing still runs. Run Current executes the statement at the caret. The row limit is **No limit**, 100, 500, 1,000, or 5,000. Beautify rewrites the editor text. Each query tab keeps its own statement log.

### Import

**Import data** opens a full-screen wizard. The source sits on the left and the target on the right.

Working sources:

- **CSV files.** Paste one path per line. Delimiter can auto-detect comma, semicolon, tab, or pipe, or you can pick one. **Has header row** uses the first row as column names.
- **Database.** Pick a saved connection (or the current one), connect it, then copy tables or preview a query result.

JSON / NDJSON, Excel, XML, Query, and Archive appear in the source menu and stay marked “coming soon”.

The target is the current connection or another saved one. Postgres, MySQL/MariaDB, and SQLite are all accepted. Each mapping row chooses **Create table** or **Append rows**, plus the destination table name.

**Generate script** writes `CREATE TABLE` and `INSERT` statements and does not run them. **Run** executes that script on the connected target, one statement at a time, and stops on the first error. Previews and scripts carry at most 2,000 rows per source.

## Tests

```bash
cargo test
```

Unit tests cover URL parsing, identifier quoting, CSV import planning, and the connection file round-trip (including the password redaction in `Debug`). Integration tests open a temporary SQLite file through the driver and through the background engine: create tables, list them, page rows, run SQL, reject a table name that tries to break out of a quoted identifier, and import a CSV into a new table.

PostgreSQL and MySQL are implemented and wired through the same trait and the same connection form. They are not started in the test suite, because that needs a server.

## Known gaps versus TablePlus

Out of scope for v1, and not implemented:

- Redis, MongoDB, and other non-SQL engines
- SSH tunnels and jump hosts
- ER diagrams
- Inline cell editing, multi-row commit, and export
- JSON, Excel, XML, and archive import (CSV and database copy are implemented)
- Autocomplete and a full SQL language service (highlighting is lexical)
- Virtualized grids (results are paged instead; history is kept for the session)
- Cancelling a running query
- Native file picker (paste a SQLite path)
- Custom CA files and hostname pinning for `verify-full`
- OS keychain storage (see the TODO above)

Multiple connections can be saved and opened. Query and table tabs remember which connection they belong to. One background pool is kept per open connection.
