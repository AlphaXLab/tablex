# TableX

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/icons/wordmark-dark-transparent.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/icons/wordmark-light-transparent.png">
    <img alt="TableX" src="assets/icons/wordmark-light-transparent.png" width="360">
  </picture>
</p>

TableX is a cross-platform native database client, in the spirit of TablePlus. The desktop window is [egui](https://github.com/emilk/egui) / [eframe](https://github.com/emilk/egui/tree/master/crates/eframe) on wgpu. There is no Electron or webview shell.

See [FEATURES.md](FEATURES.md) for a full inventory of what works in this build.

Supported databases: PostgreSQL, MySQL / MariaDB, SQLite, Microsoft SQL Server, and Redis.

## Architecture

The UI is a thin shell over an engine. Database I/O never runs on the frame thread.

```text
apps/tablex            binary. `cargo run` launches the desktop window.
crates/tablex-ui       egui shell: welcome screen, workspace, SQL editor, grid
crates/tablex-engine   Tokio runtime on a background thread; UI polls events
crates/tablex-drivers  sessions for Postgres, MySQL, SQLite, SQL Server, Redis (+ SSH tunnels)
crates/tablex-core     connection model, URL parsing, driver trait, JSON store
```

`DatabaseSession` is the shared driver contract: list schemas, list tables and views (or Redis DB indexes / keys), fetch a page of rows, and execute ad-hoc SQL or Redis commands. Each engine implements that trait. The engine stores `Arc<dyn DatabaseSession>` and the UI only sees plain result grids (`CellValue::Text` / `Null`). Optional SSH tunnels (russh) wrap the session and tear down on disconnect.

Identifiers used to open a table are quoted per engine (`"name"`, `` `name` ``, or `[name]`). Ad-hoc SQL / Redis commands are sent as raw text because that is what a query editor is for. A bad statement returns an error into the tab; it does not crash the window.

## Stack

| Piece | Choice |
| --- | --- |
| Language | Rust (stable; tested with 1.99) |
| UI | egui + eframe 0.37, dark or light theme, wgpu by default |
| Type | Inter and JetBrains Mono, bundled under the SIL Open Font License (`crates/tablex-ui/assets/fonts/`) |
| Async | Tokio, off the UI thread |
| Drivers | sqlx 0.9 + rustls (Postgres, MySQL, SQLite); tiberius + rustls (SQL Server); redis-rs (Redis); russh (SSH tunnels) |
| Persistence | JSON file in the OS data directory, mode `0600` on Unix |

Passwords (and SSH passwords / key passphrases) are in that JSON file today when storage is "Store in TableX config". The same file stores the theme (`dark` or `light`). A sun or moon button on the welcome screen and in the workspace toolbar switches it, and the choice is restored on the next launch. The default is dark. TableX does not follow the operating-system appearance.

The window opens on a connection manager: saved connections are grouped, each row has an engine badge (`Pg`, `My`, `Sl`, `Ms`, `Rd`) and an environment tag (`local`, `development`, `staging`, `production`). Double-click or Enter connects. Production connections tint the workspace status pill. Backup and Restore copy a SQLite file to and from a `.bak` beside it; server dumps are not in this version.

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

### macOS title bar and menu name

On macOS the window uses a unified title bar (traffic lights in the 40pt toolbar). Launch the bundled app so the menu bar reads **TableX**:

```bash
./scripts/run-mac.sh
```

A bare `cargo run` / `./target/release/tablex` still shows lowercase **tablex** in the menu bar (AppKit uses the executable name when there is no `CFBundleName`). See `docs/macos-chrome.md`. To capture before/after screenshots on a Mac:

```bash
./scripts/mac-verify-titlebar.sh
```

### CI and releases

GitHub Actions builds and tests on Linux and Windows for every PR; macOS CI runs on `main` pushes (macOS minutes are 10×). Tagged releases (`vX.Y.Z`) produce macOS universal DMG/ZIP, Linux tar.gz, and Windows zip on the GitHub Release. See [RELEASING.md](RELEASING.md) for the bump/tag steps and how to open an **unsigned** macOS app (right-click → Open, or `xattr -dr com.apple.quarantine`).

### Demo SQLite database

Launch the app and choose **Open demo database**. TableX creates `tablex-demo.db` under the data directory (`~/.local/share/tablex/demo/` on Linux, with the usual per-OS paths elsewhere), seeds customers and orders, and opens the `customers` table plus a sample query. **Ctrl+Enter** or **Cmd+Enter** runs the active query. Delete that file if you want the seed rows created again.

You can also point a SQLite connection at any existing `.db` file. Leave "Create the file if it is missing" off unless you want a new database.

### PostgreSQL, MySQL, SQL Server, and Redis

**Create connection**, pick the engine, and fill the per-engine fields (host, port, user, password, database / DB index, SSL or Encrypt options), group, and environment.

SSL modes are `disable`, `prefer`, `require`, `verify-ca`, and `verify-full`. Postgres maps them 1:1; MySQL maps `verify-full` to `VerifyIdentity`. SQL Server uses **Encrypt** and **Trust server certificate** (with an optional CA when not trusting). Redis uses plain TCP for `disable` and TLS for `require` / verify modes.

Check **Over SSH** to open a local port-forward through a bastion (password, private key + optional passphrase, or SSH agent). SQLite has no SSH option. SSH secrets follow the same password-storage choice as the DB password.

The form can import a URL:

```text
postgres://USER:PASSWORD@localhost:5432/dbname?sslmode=verify-full
mysql://USER:PASSWORD@127.0.0.1:3306/dbname
mariadb://USER:PASSWORD@127.0.0.1:3306/dbname
sqlserver://sa:PASSWORD@localhost:1433/shop?encrypt=true&trustServerCertificate=true
redis://:PASSWORD@127.0.0.1:6379/0
rediss://127.0.0.1:6379/0
sqlite:///absolute/path/to/file.db
```

Do not commit real passwords. The app does not ship credentials.

After connecting, Items lists schemas and tables/views (or Redis `db0`…`db15` with a `keys` browser). Click a relation to open a grid. The default page is 300 rows. SQL Server pages with `OFFSET` / `FETCH NEXT`. Redis browses keys with `SCAN` (never `KEYS`). Structure and Index are for SQL engines; Redis shows key type, TTL, and value in the right pane. The **SQL Query** tab is a Redis command console when the engine is Redis.

**New query** in the Queries sidebar opens an SQL Query / Redis console tab on the current connection. Read-only blocks writes and imports; table browsing still runs. Run Current executes the statement at the caret. The row limit is **No limit**, 100, 500, 1,000, or 5,000. Beautify rewrites the editor text. Each query tab keeps its own statement log.

### Import

**Import data** opens a full-screen wizard. The source sits on the left and the target on the right.

Working sources:

- **CSV files.** Paste one path per line. Delimiter can auto-detect comma, semicolon, tab, or pipe, or you can pick one. **Has header row** uses the first row as column names.
- **Database.** Pick a saved connection (or the current one), connect it, then copy tables or preview a query result.

JSON lines, JSON (array or a root field), Excel (one source per sheet), and XML (item element) import as well. Query and Archive stay marked “coming soon”. File targets write CSV, JSON lines, JSON, SQL INSERT, or Excel into a folder.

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
