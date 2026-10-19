# TableX

TableX is a cross-platform native database client, in the spirit of TablePlus. The desktop window is [egui](https://github.com/emilk/egui) / [eframe](https://github.com/emilk/egui/tree/master/crates/eframe) on wgpu. There is no Electron or webview shell.

See [FEATURES.md](FEATURES.md) for a full inventory of what works in this build.

v1 talks to PostgreSQL, MySQL / MariaDB, and SQLite.

## Architecture

The UI is a thin shell over an engine. Database I/O never runs on the frame thread.

```text
apps/tablex            binary. `cargo run` launches the desktop window.
crates/tablex-ui       egui shell: connections, schema tree, tabs, SQL editor, grid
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
| Async | Tokio, off the UI thread |
| Drivers | sqlx 0.9 with `runtime-tokio` and rustls (`postgres`, `mysql`, `sqlite`) |
| Persistence | JSON file in the OS data directory, mode `0600` on Unix |

Passwords are in that JSON file today. The same file stores the theme (`dark` or `light`). The toolbar button **Theme: Dark** / **Theme: Light** switches it, and the choice is restored on the next launch. The default is dark. TableX does not follow the operating-system appearance.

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

Launch the app and choose **Open demo**. TableX creates `tablex-demo.db` under the data directory (`~/.local/share/tablex/demo/` on Linux, with the usual per-OS paths elsewhere), seeds customers and orders, and opens the `customers` table plus a sample query. **Ctrl+Enter** or **Cmd+Enter** runs the active query. Delete that file if you want the seed rows created again.

You can also point a SQLite connection at any existing `.db` file. Leave "Create the file if it is missing" off unless you want a new database.

### PostgreSQL and MySQL

**New connection**, pick the engine, and fill host, port, user, password, database, and SSL mode (`disable`, `prefer`, `require`). Prefer tries TLS and then falls back. URL values `verify-ca` and `verify-full` are stored as `require`; v1 does not pin a custom CA.

The form can import a URL:

```text
postgres://USER:PASSWORD@localhost:5432/dbname?sslmode=prefer
mysql://USER:PASSWORD@127.0.0.1:3306/dbname
mariadb://USER:PASSWORD@127.0.0.1:3306/dbname
sqlite:///absolute/path/to/file.db
```

Do not commit real passwords. The app does not ship credentials.

After connecting, the sidebar lists schemas (Postgres schemas, MySQL databases, SQLite databases such as `main`). Expand one to load tables and views. Click a relation to open a paged grid (50/100/200/500 rows). **New query** opens an editor tab bound to the selected live connection.

## Tests

```bash
cargo test
```

Unit tests cover URL parsing, identifier quoting, and the connection file round-trip (including the password redaction in `Debug`). Integration tests open a temporary SQLite file through the driver and through the background engine: create tables, list them, page rows, run SQL, and reject a table name that tries to break out of a quoted identifier.

PostgreSQL and MySQL are implemented and wired through the same trait and the same connection form. They are not started in the test suite, because that needs a server.

## Known gaps versus TablePlus

Out of scope for v1, and not implemented:

- Redis, MongoDB, and other non-SQL engines
- SSH tunnels and jump hosts
- ER diagrams
- Inline cell editing, multi-row commit, import, and export
- Query history, autocomplete, and a full editor
- Virtualized grids (results are paged instead)
- Cancelling a running query
- Native file picker (paste a SQLite path)
- Custom CA files and hostname pinning for `verify-full`
- OS keychain storage (see the TODO above)

Multiple connections can be saved and opened. Query and table tabs remember which connection they belong to. One background pool is kept per open connection.
