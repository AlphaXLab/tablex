use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;
use tablex_core::{
    delete_connection_secrets, demo_database_path, format_connect_error, hydrate_connection,
    parse_connection_url, qualified_name, quote_ident, sync_keychain, CellValue, ConnectionConfig,
    ConnectionStore, EngineKind, Environment, PasswordStorage, RelationInfo, RelationKind,
    ResultSet, SshAuthMethod, SslMode, StatusColor, ThemePreference,
};
use tablex_engine::{EngineEvent, EngineHandle};
use uuid::Uuid;

use crate::theme;

mod complete;
mod diagram;
mod e2e;
mod edit_actions;
mod encoding;
mod export_ui;
mod files;
mod form;
mod import;
mod import_logic;
mod menu;
mod menu_model;
mod native_menu;
mod open_anything;
mod panes;
mod path_prompt;
mod pending_history;
mod query_pages;
mod scripts;
mod table_sql;
mod toolbar_custom;
mod users;
mod welcome;
mod workspace;
mod workspaces;

#[cfg(test)]
pub(crate) use workspace::sidebar_value_menu;

const QUERY_ROW_CAP: u64 = 500;
/// Status toasts ("Committed.", "Nothing to commit.") leave on their own.
/// TablePlus keeps them up for about two and a half seconds.
const TOAST_SECS: f64 = 2.5;
const DEMO_SQL: &str = "\
SELECT name, city, order_count, total_spent
FROM customer_orders
ORDER BY total_spent DESC;
";

pub struct TableXApp {
    ctx: egui::Context,
    store: ConnectionStore,
    engine: EngineHandle,
    selected: Option<Uuid>,
    filter: String,
    item_filter: String,
    field_filter: String,
    live: HashMap<Uuid, LiveConn>,
    tabs: Vec<Tab>,
    active_tab: usize,
    next_tab: u64,
    next_request: u64,
    show_form: bool,
    form: FormState,
    confirm_delete: Option<Uuid>,
    demo_pending: Option<Uuid>,
    status: String,
    screen: Screen,
    sidebar_tab: SidebarTab,
    show_sidebar: bool,
    show_inspector: bool,
    collapsed_groups: HashSet<String>,
    show_tables: bool,
    show_views: bool,
    show_functions: bool,
    show_triggers: bool,
    show_sequences: bool,
    /// Sidebar object filter. Sections stay visible when these are on.
    kind_tables: bool,
    kind_views: bool,
    kind_functions: bool,
    kind_triggers: bool,
    kind_sequences: bool,
    /// When set, the Items tree shows only this schema.
    /// `None` while `schema_focus_for` is the focused connection means every schema.
    schema_focus: Option<String>,
    /// Connection that `schema_focus` belongs to.
    schema_focus_for: Option<Uuid>,
    /// Last schema / database / Redis DB chosen per connection. Persisted.
    schema_picks: HashMap<Uuid, String>,
    /// Include catalog schemas (`pg_%`, `information_schema`, …) in the picker.
    show_system_schemas: bool,
    /// Blocks statements that change data. Table browsing still runs.
    read_only: bool,
    /// Named folders in the Items tree, kept for this session.
    item_groups: HashMap<Uuid, Vec<String>>,
    collapsed_item_groups: HashSet<String>,
    naming_group: bool,
    group_draft: String,
    /// Focus the new-group field once, on the frame it opens.
    focus_group_name: bool,
    /// Connections opened this session, newest first. File → Open Recent.
    recent: Vec<Uuid>,
    /// Statement log under the grid and under SQL results.
    show_log: bool,
    /// Result grid on an SQL Query tab.
    show_results: bool,
    /// UI scale for Increase / Decrease Font Size. 1.0 is the default.
    ui_zoom: f32,
    /// Focus the Items search on the next frame.
    focus_item_search: bool,
    /// Items search had keyboard focus last frame (Open Anything).
    item_search_focused: bool,
    /// Highlighted row in the filtered Items list while search is focused.
    item_nav: usize,
    /// Filtered row count from the previous frame, so Down stops on the last row.
    item_nav_len: usize,
    /// Filter text that `item_nav` belongs to. A new query jumps back to the first hit.
    item_nav_query: String,
    /// Scroll the highlighted Items row into view after an arrow key.
    item_nav_follow: bool,
    /// In-app path field used when the machine has no native file dialog.
    path_prompt: Option<path_prompt::PathPrompt>,
    /// Centered Ctrl/Cmd+P palette. Distinct from the sidebar item filter.
    open_anything: Option<open_anything::OpenAnythingState>,
    fullscreen: bool,
    /// Short confirmation for toolbar actions. Empty when nothing should show.
    toast: String,
    toast_until: f64,
    console: Vec<ConsoleEntry>,
    highlight_sql: bool,
    editor_ratio: f32,
    selected_rows: HashMap<u64, Vec<usize>>,
    selection_anchor: HashMap<u64, usize>,
    /// In-flight UPDATE requests, mapped to the table tab that owns them.
    commit_requests: HashMap<u64, u64>,
    commit_skipped_rows: HashMap<u64, std::collections::HashSet<usize>>,
    commit_failed: bool,
    grid_edit: Option<crate::grid::GridEdit>,
    find_open: bool,
    find_query: String,
    find_replace: String,
    focus_replace: bool,
    /// Char range `[start, end)` to select in the SQL editor on the next paint.
    find_jump: Option<(usize, usize)>,
    focus_find: bool,
    schema_edit: Option<edit_actions::SchemaEdit>,
    /// Stops Ctrl+V from pasting twice when both the shortcut and the paste event fire.
    pasted_this_frame: bool,
    /// Calendar popover opened from a temporal cell's Date Picker… action.
    date_picker: Option<crate::temporal::DatePickerState>,
    field_editor: Option<FieldEditor>,
    /// Sidebar field to focus after Manual Input… (`tab id`, column name).
    focus_field: Option<(u64, String)>,
    import: import::ImportState,
    /// Right-pane Redis key editor (preview / loaded value for Commit).
    redis_draft: Option<RedisKeyDraft>,
    /// Inspector filter: skip NULL cells.
    hide_null_fields: bool,
    /// Same menu command already applied during this pass (native menu + key).
    menu_guard: Option<(String, u64)>,
    /// Tables pinned to the top of the Items list, per connection, for this session.
    pinned_items: HashMap<Uuid, Vec<(String, String)>>,
    /// Sidebar multi-selection. Copy name, Truncate, and Delete use every item.
    sidebar_selected: Vec<SidebarItem>,
    sidebar_anchor: Option<(String, String)>,
    sidebar_connection: Option<Uuid>,
    side_queries: HashMap<u64, SideQuery>,
    script_requests: HashMap<u64, u64>,
    script_batches: HashMap<u64, ScriptBatch>,
    overview: Option<ItemOverview>,
    destructive: Option<DestructiveDialog>,
    confirm_query: Option<ConfirmQueryDialog>,
    show_shortcuts: bool,
    shortcut_filter: String,
    rename_dialog: Option<RenameDialog>,
    clone_dialog: Option<CloneDialog>,
    export_dialog: Option<export_ui::ExportDialog>,
    export_run: Option<export_ui::ExportRun>,
    dump_import: Option<export_ui::DumpImport>,
    /// Rolling frame durations (ms) when `TABLEX_FRAME_TIME` is set.
    frame_times_ms: Vec<f32>,
    last_frame_ns: Option<std::time::Instant>,
    show_frame_time: bool,
    /// Optional path to append per-frame ms lines (`TABLEX_FRAME_TIME=/tmp/ft.log`).
    frame_time_log: Option<String>,
    /// Request ids whose results should be ignored after Stop.
    cancelled_requests: HashSet<u64>,
    complete_open: bool,
    complete_for: u64,
    complete_start: usize,
    complete_end: usize,
    complete_prefix: String,
    complete_items: Vec<complete::Suggestion>,
    complete_index: usize,
    /// Escape hides the popup until the token under the caret changes.
    complete_dismissed: bool,
    /// Ctrl+Space was pressed this frame. The SQL editor consumes it on the
    /// next paint, including when the text widget does not yet report focus.
    complete_force: bool,
    /// Ctrl+Z / Ctrl+Y pressed this frame. Applied after the grid so a Space
    /// or menu pick in the same frame is already on the undo stack.
    defer_undo: bool,
    defer_redo: bool,
    /// Space pressed this frame. Applied after the grid so a click in the same
    /// frame has already moved `encoding_focus` onto the cell under the pointer.
    defer_space: bool,
    column_cache: HashMap<Uuid, Vec<complete::CachedColumn>>,
    columns_requested: HashSet<Uuid>,
    settings_open: bool,
    save_as_open: bool,
    save_as_path: String,
    /// Close leftover context menus on the next frame. Set when an import starts
    /// or finishes in the same pass that clears the modal.
    dismiss_context_menus: bool,
    nav_back: Vec<NavPlace>,
    nav_forward: Vec<NavPlace>,
    nav_suppress: bool,
    panes: panes::PaneMemory<Tab>,
    /// Pane to focus after this frame when a split happens during paint.
    pane_focus_after: Option<usize>,
    /// Pane to close after this frame when user closes a pane or last tab.
    pub(super) pane_close_after: Option<usize>,
    view_encoding: encoding::ViewEncoding,
    encoding_open: bool,
    encoding_title: String,
    encoding_bytes: Vec<u8>,
    encoding_text: String,
    encoding_null: bool,
    encoding_focus: Option<(u64, usize, usize)>,
    diagram: Option<diagram::Session>,
    notice_dialog: Option<NoticeDialog>,
    snippet_prompt: Option<SnippetPrompt>,
    users: Option<users::Session>,
    table_designer: Option<edit_actions::TableDesigner>,
    toolbar_custom_open: bool,
    workspace_prompt: bool,
    workspace_draft: String,
    workspace_id: Option<Uuid>,
    workspace_name: String,
    pending_restore: Option<tablex_core::SavedWorkspace>,
    e2e_mode: Option<String>,
    e2e_phase: u8,
    e2e_engine: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Welcome,
    Workspace,
    Import,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SidebarTab {
    Items,
    Queries,
    History,
}

struct ConsoleEntry {
    at: String,
    sql: String,
    failed: bool,
}

#[derive(Clone)]
struct SidebarItem {
    schema: String,
    name: String,
    kind: RelationKind,
}

impl SidebarItem {
    fn same(&self, schema: &str, name: &str) -> bool {
        self.schema == schema && self.name == name
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DestructiveAction {
    Truncate,
    Delete,
}

#[derive(Clone)]
struct DestructiveDialog {
    connection_id: Uuid,
    engine: EngineKind,
    action: DestructiveAction,
    items: Vec<SidebarItem>,
    cascade: bool,
}

#[derive(Clone)]
struct ConfirmQueryDialog {
    tab_index: usize,
    all: bool,
    warning: String,
    sql_preview: String,
}

#[derive(Clone)]
struct RenameDialog {
    connection_id: Uuid,
    engine: EngineKind,
    schema: String,
    name: String,
    new_name: String,
    kind: RelationKind,
}

#[derive(Clone)]
struct CloneDialog {
    connection_id: Uuid,
    engine: EngineKind,
    schema: String,
    table: String,
    name: String,
    include_data: bool,
}

#[derive(Clone)]
struct ItemOverview {
    schema: String,
    name: String,
    kind: RelationKind,
    engine: EngineKind,
    rows: Option<u64>,
    meta: TableMeta,
    ddl: String,
}

struct SideQuery {
    connection_id: Uuid,
    kind: SideKind,
}

enum SideKind {
    OverviewCount {
        schema: String,
        name: String,
    },
    OverviewMeta {
        schema: String,
        name: String,
    },
    OverviewDdl {
        schema: String,
        name: String,
    },
    CopyDdl,
    Catalog {
        schema: String,
        name: String,
        purpose: CatalogUse,
    },
    ExportColumns,
    ExportData {
        index: usize,
    },
    ExportCatalog {
        index: usize,
    },
    /// Fill the Redis inspector body from GET / HGETALL / LRANGE / …
    RedisLoad,
    /// Schema, table, and column names for the SQL completion popup.
    ColumnCatalog,
    DiagramColumns {
        schema: String,
    },
    DiagramForeignKeys {
        schema: String,
    },
    UsersList,
    UserGrants {
        user: String,
        host: String,
    },
}

#[derive(Clone, Copy)]
enum CatalogUse {
    Laravel,
    Create,
    Overview,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportFileKind {
    Csv,
    Json,
    Excel,
    Sql,
}

struct ScriptBatch {
    connection_id: Uuid,
    remaining: std::collections::VecDeque<String>,
    failed: bool,
    message: String,
    schemas: Vec<String>,
    toast: String,
    deleted: Vec<(String, String)>,
    refresh: Vec<(String, String)>,
    rename_tabs: Vec<(String, String, String)>,
    /// Refresh the database-user window when this batch finishes.
    user_admin: bool,
}

struct LiveConn {
    state: LiveState,
    schemas: Vec<SchemaNode>,
    /// Databases on the server (PostgreSQL, SQL Server) that this connection can switch to.
    databases: Vec<String>,
    /// Currently active database for this live session.
    active_database: Option<String>,
    server_version: Option<String>,
    tls_version: Option<String>,
    /// Schema list, version, and TLS statements from connect.
    startup: Vec<ConsoleEntry>,
}

#[derive(Clone)]
struct SchemaNode {
    name: String,
    relations: Option<Vec<RelationInfo>>,
    loading: bool,
    error: Option<String>,
}

enum LiveState {
    Connecting,
    Connected,
    Failed(String),
}

impl LiveConn {
    fn connecting() -> Self {
        Self {
            state: LiveState::Connecting,
            schemas: Vec::new(),
            databases: Vec::new(),
            active_database: None,
            server_version: None,
            tls_version: None,
            startup: Vec::new(),
        }
    }

    fn is_connected(&self) -> bool {
        matches!(self.state, LiveState::Connected)
    }
}

impl SchemaNode {
    fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            relations: None,
            loading: false,
            error: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TabKind {
    Query,
    Table,
    Diagram,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableMode {
    Data,
    Structure,
    Index,
    Relation,
}

struct Tab {
    id: u64,
    kind: TabKind,
    title: String,
    connection_id: Option<Uuid>,
    sql: String,
    schema: String,
    table: String,
    limit: u64,
    offset: u64,
    request: u64,
    loading: bool,
    error: Option<String>,
    result: Option<ResultSet>,
    message: String,
    elapsed_ms: Option<u128>,
    /// Character offset of the caret in a SQL editor tab.
    cursor: usize,
    /// Path of a script opened from disk, or saved with Save As. Ctrl/Cmd+S writes here.
    file_path: Option<String>,
    /// `None` means the query runs without a row cap ("No limit").
    row_limit: Option<u64>,
    /// Statements for this tab. Query tabs log what they run. Table tabs log the SQL that loaded the grid.
    log: Vec<ConsoleEntry>,
    count_request: u64,
    meta_request: u64,
    row_total: Option<u64>,
    meta: TableMeta,
    mode: TableMode,
    filters: Vec<table_sql::RowFilter>,
    /// Checked filters copied in when the user presses Apply. These shape WHERE.
    applied_filters: Vec<table_sql::RowFilter>,
    filters_open: bool,
    columns_open: bool,
    /// Hidden-column draft inside the Columns panel. Apply copies it onto `hidden_columns`.
    column_draft: Vec<String>,
    limit_open: bool,
    limit_draft: String,
    offset_draft: String,
    sort_column: Option<String>,
    /// TablePlus cycles descending, then ascending, then off.
    sort_desc: bool,
    known_columns: Vec<String>,
    hidden_columns: Vec<String>,
    /// Uncommitted cell edits, keyed by the row index in the current page.
    pending: HashMap<usize, HashMap<String, table_sql::PendingValue>>,
    /// Loaded rows staged for DELETE until Commit.
    pending_deletes: HashSet<usize>,
    /// Rows staged for INSERT, appended after the loaded page.
    pending_inserts: Vec<HashMap<String, table_sql::PendingValue>>,
    /// Undo / redo stack for `pending` mutations on this tab.
    pending_history: pending_history::PendingHistory,
    pk_columns: Vec<String>,
    pk_known: bool,
    pk_request: u64,
    /// Column name → nullability and default, from the structure query.
    column_meta: HashMap<String, crate::value_menu::ColumnMeta>,
    structure_columns: Vec<tablex_core::ColumnInfo>,
    nullable_request: u64,
    /// Data-mode edits parked while Structure or Index is showing.
    held_edits: Option<edit_actions::HeldEdits>,
    /// Put `held_edits` back when the next Data result arrives.
    restore_held: bool,
    /// One entry per statement from the last Run Current / Run All.
    pages: Vec<QueryPage>,
    active_page: usize,
    /// Parameter values for named `:param` parameters in this query.
    query_params: HashMap<String, String>,
    /// In-page search text for table data.
    quick_find: String,
    quick_find_open: bool,
}

struct QueryPage {
    sql: String,
    /// `0` has not started. `u64::MAX` was skipped or cancelled.
    request: u64,
    loading: bool,
    error: Option<String>,
    result: Option<ResultSet>,
    message: String,
    elapsed_ms: Option<u128>,
}

#[derive(Clone)]
struct NavPlace {
    connection_id: Uuid,
    schema: String,
    table: String,
}

#[derive(Clone)]
struct TableMeta {
    data_size: Option<u64>,
    index_size: Option<u64>,
    total_size: Option<u64>,
    comment: String,
}

impl Default for TableMeta {
    fn default() -> Self {
        Self {
            data_size: None,
            index_size: None,
            total_size: None,
            comment: String::new(),
        }
    }
}

#[derive(Clone)]
pub(super) struct SnippetPrompt {
    pub name: String,
    pub sql: String,
    pub tab_id: Option<u64>,
    pub focus: bool,
}

#[derive(Clone)]
pub(super) struct NoticeDialog {
    pub title: String,
    pub message: String,
    pub is_error: bool,
}

pub(super) fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[derive(Clone)]
struct FieldEditor {
    tab_id: u64,
    /// Grid row the editor was opened on. Apply writes this row even when the
    /// row is not selected.
    row: usize,
    column: String,
    text: String,
    /// Title the window as the JSON editor. The body is the same field editor.
    json_editor: bool,
    hex_view: bool,
}

/// Editable Redis key body shown in the right-hand inspector.
#[derive(Clone)]
struct RedisKeyDraft {
    tab_id: u64,
    key: String,
    type_name: String,
    ttl: String,
    /// Type-specific editor text (string body, hash `field\\tvalue` lines, list/set/zset lines).
    body: String,
    readonly: bool,
    dirty: bool,
}

struct FormState {
    id: Uuid,
    name: String,
    group: String,
    environment: Environment,
    status_color: StatusColor,
    engine: EngineKind,
    host: String,
    port: String,
    username: String,
    password: String,
    password_storage: PasswordStorage,
    database: String,
    ssl_mode: SslMode,
    ssl_key: String,
    ssl_cert: String,
    ssl_ca: String,
    encrypt: bool,
    trust_server_certificate: bool,
    over_ssh: bool,
    ssh_host: String,
    ssh_port: String,
    ssh_user: String,
    ssh_password: String,
    ssh_auth: SshAuthMethod,
    ssh_private_key: String,
    ssh_passphrase: String,
    file_path: String,
    create_if_missing: bool,
    import_url: String,
    /// Validation / connect / test failure shown inside the dialog.
    error_title: Option<String>,
    error_detail: Option<String>,
    /// Inline success after a successful Test.
    test_success: Option<String>,
    /// True while a Test or Connect from the dialog is in flight.
    busy: bool,
    /// When set, a Connect from the dialog is waiting on the engine.
    pending_connect: bool,
    /// When set, a Test from the dialog is waiting on the engine.
    pending_test: bool,
}

impl FormState {
    fn for_new(engine: EngineKind) -> Self {
        let config = ConnectionConfig::new("New connection", engine);
        let mut form = Self::from_config(&config);
        if engine != EngineKind::Sqlite {
            form.port = engine.default_port().to_string();
        }
        form
    }

    fn from_config(config: &ConnectionConfig) -> Self {
        Self {
            id: config.id,
            name: config.name.clone(),
            group: config.group_label(),
            environment: config.environment,
            status_color: config.status_color,
            engine: config.engine,
            host: config.host.clone(),
            port: if config.port == 0 {
                String::new()
            } else {
                config.port.to_string()
            },
            username: config.username.clone(),
            password: config.password.clone(),
            password_storage: config.password_storage,
            database: config.database.clone(),
            ssl_mode: config.ssl_mode,
            ssl_key: config.ssl_key.clone(),
            ssl_cert: config.ssl_cert.clone(),
            ssl_ca: config.ssl_ca.clone(),
            encrypt: config.encrypt,
            trust_server_certificate: config.trust_server_certificate,
            over_ssh: config.over_ssh,
            ssh_host: config.ssh_host.clone(),
            ssh_port: if config.ssh_port == 0 {
                "22".into()
            } else {
                config.ssh_port.to_string()
            },
            ssh_user: config.ssh_user.clone(),
            ssh_password: config.ssh_password.clone(),
            ssh_auth: config.ssh_auth,
            ssh_private_key: config.ssh_private_key.clone(),
            ssh_passphrase: config.ssh_passphrase.clone(),
            file_path: config.file_path.clone(),
            create_if_missing: config.create_if_missing,
            import_url: String::new(),
            error_title: None,
            error_detail: None,
            test_success: None,
            busy: false,
            pending_connect: false,
            pending_test: false,
        }
    }

    fn clear_feedback(&mut self) {
        self.error_title = None;
        self.error_detail = None;
        self.test_success = None;
    }

    fn set_error(&mut self, message: impl AsRef<str>) {
        let display = format_connect_error(message.as_ref());
        self.test_success = None;
        self.error_title = Some(display.title);
        self.error_detail = Some(display.detail);
    }

    fn set_validation_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.test_success = None;
        self.error_title = Some(message.clone());
        self.error_detail = Some(message);
    }
}

impl TableXApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (store, status) = match ConnectionStore::load_default() {
            Ok(store) => (store, "Ready".to_string()),
            Err(err) => (
                ConnectionStore::empty_default(),
                format!("Could not read saved connections: {err}"),
            ),
        };
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, store.theme());
        let show_system_schemas = store.show_system_schemas();
        let (show_sidebar, show_inspector, show_log) = store.chrome();
        let view_encoding = encoding::ViewEncoding::parse(store.view_encoding());
        let e2e_mode = std::env::var("TABLEX_E2E")
            .ok()
            .filter(|value| !value.is_empty());
        let e2e_engine = std::env::var("TABLEX_E2E_ENGINE")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let console: Vec<ConsoleEntry> = store
            .history()
            .iter()
            .map(|h| ConsoleEntry {
                at: h.at.clone(),
                sql: h.sql.clone(),
                failed: h.failed,
            })
            .collect();
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            store,
            engine: EngineHandle::spawn(),
            selected: None,
            filter: String::new(),
            item_filter: String::new(),
            field_filter: String::new(),
            live: HashMap::new(),
            tabs: Vec::new(),
            active_tab: 0,
            next_tab: 1,
            next_request: 1,
            show_form: false,
            form: FormState::for_new(EngineKind::Postgres),
            confirm_delete: None,
            demo_pending: None,
            status,
            screen: Screen::Welcome,
            sidebar_tab: SidebarTab::Items,
            show_sidebar,
            // Inspector starts hidden unless a previous session left it open.
            show_inspector,
            collapsed_groups: HashSet::new(),
            show_tables: true,
            show_views: true,
            show_functions: true,
            show_triggers: true,
            show_sequences: true,
            kind_tables: true,
            kind_views: true,
            kind_functions: true,
            kind_triggers: true,
            kind_sequences: true,
            schema_focus: None,
            schema_focus_for: None,
            schema_picks: HashMap::new(),
            show_system_schemas,
            read_only: false,
            item_groups: HashMap::new(),
            collapsed_item_groups: HashSet::new(),
            naming_group: false,
            group_draft: String::new(),
            focus_group_name: false,
            recent: Vec::new(),
            show_log,
            show_results: true,
            ui_zoom: 1.0,
            focus_item_search: false,
            item_search_focused: false,
            item_nav: 0,
            item_nav_len: 0,
            item_nav_query: String::new(),
            item_nav_follow: false,
            path_prompt: None,
            open_anything: None,
            fullscreen: false,
            toast: String::new(),
            toast_until: 0.0,
            console,
            highlight_sql: true,
            editor_ratio: 0.5,
            selected_rows: HashMap::new(),
            selection_anchor: HashMap::new(),
            commit_requests: HashMap::new(),
            commit_skipped_rows: HashMap::new(),
            commit_failed: false,
            grid_edit: None,
            find_open: false,
            find_query: String::new(),
            find_replace: String::new(),
            focus_replace: false,
            find_jump: None,
            focus_find: false,
            schema_edit: None,
            pasted_this_frame: false,
            date_picker: None,
            field_editor: None,
            focus_field: None,
            import: import::ImportState::default(),
            redis_draft: None,
            hide_null_fields: false,
            menu_guard: None,
            pinned_items: HashMap::new(),
            sidebar_selected: Vec::new(),
            sidebar_anchor: None,
            sidebar_connection: None,
            side_queries: HashMap::new(),
            script_requests: HashMap::new(),
            script_batches: HashMap::new(),
            overview: None,
            destructive: None,
            confirm_query: None,
            show_shortcuts: false,
            shortcut_filter: String::new(),
            rename_dialog: None,
            clone_dialog: None,
            export_dialog: None,
            export_run: None,
            dump_import: None,
            frame_times_ms: Vec::new(),
            last_frame_ns: None,
            show_frame_time: std::env::var_os("TABLEX_FRAME_TIME").is_some(),
            frame_time_log: std::env::var("TABLEX_FRAME_TIME")
                .ok()
                .filter(|value| value.contains('/') || value.ends_with(".log")),
            cancelled_requests: HashSet::new(),
            complete_open: false,
            complete_for: 0,
            complete_start: 0,
            complete_end: 0,
            complete_prefix: String::new(),
            complete_items: Vec::new(),
            complete_index: 0,
            complete_dismissed: false,
            complete_force: false,
            defer_undo: false,
            defer_redo: false,
            defer_space: false,
            column_cache: HashMap::new(),
            columns_requested: HashSet::new(),
            settings_open: false,
            save_as_open: false,
            save_as_path: String::new(),
            dismiss_context_menus: false,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            nav_suppress: false,
            panes: panes::PaneMemory::new(),
            pane_focus_after: None,
            pane_close_after: None,
            view_encoding,
            encoding_open: false,
            encoding_title: String::new(),
            encoding_bytes: Vec::new(),
            encoding_text: String::new(),
            encoding_null: false,
            encoding_focus: None,
            diagram: None,
            notice_dialog: None,
            snippet_prompt: None,
            users: None,
            table_designer: None,
            toolbar_custom_open: false,
            workspace_prompt: false,
            workspace_draft: String::new(),
            workspace_id: None,
            workspace_name: String::new(),
            pending_restore: None,
            e2e_mode,
            e2e_phase: 0,
            e2e_engine,
        };
        app.process_initial_args();
        app
    }

    fn process_initial_args(&mut self) {
        if self.e2e_mode.is_some() {
            return;
        }
        for arg in std::env::args().skip(1) {
            if arg.starts_with('-') {
                continue;
            }
            if let Ok(mut config) = tablex_core::parse_connection_url(&arg) {
                let existing_id = self
                    .store
                    .connections()
                    .iter()
                    .find(|c| {
                        if c.engine != config.engine {
                            return false;
                        }
                        if config.engine == EngineKind::Sqlite {
                            !config.file_path.is_empty() && c.file_path == config.file_path
                        } else {
                            !config.host.is_empty()
                                && c.host == config.host
                                && c.port == config.port
                                && c.username == config.username
                                && c.database == config.database
                        }
                    })
                    .map(|c| c.id);

                let conn_id = if let Some(id) = existing_id {
                    id
                } else {
                    let id = config.id;
                    if !config.password.is_empty() {
                        config.password_storage = tablex_core::PasswordStorage::AskEveryTime;
                    }
                    self.store.upsert(config);
                    let _ = self.store.save();
                    id
                };
                self.connect_id(conn_id);
                break;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(ctx: egui::Context) -> Self {
        Self {
            ctx,
            store: ConnectionStore::empty_default(),
            engine: EngineHandle::spawn(),
            selected: None,
            filter: String::new(),
            item_filter: String::new(),
            field_filter: String::new(),
            live: HashMap::new(),
            tabs: Vec::new(),
            active_tab: 0,
            next_tab: 1,
            next_request: 1,
            show_form: false,
            form: FormState::for_new(tablex_core::EngineKind::Postgres),
            confirm_delete: None,
            demo_pending: None,
            status: "Ready".to_string(),
            screen: Screen::Welcome,
            sidebar_tab: SidebarTab::Items,
            show_sidebar: true,
            show_inspector: false,
            collapsed_groups: HashSet::new(),
            show_tables: true,
            show_views: true,
            show_functions: true,
            show_triggers: true,
            show_sequences: true,
            kind_tables: true,
            kind_views: true,
            kind_functions: true,
            kind_triggers: true,
            kind_sequences: true,
            schema_focus: None,
            schema_focus_for: None,
            schema_picks: HashMap::new(),
            show_system_schemas: false,
            read_only: false,
            item_groups: HashMap::new(),
            collapsed_item_groups: HashSet::new(),
            naming_group: false,
            group_draft: String::new(),
            focus_group_name: false,
            recent: Vec::new(),
            show_log: false,
            show_results: true,
            ui_zoom: 1.0,
            focus_item_search: false,
            item_search_focused: false,
            item_nav: 0,
            item_nav_len: 0,
            item_nav_query: String::new(),
            item_nav_follow: false,
            path_prompt: None,
            open_anything: None,
            fullscreen: false,
            toast: String::new(),
            toast_until: 0.0,
            console: Vec::new(),
            highlight_sql: false,
            editor_ratio: 0.5,
            selected_rows: HashMap::new(),
            selection_anchor: HashMap::new(),
            commit_requests: HashMap::new(),
            commit_skipped_rows: HashMap::new(),
            commit_failed: false,
            grid_edit: None,
            find_open: false,
            find_query: String::new(),
            find_replace: String::new(),
            focus_replace: false,
            find_jump: None,
            focus_find: false,
            schema_edit: None,
            pasted_this_frame: false,
            date_picker: None,
            field_editor: None,
            focus_field: None,
            import: import::ImportState::default(),
            redis_draft: None,
            hide_null_fields: false,
            menu_guard: None,
            pinned_items: HashMap::new(),
            sidebar_selected: Vec::new(),
            sidebar_anchor: None,
            sidebar_connection: None,
            side_queries: HashMap::new(),
            script_requests: HashMap::new(),
            script_batches: HashMap::new(),
            overview: None,
            destructive: None,
            confirm_query: None,
            show_shortcuts: false,
            shortcut_filter: String::new(),
            rename_dialog: None,
            clone_dialog: None,
            export_dialog: None,
            export_run: None,
            dump_import: None,
            frame_times_ms: Vec::new(),
            last_frame_ns: None,
            show_frame_time: false,
            frame_time_log: None,
            cancelled_requests: HashSet::new(),
            complete_open: false,
            complete_for: 0,
            complete_start: 0,
            complete_end: 0,
            complete_prefix: String::new(),
            complete_items: Vec::new(),
            complete_index: 0,
            complete_dismissed: false,
            complete_force: false,
            defer_undo: false,
            defer_redo: false,
            defer_space: false,
            column_cache: HashMap::new(),
            columns_requested: HashSet::new(),
            settings_open: false,
            save_as_open: false,
            save_as_path: String::new(),
            dismiss_context_menus: false,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            nav_suppress: false,
            panes: panes::PaneMemory::new(),
            pane_focus_after: None,
            pane_close_after: None,
            view_encoding: encoding::ViewEncoding::Utf8,
            encoding_open: false,
            encoding_title: String::new(),
            encoding_bytes: Vec::new(),
            encoding_text: String::new(),
            encoding_null: false,
            encoding_focus: None,
            diagram: None,
            notice_dialog: None,
            snippet_prompt: None,
            users: None,
            table_designer: None,
            toolbar_custom_open: false,
            workspace_prompt: false,
            workspace_draft: String::new(),
            workspace_id: None,
            workspace_name: String::new(),
            pending_restore: None,
            e2e_mode: None,
            e2e_phase: 0,
            e2e_engine: String::new(),
        }
    }

    pub(super) fn generate_mock_rows(&mut self, tab_index: usize, count: usize) {
        let Some(tab) = self.tabs.get_mut(tab_index) else {
            return;
        };
        if tab.kind != TabKind::Table || tab.known_columns.is_empty() {
            return;
        }

        let first_names = [
            "Alex", "Jordan", "Taylor", "Morgan", "Casey", "Riley", "Avery", "Sam", "Logan",
            "Quinn", "Cameron", "Dakota", "Reese", "Skyler", "Finley",
        ];
        let last_names = [
            "Smith", "Johnson", "Williams", "Brown", "Jones", "Miller", "Davis", "Wilson",
            "Taylor", "Anderson", "Thomas", "Jackson", "White", "Harris", "Martin",
        ];
        let cities = [
            "New York", "San Francisco", "London", "Tokyo", "Berlin", "Paris", "Toronto",
            "Sydney", "Singapore", "Amsterdam", "Seattle", "Austin", "Dublin", "Zurich",
        ];
        let domains = ["example.com", "testcorp.io", "samplemail.org", "demo.net"];

        let loaded_rows = tab.result.as_ref().map(|r| r.rows.len()).unwrap_or(0);
        let max_loaded_id = tab
            .result
            .as_ref()
            .and_then(|r| {
                let id_idx = r
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case("id"))?;
                r.rows
                    .iter()
                    .filter_map(|row| row.get(id_idx))
                    .filter_map(|cell| cell.display().trim().parse::<usize>().ok())
                    .max()
            })
            .unwrap_or(0);
        let base_count = loaded_rows
            .max(tab.row_total.unwrap_or(0) as usize)
            .max(max_loaded_id);
        let start_id = base_count + tab.pending_inserts.len() + 1;
        let col_types: HashMap<String, String> = tab
            .result
            .as_ref()
            .map(|r| {
                r.columns
                    .iter()
                    .map(|c| (c.name.clone(), c.type_name.to_ascii_lowercase()))
                    .collect()
            })
            .unwrap_or_default();
        let mut new_inserts = Vec::new();

        for i in 0..count {
            let row_num = start_id + i;
            let mut row = HashMap::new();
            let first = first_names[(row_num * 3) % first_names.len()];
            let last = last_names[(row_num * 7) % last_names.len()];
            let full_name = format!("{first} {last}");
            let email = format!(
                "{}.{}@{}",
                first.to_lowercase(),
                last.to_lowercase(),
                domains[i % domains.len()]
            );
            let city = cities[(row_num * 5) % cities.len()];

            for col in &tab.known_columns {
                let lower = col.to_lowercase();
                let ty = col_types.get(col).map(String::as_str).unwrap_or("");
                let is_int_type = ty.contains("int") || ty.contains("serial");
                let is_float_type = ty.contains("num")
                    || ty.contains("dec")
                    || ty.contains("float")
                    || ty.contains("double")
                    || ty.contains("real")
                    || ty.contains("money");
                let is_bool_type = ty == "bool" || ty == "boolean";
                let is_uuid_type = ty.contains("uuid");
                let is_json_type = ty.contains("json");
                let is_temporal_type =
                    ty.contains("time") || ty.contains("date");

                let val_str = if is_uuid_type || (lower.contains("uuid") && (lower == "id" || lower.ends_with("_id"))) {
                    Uuid::new_v4().to_string()
                } else if is_bool_type || lower.starts_with("is_") || lower.starts_with("has_") || lower == "active" {
                    if i % 2 == 0 { "true".into() } else { "false".into() }
                } else if is_json_type {
                    format!("{{\"id\":{row_num}}}")
                } else if is_temporal_type
                    || lower.contains("date")
                    || lower.contains("created")
                    || lower.contains("updated")
                    || lower.contains("time")
                {
                    timestamp_now()
                } else if lower == "id" || lower.ends_with("_id") {
                    format!("{row_num}")
                } else if is_float_type
                    || lower.contains("price")
                    || lower.contains("amount")
                    || lower.contains("total")
                    || lower.contains("balance")
                {
                    format!("{}.{:02}", 10 + (row_num * 7) % 200, (i * 19) % 100)
                } else if is_int_type {
                    format!("{}", 1 + (row_num * 13) % 500)
                } else if lower.contains("email") {
                    email.clone()
                } else if lower.contains("name") {
                    full_name.clone()
                } else if lower.contains("city") {
                    city.to_string()
                } else if lower.contains("country") {
                    "US".to_string()
                } else if lower.contains("status") {
                    match i % 3 {
                        0 => "active".into(),
                        1 => "pending".into(),
                        _ => "completed".into(),
                    }
                } else if lower.contains("phone") {
                    format!("+1-555-{:04}", 1000 + (row_num * 37) % 9000)
                } else if lower.contains("age") {
                    format!("{}", 20 + (row_num * 3) % 50)
                } else if lower.contains("zip") || lower.contains("postal") {
                    format!("{:05}", 10001 + (row_num * 123) % 89999)
                } else if lower.contains("desc")
                    || lower.contains("note")
                    || lower.contains("comment")
                {
                    format!("Generated mock test data entry #{row_num}")
                } else {
                    format!("{col} {row_num}")
                };

                row.insert(col.clone(), table_sql::PendingValue::Text(val_str));
            }
            new_inserts.push(row);
        }

        tab.pending_inserts.extend(new_inserts);
        self.push_toast(format!("Generated {count} sample row(s). Press ⌘S / Ctrl+S to commit."));
    }

    fn request_tick(&self) {
        self.ctx.request_repaint_after(Duration::from_millis(50));
    }

    /// Rolling frame-time sample for scroll smoothness work (`TABLEX_FRAME_TIME=1` or a log path).
    fn sample_frame_time(&mut self) {
        let now = std::time::Instant::now();
        if let Some(prev) = self.last_frame_ns.replace(now) {
            let ms = prev.elapsed().as_secs_f32() * 1_000.0;
            self.frame_times_ms.push(ms);
            if self.frame_times_ms.len() > 120 {
                let drain = self.frame_times_ms.len() - 120;
                self.frame_times_ms.drain(0..drain);
            }
            if let Some(path) = &self.frame_time_log {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(file, "{ms:.3}");
                }
            }
        }
    }

    fn paint_frame_time(&self, ui: &mut egui::Ui) {
        if !self.show_frame_time || self.frame_times_ms.len() < 2 {
            return;
        }
        let n = self.frame_times_ms.len();
        let sum: f32 = self.frame_times_ms.iter().sum();
        let avg = sum / n as f32;
        let mut sorted = self.frame_times_ms.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p95 = sorted[((n as f32) * 0.95) as usize].min(sorted[n - 1]);
        let last = *self.frame_times_ms.last().unwrap_or(&0.0);
        let text = format!("frame {last:.1}ms  avg {avg:.1}  p95 {p95:.1}");
        let rect = ui.max_rect();
        let pos = egui::pos2(rect.right() - 12.0, rect.top() + 48.0);
        ui.painter().text(
            pos,
            egui::Align2::RIGHT_TOP,
            text,
            theme::mono(11.0),
            egui::Color32::from_rgb(120, 200, 140),
        );
    }

    /// Remember a status line and show it as a toast, even when the text did not change.
    fn push_toast(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.status = message.clone();
        self.toast = message;
        self.toast_until = self.ctx.input(|input| input.time) + TOAST_SECS;
        self.ctx
            .request_repaint_after(Duration::from_secs_f64(TOAST_SECS + 0.1));
    }

    fn busy(&self) -> bool {
        self.demo_pending.is_some()
            || self.import.is_busy()
            || self.tabs.iter().any(|tab| tab.loading)
            || self.live.values().any(|live| {
                matches!(live.state, LiveState::Connecting)
                    || live.schemas.iter().any(|schema| schema.loading)
            })
    }

    fn is_connected(&self, id: Uuid) -> bool {
        self.live.get(&id).is_some_and(LiveConn::is_connected)
    }

    fn focus_id(&self) -> Option<Uuid> {
        // The open table or query owns the connection. A connection saved from
        // the dialog must not steal the workspace (schema picker, export, sidebar)
        // away from the tab that is on screen.
        let tab_connection = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.connection_id)
            .filter(|id| self.store.get(*id).is_some());
        if matches!(self.screen, Screen::Workspace | Screen::Import) {
            if let Some(id) = tab_connection {
                return Some(id);
            }
        }
        if let Some(id) = self.selected {
            if self.store.get(id).is_some() {
                return Some(id);
            }
        }
        tab_connection
    }

    fn focused_config(&self) -> Option<ConnectionConfig> {
        self.focus_id().and_then(|id| self.store.get(id).cloned())
    }

    fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab;
        self.next_tab += 1;
        id
    }

    fn alloc_request(&mut self) -> u64 {
        let id = self.next_request;
        self.next_request += 1;
        id
    }

    fn push_log(&mut self, sql: impl Into<String>, failed: bool) {
        let sql = sql.into().trim().to_string();
        if sql.is_empty() {
            return;
        }
        let at = timestamp_now();
        self.console.push(ConsoleEntry {
            at: at.clone(),
            sql: sql.clone(),
            failed,
        });
        if self.console.len() > 400 {
            let extra = self.console.len() - 400;
            self.console.drain(0..extra);
        }
        self.store.push_history(at, sql, failed);
        let _ = self.store.save();
    }

    fn sync_selection(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let id = tab.id;
        let len = tab.result.as_ref().map(|set| set.rows.len()).unwrap_or(0);
        let Some(rows) = self.selected_rows.get_mut(&id) else {
            return;
        };
        rows.retain(|index| *index < len);
        if rows.is_empty() {
            self.selected_rows.remove(&id);
            self.selection_anchor.remove(&id);
        }
    }

    fn poll(&mut self) {
        for event in self.engine.drain() {
            match event {
                EngineEvent::Connected {
                    connection_id,
                    schemas,
                    databases,
                    active_database,
                    elapsed_ms,
                    server_version,
                    tls_version,
                    startup_sql,
                } => {
                    let startup = startup_sql
                        .into_iter()
                        .map(|sql| ConsoleEntry {
                            at: timestamp_now(),
                            sql,
                            failed: false,
                        })
                        .collect();
                    self.live.insert(
                        connection_id,
                        LiveConn {
                            state: LiveState::Connected,
                            schemas: schemas
                                .into_iter()
                                .map(|schema| SchemaNode::new(schema.name))
                                .collect(),
                            databases,
                            active_database,
                            server_version,
                            tls_version,
                            startup,
                        },
                    );
                    self.column_cache.remove(&connection_id);
                    self.columns_requested.remove(&connection_id);
                    self.status = format!("Connected in {elapsed_ms} ms");
                    let open_demo = self.demo_pending == Some(connection_id);
                    if (open_demo || self.screen != Screen::Import)
                        && self.pending_restore.is_none()
                    {
                        self.focus_connection_workspace(connection_id);
                    }
                    self.adopt_connection_schema(connection_id);
                    self.import.note_connected(elapsed_ms);
                    if self.form.pending_connect && self.form.id == connection_id {
                        self.form.busy = false;
                        self.form.pending_connect = false;
                        self.form.clear_feedback();
                        self.show_form = false;
                    }
                    if open_demo || self.screen != Screen::Import {
                        self.screen = Screen::Workspace;
                    }
                    if open_demo {
                        self.demo_pending = None;
                        self.sidebar_tab = SidebarTab::Items;
                        self.open_query(connection_id, "Demo query", DEMO_SQL);
                        self.open_table(connection_id, "main", "customers");
                    } else if self
                        .store
                        .get(connection_id)
                        .is_some_and(|config| config.engine.is_redis())
                    {
                        self.sidebar_tab = SidebarTab::Items;
                        let schema = self
                            .schema_picks
                            .get(&connection_id)
                            .cloned()
                            .unwrap_or_else(|| "db0".into());
                        self.open_table(connection_id, &schema, "keys");
                    }
                }
                EngineEvent::DatabaseSwitched {
                    connection_id,
                    database,
                    schemas,
                    databases,
                    elapsed_ms,
                } => {
                    if let Some(live) = self.live.get_mut(&connection_id) {
                        live.state = LiveState::Connected;
                        live.active_database = Some(database.clone());
                        live.databases = databases;
                        live.schemas = schemas
                            .into_iter()
                            .map(|schema| SchemaNode::new(schema.name))
                            .collect();
                    }
                    self.column_cache.remove(&connection_id);
                    self.columns_requested.remove(&connection_id);
                    self.schema_picks.remove(&connection_id);
                    if self.schema_focus_for == Some(connection_id) {
                        self.schema_focus = None;
                        self.schema_focus_for = None;
                    }
                    // Close table tabs from the previous database across all panes so stale
                    // data from the old database cannot remain on screen.
                    self.close_tabs_matching(|tab| {
                        tab.kind == TabKind::Table && tab.connection_id == Some(connection_id)
                    });
                    self.sidebar_selected.clear();
                    self.sidebar_anchor = None;
                    self.grid_edit = None;
                    self.field_editor = None;
                    self.adopt_connection_schema(connection_id);
                    let msg = format!("Switched to database {database} in {elapsed_ms} ms");
                    self.status = msg.clone();
                    self.push_toast(msg);
                }
                EngineEvent::ConnectFailed {
                    connection_id,
                    message,
                } => {
                    let display = format_connect_error(&message);
                    self.live.insert(
                        connection_id,
                        LiveConn {
                            state: LiveState::Failed(display.detail.clone()),
                            schemas: Vec::new(),
                            databases: Vec::new(),
                            active_database: None,
                            server_version: None,
                            tls_version: None,
                            startup: Vec::new(),
                        },
                    );
                    if self.demo_pending == Some(connection_id) {
                        self.demo_pending = None;
                    }
                    self.import.note_connect_failed(&display.detail);
                    if self.form.pending_connect && self.form.id == connection_id {
                        self.form.busy = false;
                        self.form.pending_connect = false;
                        self.form.error_title = Some(display.title);
                        self.form.error_detail = Some(display.detail.clone());
                        self.form.test_success = None;
                        self.show_form = true;
                        self.screen = Screen::Welcome;
                    }
                    self.status = display.detail;
                }
                EngineEvent::TestFinished {
                    connection_id,
                    ok,
                    message,
                    elapsed_ms: _,
                } => {
                    if self.form.pending_test && self.form.id == connection_id {
                        self.form.busy = false;
                        self.form.pending_test = false;
                        if ok {
                            self.form.clear_feedback();
                            self.form.test_success = Some(message.clone());
                        } else {
                            let display = format_connect_error(&message);
                            self.form.error_title = Some(display.title);
                            self.form.error_detail = Some(display.detail);
                            self.form.test_success = None;
                        }
                        self.show_form = true;
                    }
                    self.status = message;
                }
                EngineEvent::Disconnected { connection_id } => {
                    self.live.remove(&connection_id);
                    self.status = "Disconnected".into();
                }
                EngineEvent::Schemas {
                    connection_id,
                    schemas,
                    databases,
                } => {
                    if let Some(live) = self.live.get_mut(&connection_id) {
                        live.databases = databases;
                        let previous = std::mem::take(&mut live.schemas);
                        live.schemas = schemas
                            .into_iter()
                            .map(|schema| {
                                previous
                                    .iter()
                                    .find(|node| node.name == schema.name)
                                    .cloned()
                                    .unwrap_or_else(|| SchemaNode::new(schema.name))
                            })
                            .collect();
                    }
                    if self.import.take_awaiting_schemas()
                        && self.import_source_id() == Some(connection_id)
                    {
                        let names = self
                            .live
                            .get(&connection_id)
                            .map(|live| {
                                live.schemas
                                    .iter()
                                    .map(|schema| schema.name.clone())
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        for schema in names {
                            self.load_schema(connection_id, &schema);
                        }
                        self.import.mark_loading_tables();
                    }
                    self.status = "Schemas refreshed".into();
                    self.reconcile_schema(connection_id);
                }
                EngineEvent::Relations {
                    connection_id,
                    schema,
                    relations,
                } => {
                    if let Some(live) = self.live.get_mut(&connection_id) {
                        if let Some(node) = live.schemas.iter_mut().find(|node| node.name == schema)
                        {
                            node.loading = false;
                            node.error = None;
                            node.relations = Some(relations.clone());
                        }
                    }
                    self.import_note_relations(connection_id, &schema, &relations);
                }
                EngineEvent::Failed {
                    connection_id,
                    schema,
                    message,
                } => {
                    if let Some(schema) = schema {
                        if let Some(live) = self.live.get_mut(&connection_id) {
                            if let Some(node) =
                                live.schemas.iter_mut().find(|node| node.name == schema)
                            {
                                node.loading = false;
                                node.error = Some(message.clone());
                            }
                        }
                    }
                    self.status = message;
                }
                EngineEvent::QueryFinished {
                    request_id,
                    outcome,
                    elapsed_ms,
                } => {
                    if self.dump_matches(request_id) {
                        self.dump_finished(true, None);
                        continue;
                    }
                    if request_id != 0 && self.side_queries.contains_key(&request_id) {
                        let query = self.side_queries.remove(&request_id).unwrap();
                        self.finish_side(query, outcome.result);
                        continue;
                    }
                    if let Some(batch_id) = self.script_requests.remove(&request_id) {
                        self.finish_script(batch_id, true, None);
                        continue;
                    }
                    if request_id != 0 && self.commit_requests.contains_key(&request_id) {
                        let tab_id = self.commit_requests.remove(&request_id).unwrap_or(0);
                        let still = self.commit_requests.values().any(|id| *id == tab_id);
                        if !still {
                            let failed = self.commit_failed;
                            self.commit_failed = false;
                            if !failed {
                                if let Some(index) =
                                    self.tabs.iter().position(|tab| tab.id == tab_id)
                                {
                                    let skipped = self
                                        .commit_skipped_rows
                                        .remove(&tab_id)
                                        .unwrap_or_default();
                                    if skipped.is_empty() {
                                        self.tabs[index].pending.clear();
                                    } else {
                                        self.tabs[index]
                                            .pending
                                            .retain(|row, _| skipped.contains(row));
                                    }
                                    self.tabs[index].pending_deletes.clear();
                                    self.tabs[index].pending_inserts.clear();
                                    self.tabs[index].pending_history.clear();
                                    if !self.tabs[index].pending.is_empty() {
                                        self.tabs[index].held_edits =
                                            Some(edit_actions::HeldEdits {
                                                pending: self.tabs[index].pending.clone(),
                                                pending_deletes: Default::default(),
                                                pending_inserts: Vec::new(),
                                                pending_history: Default::default(),
                                            });
                                        self.tabs[index].restore_held = true;
                                    }
                                    self.status = "Committed.".into();
                                    self.push_toast("Committed.");
                                    let conn_id = self.tabs[index].connection_id;
                                    let schema_name = self.tabs[index].schema.clone();
                                    self.reload_table(index);
                                    if let Some(conn) = conn_id {
                                        self.load_schema(conn, &schema_name);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    if let Some(index) = self
                        .tabs
                        .iter()
                        .position(|tab| tab.pk_request == request_id && request_id != 0)
                    {
                        let was_empty = self.tabs[index].pk_columns.is_empty();
                        let new_pks = pk_names(&outcome.result);
                        let should_reorder = was_empty
                            && !new_pks.is_empty()
                            && self.tabs[index].sort_column.is_none()
                            && self.tabs[index].mode == TableMode::Data;
                        self.tabs[index].pk_columns = new_pks;
                        self.tabs[index].pk_known = true;
                        if should_reorder {
                            self.reload_table(index);
                        }
                        continue;
                    }
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.nullable_request == request_id && request_id != 0)
                    {
                        tab.column_meta = crate::value_menu::parse_column_meta(&outcome.result);
                        let struct_cols = crate::value_menu::parse_structure_columns(&outcome.result);
                        if !struct_cols.is_empty() {
                            tab.structure_columns = struct_cols.clone();
                            if tab.known_columns.is_empty() {
                                tab.known_columns = struct_cols.iter().map(|c| c.name.clone()).collect();
                            }
                            if let Some(set) = tab.result.as_mut() {
                                if set.columns.is_empty() {
                                    set.columns = struct_cols;
                                }
                            }
                        }
                        continue;
                    }
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.count_request == request_id && request_id != 0)
                    {
                        tab.row_total = first_count(&outcome.result);
                        continue;
                    }
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.meta_request == request_id && request_id != 0)
                    {
                        apply_table_meta(&mut tab.meta, &outcome.result);
                        continue;
                    }
                    if self.owns_query_request(request_id) {
                        self.note_query_success(request_id, outcome, elapsed_ms);
                        continue;
                    }
                    let mut discarded_edits = false;
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.request == request_id) {
                        let restore = tab.restore_held && tab.mode == TableMode::Data;
                        let held = if restore { tab.held_edits.take() } else { None };
                        tab.restore_held = false;
                        if held.is_some() {
                            discarded_edits = false;
                        } else if tab.mode != TableMode::Data {
                            // Structure and Index replace the grid. Data edits live in
                            // `held_edits` until the user comes back to Data.
                            discarded_edits = false;
                            tab.pending.clear();
                            tab.pending_deletes.clear();
                            tab.pending_inserts.clear();
                            tab.pending_history.clear();
                        } else {
                            discarded_edits = tab_has_staged_edits(tab);
                            tab.pending.clear();
                            tab.pending_deletes.clear();
                            tab.pending_inserts.clear();
                            tab.pending_history.clear();
                        }
                        if let Some(held) = held {
                            tab.pending = held.pending;
                            tab.pending_deletes = held.pending_deletes;
                            tab.pending_inserts = held.pending_inserts;
                            tab.pending_history = held.pending_history;
                        }
                        tab.loading = false;
                        tab.error = None;
                        tab.message = outcome.message.clone();
                        tab.result = outcome.result;
                        tab.elapsed_ms = Some(elapsed_ms);
                        if tab.kind == TabKind::Table && tab.mode == TableMode::Data {
                            if let Some(set) = tab.result.as_mut() {
                                if set.columns.is_empty() && !tab.structure_columns.is_empty() {
                                    set.columns = tab.structure_columns.clone();
                                }
                            }
                            if tab.known_columns.is_empty() {
                                if let Some(set) = tab.result.as_ref() {
                                    tab.known_columns = set
                                        .columns
                                        .iter()
                                        .map(|column| column.name.clone())
                                        .collect();
                                }
                            }
                        }
                        self.status = format!("{} · {elapsed_ms} ms", tab.message);
                    }
                    if discarded_edits {
                        self.push_toast("Uncommitted edits were discarded.");
                    }
                }
                EngineEvent::QueryFailed {
                    request_id,
                    message,
                } => {
                    if self.dump_matches(request_id) {
                        self.dump_finished(false, Some(message));
                        continue;
                    }
                    if request_id != 0 && self.side_queries.contains_key(&request_id) {
                        let query = self.side_queries.remove(&request_id).unwrap();
                        self.fail_side(query, &message);
                        continue;
                    }
                    if let Some(batch_id) = self.script_requests.remove(&request_id) {
                        self.finish_script(batch_id, false, Some(message));
                        continue;
                    }
                    if request_id != 0 && self.commit_requests.contains_key(&request_id) {
                        let tab_id = self.commit_requests.remove(&request_id).unwrap_or(0);
                        self.commit_failed = true;
                        self.commit_requests.retain(|_, id| *id != tab_id);
                        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                            tab.log.push(ConsoleEntry {
                                at: timestamp_now(),
                                sql: format!("-- {message}"),
                                failed: true,
                            });
                        }
                        self.push_log(format!("-- {message}"), true);
                        self.push_toast(&message);
                        self.status = message;
                        continue;
                    }
                    if self
                        .tabs
                        .iter()
                        .any(|tab| request_id != 0 && tab.pk_request == request_id)
                    {
                        if let Some(tab) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.pk_request == request_id)
                        {
                            tab.pk_known = true;
                            tab.pk_columns.clear();
                        }
                        continue;
                    }
                    if self
                        .tabs
                        .iter()
                        .any(|tab| request_id != 0 && tab.nullable_request == request_id)
                    {
                        // Keep prior map; NULL stays enabled when metadata is unknown.
                        continue;
                    }
                    let meta_connection = self.tabs.iter().find_map(|tab| {
                        if request_id != 0 && tab.meta_request == request_id {
                            tab.connection_id
                        } else {
                            None
                        }
                    });
                    let count_only = meta_connection.is_none()
                        && self
                            .tabs
                            .iter()
                            .any(|tab| request_id != 0 && tab.count_request == request_id);
                    if meta_connection.is_some() || count_only {
                        if let Some(id) = meta_connection {
                            let path = self
                                .store
                                .get(id)
                                .filter(|config| config.engine == EngineKind::Sqlite)
                                .map(|config| config.file_path.clone());
                            if let Some(tab) = self
                                .tabs
                                .iter_mut()
                                .find(|tab| tab.meta_request == request_id)
                            {
                                fill_sqlite_file_size(path.as_deref(), &mut tab.meta);
                            }
                        }
                        continue;
                    }
                    if self.owns_query_request(request_id) {
                        self.note_query_failure(request_id, message);
                        continue;
                    }
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.request == request_id) {
                        tab.loading = false;
                        tab.error = Some(message.clone());
                        tab.elapsed_ms = None;
                        tab.log.push(ConsoleEntry {
                            at: timestamp_now(),
                            sql: format!("-- {message}"),
                            failed: true,
                        });
                    }
                    self.push_log(format!("-- {message}"), true);
                    self.status = message;
                }
                EngineEvent::ImportReady { request_id, sheets } => {
                    self.import_on_ready(request_id, sheets);
                }
                EngineEvent::ImportProgress {
                    request_id,
                    source_index,
                    status,
                    rows_written,
                    message,
                    ..
                } => {
                    self.import_on_progress(
                        request_id,
                        source_index,
                        status,
                        rows_written,
                        &message,
                    );
                    if !message.is_empty()
                        && matches!(
                            status,
                            tablex_core::ImportRunStatus::Error
                                | tablex_core::ImportRunStatus::Done
                                | tablex_core::ImportRunStatus::Cancelled
                        )
                    {
                        self.push_log(
                            format!("-- import: {message}"),
                            status == tablex_core::ImportRunStatus::Error,
                        );
                    } else if message.contains("skipped columns") {
                        self.push_log(format!("-- import: {message}"), false);
                    }
                }
                EngineEvent::ImportFinished {
                    request_id,
                    statements,
                    elapsed_ms,
                    per_source,
                } => {
                    self.import_on_finished(request_id, statements, elapsed_ms, &per_source);
                }
                EngineEvent::ImportFailed {
                    request_id,
                    message,
                } => {
                    self.import_on_failed(request_id, message);
                }
                EngineEvent::TableDescribed {
                    request_id,
                    connection_id,
                    schema,
                    table,
                    columns,
                } => {
                    self.import_on_described(request_id, connection_id, &schema, &table, columns);
                }
                EngineEvent::BackupFinished {
                    connection_id: _,
                    path,
                    bytes,
                    method,
                } => {
                    let size = format_byte_size(bytes);
                    let message = format!("Backed up {size} ({bytes} bytes) to {path}\nMethod: {method}");
                    self.status = format!("Backed up {size} to {path}");
                    self.notice_dialog = Some(NoticeDialog {
                        title: "Backup Succeeded".into(),
                        message,
                        is_error: false,
                    });
                }
                EngineEvent::BackupFailed {
                    connection_id: _,
                    message,
                } => {
                    let text = format!("Backup failed: {message}");
                    self.status = text.clone();
                    self.notice_dialog = Some(NoticeDialog {
                        title: "Backup Failed".into(),
                        message,
                        is_error: true,
                    });
                }
                EngineEvent::RestoreFinished {
                    connection_id,
                    message,
                } => {
                    self.status = message.clone();
                    self.notice_dialog = Some(NoticeDialog {
                        title: "Restore Succeeded".into(),
                        message,
                        is_error: false,
                    });
                    if self.is_connected(connection_id) {
                        self.engine.refresh_schemas(connection_id);
                    }
                }
                EngineEvent::RestoreFailed {
                    connection_id: _,
                    message,
                } => {
                    let text = format!("Restore failed: {message}");
                    self.status = text.clone();
                    self.notice_dialog = Some(NoticeDialog {
                        title: "Restore Failed".into(),
                        message,
                        is_error: true,
                    });
                }
            }
        }
    }

    fn begin_new_connection(&mut self) {
        self.form = FormState::for_new(EngineKind::Postgres);
        self.show_form = true;
    }

    fn edit_connection(&mut self, id: Uuid) {
        let Some(config) = self.store.get(id).cloned() else {
            return;
        };
        let mut config = config;
        hydrate_connection(self.store.path(), &mut config);
        self.form = FormState::from_config(&config);
        self.show_form = true;
    }

    /// Persist the form. Returns the saved id on success.
    fn save_form(&mut self, close: bool) -> Option<Uuid> {
        let config = match self.form_config() {
            Ok(config) => config,
            Err(message) => {
                self.form.set_validation_error(message);
                return None;
            }
        };
        let id = config.id;
        if config.password_storage == PasswordStorage::Keychain
            && !sync_keychain(self.store.path(), &config)
        {
            self.form
                .set_error("Could not save the password in the keychain.");
        }
        // Keep the typed password in memory for this session. Disk copy is cleared
        // again inside ConnectionStore::save for ask-every-time and keychain.
        let mut stored = config.for_persistence();
        if stored.password_storage.keeps_secrets_out_of_config() {
            stored.password = config.password.clone();
            stored.ssh_password = config.ssh_password.clone();
            stored.ssh_passphrase = config.ssh_passphrase.clone();
        }
        let target_changed = self.store.get(id).is_some_and(|prev| {
            prev.engine != stored.engine
                || prev.host != stored.host
                || prev.port != stored.port
                || prev.database != stored.database
                || prev.username != stored.username
                || prev.file_path != stored.file_path
                || prev.ssl_mode != stored.ssl_mode
                || prev.over_ssh != stored.over_ssh
                || prev.ssh_host != stored.ssh_host
                || prev.ssh_port != stored.ssh_port
        });
        if target_changed {
            self.disconnect_id(id);
            self.live.remove(&id);
            self.column_cache.remove(&id);
            self.columns_requested.remove(&id);
            self.schema_picks.remove(&id);
            if self.schema_focus_for == Some(id) {
                self.schema_focus = None;
                self.schema_focus_for = None;
            }
            self.close_tabs_matching(|tab| tab.connection_id == Some(id));
            if self.sidebar_connection == Some(id) {
                self.sidebar_selected.clear();
                self.sidebar_anchor = None;
                self.sidebar_connection = None;
            }
            self.grid_edit = None;
            self.field_editor = None;
        }
        self.store.upsert(stored);
        if let Err(err) = self.store.save() {
            self.form.set_error(err.to_string());
            return None;
        }
        self.selected = Some(id);
        self.form.clear_feedback();
        self.status = "Connection saved".into();
        if close {
            self.show_form = false;
        }
        Some(id)
    }

    fn test_form(&mut self) {
        if self.form.busy {
            return;
        }
        let config = match self.form_config() {
            Ok(config) => config,
            Err(message) => {
                self.form.set_validation_error(message);
                return;
            }
        };
        self.form.clear_feedback();
        self.form.busy = true;
        self.form.pending_test = true;
        self.form.pending_connect = false;
        self.status = "Testing connection…".into();
        self.engine.test_connect(config);
        self.request_tick();
    }

    fn connect_form(&mut self) {
        if self.form.busy {
            return;
        }
        let Some(id) = self.save_form(false) else {
            return;
        };
        let config = match self.form_config() {
            Ok(config) => config,
            Err(message) => {
                self.form.set_validation_error(message);
                return;
            }
        };
        self.form.clear_feedback();
        self.form.busy = true;
        self.form.pending_connect = true;
        self.form.pending_test = false;
        self.selected = Some(id);
        self.note_recent(id);
        self.live.insert(id, LiveConn::connecting());
        // Prefer the form config so Ask-every-time passwords are included.
        self.engine.connect(config);
        self.status = "Connecting…".into();
        self.request_tick();
    }

    fn form_config(&self) -> Result<ConnectionConfig, String> {
        if self.form.name.trim().is_empty() {
            return Err("Name is required".into());
        }
        let mut config = ConnectionConfig::new(self.form.name.trim(), self.form.engine);
        config.id = self.form.id;
        config.group = {
            let group = self.form.group.trim();
            if group.is_empty() {
                "Connections".to_string()
            } else {
                group.to_string()
            }
        };
        config.environment = self.form.environment;
        config.status_color = self.form.status_color;
        config.password_storage = self.form.password_storage;
        config.over_ssh = self.form.over_ssh && self.form.engine.supports_ssh();
        if config.over_ssh {
            if self.form.ssh_host.trim().is_empty() {
                return Err("SSH host is required when Over SSH is enabled".into());
            }
            let ssh_port: u16 = if self.form.ssh_port.trim().is_empty() {
                22
            } else {
                self.form
                    .ssh_port
                    .trim()
                    .parse()
                    .map_err(|_| "SSH port must be a number from 1 to 65535".to_string())?
            };
            if ssh_port == 0 {
                return Err("SSH port must be greater than 0".into());
            }
            config.ssh_host = self.form.ssh_host.trim().to_string();
            config.ssh_port = ssh_port;
            config.ssh_user = self.form.ssh_user.trim().to_string();
            config.ssh_auth = self.form.ssh_auth;
            config.ssh_password = self.form.ssh_password.clone();
            config.ssh_private_key = self.form.ssh_private_key.trim().to_string();
            config.ssh_passphrase = self.form.ssh_passphrase.clone();
            if config.ssh_auth == SshAuthMethod::PrivateKey && config.ssh_private_key.is_empty() {
                return Err("SSH private key path is required".into());
            }
        } else {
            config.ssh_host.clear();
            config.ssh_port = 22;
            config.ssh_user.clear();
            config.ssh_password.clear();
            config.ssh_auth = SshAuthMethod::Password;
            config.ssh_private_key.clear();
            config.ssh_passphrase.clear();
        }
        match self.form.engine {
            EngineKind::Sqlite => {
                if self.form.file_path.trim().is_empty() {
                    return Err("SQLite file path is required".into());
                }
                config.file_path = self.form.file_path.trim().to_string();
                config.create_if_missing = self.form.create_if_missing;
                config.port = 0;
            }
            EngineKind::Postgres
            | EngineKind::Mysql
            | EngineKind::SqlServer
            | EngineKind::Redis => {
                if self.form.host.trim().is_empty() {
                    return Err("Host is required".into());
                }
                let port: u16 = self
                    .form
                    .port
                    .trim()
                    .parse()
                    .map_err(|_| "Port must be a number from 1 to 65535".to_string())?;
                if port == 0 {
                    return Err("Port must be greater than 0".into());
                }
                config.host = self.form.host.trim().to_string();
                config.port = port;
                config.username = self.form.username.clone();
                config.password = self.form.password.clone();
                config.database = self.form.database.trim().to_string();
                config.ssl_mode = self.form.ssl_mode;
                config.ssl_key = self.form.ssl_key.trim().to_string();
                config.ssl_cert = self.form.ssl_cert.trim().to_string();
                config.ssl_ca = self.form.ssl_ca.trim().to_string();
                if self.form.engine == EngineKind::SqlServer {
                    config.encrypt = self.form.encrypt;
                    config.trust_server_certificate = self.form.trust_server_certificate;
                }
                if self.form.engine == EngineKind::Redis {
                    let db = if config.database.is_empty() {
                        0i64
                    } else {
                        config.database.parse().map_err(|_| {
                            "Redis DB index must be an integer from 0 to 15".to_string()
                        })?
                    };
                    if !(0..=15).contains(&db) {
                        return Err("Redis DB index must be from 0 to 15".into());
                    }
                    config.database = db.to_string();
                    if matches!(config.ssl_mode, SslMode::Prefer) {
                        config.ssl_mode = SslMode::Disable;
                    }
                }
            }
        }
        Ok(config)
    }

    fn apply_import_url(&mut self) {
        let input = self.form.import_url.trim();
        let to_parse = if input.is_empty() {
            "postgres://user@localhost/db"
        } else {
            input
        };
        match parse_connection_url(to_parse) {
            Ok(parsed) => {
                let id = self.form.id;
                let keep_name =
                    !self.form.name.trim().is_empty() && self.form.name.trim() != "New connection";
                let name = self.form.name.clone();
                let group = self.form.group.clone();
                let environment = self.form.environment;
                let status_color = self.form.status_color;
                let password_storage = self.form.password_storage;
                let import_url = self.form.import_url.clone();
                let mut form = FormState::from_config(&parsed);
                form.id = id;
                form.group = group;
                form.environment = environment;
                form.status_color = status_color;
                form.password_storage = password_storage;
                form.import_url = import_url;
                if keep_name {
                    form.name = name;
                }
                form.clear_feedback();
                form.test_success = Some("Connection details imported from URL".into());
                self.form = form;
                self.status = "Connection details imported from URL".into();
            }
            Err(err) => self
                .form
                .set_validation_error(format!("Could not import URL: {err}")),
        }
    }

    /// Switch workspace focus to `id` when connecting to or activating another
    /// connection. Keeps existing tabs if reconnecting the same connection or
    /// if `id` already has an open tab; otherwise clears stale tabs from the
    /// previous connection so `focus_id()` immediately tracks `id`.
    fn focus_connection_workspace(&mut self, id: Uuid) {
        self.selected = Some(id);
        if self.pending_restore.is_some() {
            return;
        }
        if self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.connection_id)
            == Some(id)
        {
            return;
        }
        if let Some(index) = self.tabs.iter().position(|tab| tab.connection_id == Some(id)) {
            self.active_tab = index;
            if self.schema_focus_for != Some(id) {
                self.schema_focus = None;
                self.schema_focus_for = None;
            }
            return;
        }
        let pane_count = self.panes.len();
        for pane_idx in 0..pane_count {
            if pane_idx == self.panes.active() {
                continue;
            }
            let (parked, _) = self.panes.parked_items(pane_idx);
            if let Some(tab_idx) = parked.iter().position(|tab| tab.connection_id == Some(id)) {
                self.panes
                    .focus(pane_idx, &mut self.tabs, &mut self.active_tab);
                self.active_tab = tab_idx;
                if self.schema_focus_for != Some(id) {
                    self.schema_focus = None;
                    self.schema_focus_for = None;
                }
                return;
            }
        }
        // Active tab belongs to a different connection — clear old connection's
        // tabs so toolbar, sidebar, schema picker, and workspace switch cleanly.
        if !self.tabs.is_empty() || self.panes.len() > 1 {
            self.clear_workspace_tabs();
        }
        self.sidebar_selected.clear();
        self.sidebar_anchor = None;
        self.sidebar_connection = None;
        self.item_filter.clear();
        self.grid_edit = None;
        self.field_editor = None;
        if self.schema_focus_for != Some(id) {
            self.schema_focus = None;
            self.schema_focus_for = None;
        }
    }

    fn connect_id(&mut self, id: Uuid) {
        let Some(config) = self.store.get(id).cloned() else {
            return;
        };
        let mut config = config;
        hydrate_connection(self.store.path(), &mut config);
        self.form.pending_connect = false;
        self.form.pending_test = false;
        self.form.busy = false;
        self.note_recent(id);
        self.focus_connection_workspace(id);
        let same_database = config.database.trim().is_empty()
            || self
                .live
                .get(&id)
                .and_then(|live| live.active_database.as_deref())
                == Some(config.database.trim());
        if self.is_connected(id) && same_database {
            self.adopt_connection_schema(id);
            self.screen = Screen::Workspace;
            self.status = format!("Switched to {}", config.name);
            return;
        }
        if !same_database {
            self.close_tabs_matching(|tab| {
                tab.kind == TabKind::Table && tab.connection_id == Some(id)
            });
            self.column_cache.remove(&id);
            self.columns_requested.remove(&id);
            self.schema_picks.remove(&id);
        }
        self.live.insert(id, LiveConn::connecting());
        self.engine.connect(config);
        self.status = "Connecting…".into();
        self.screen = Screen::Workspace;
        self.request_tick();
    }

    fn note_recent(&mut self, id: Uuid) {
        self.recent.retain(|saved| *saved != id);
        self.recent.insert(0, id);
        self.recent.truncate(8);
    }

    fn disconnect_id(&mut self, id: Uuid) {
        self.engine.disconnect(id);
        self.request_tick();
    }

    fn delete_connection(&mut self, id: Uuid) {
        self.engine.disconnect(id);
        self.live.remove(&id);
        delete_connection_secrets(self.store.path(), id);
        self.store.remove(id);
        if let Err(err) = self.store.save() {
            self.status = format!("Could not update saved connections: {err}");
        }
        self.tabs.retain(|tab| tab.connection_id != Some(id));
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len().saturating_sub(1);
        }
        if self.selected == Some(id) {
            self.selected = None;
        }
        self.confirm_delete = None;
        self.status = "Connection deleted".into();
    }

    fn open_demo(&mut self) {
        let path = demo_database_path();
        let path_text = path.display().to_string();
        let existing = self
            .store
            .connections()
            .iter()
            .find(|config| config.engine == EngineKind::Sqlite && config.file_path == path_text)
            .cloned();
        let mut config = if let Some(config) = existing {
            config
        } else {
            let mut config = ConnectionConfig::sqlite("Demo SQLite", path_text);
            config.group = "Local".into();
            config.environment = Environment::Local;
            config
        };
        config.create_if_missing = true;
        let id = config.id;
        self.store.upsert(config.clone());
        if let Err(err) = self.store.save() {
            self.status = format!("Could not save the demo connection: {err}");
            return;
        }
        self.selected = Some(id);
        self.note_recent(id);
        self.screen = Screen::Workspace;
        self.sidebar_tab = SidebarTab::Items;
        if self.is_connected(id) {
            self.open_query(id, "Demo query", DEMO_SQL);
            self.open_table(id, "main", "customers");
            return;
        }
        self.demo_pending = Some(id);
        self.live.insert(id, LiveConn::connecting());
        self.engine.open_demo(config);
        self.status = format!("Opening demo database at {}", path.display());
        self.request_tick();
    }

    fn backup_selected(&mut self) {
        let Some(id) = self.focus_id() else {
            self.push_toast("Select a connection to back up.");
            return;
        };
        let Some(config) = self.store.get(id).cloned() else {
            return;
        };
        if config.engine == EngineKind::Redis {
            self.push_toast("Backup is supported for SQL databases.");
            return;
        }
        if config.engine == EngineKind::Sqlite && !Path::new(&config.file_path).is_file() {
            self.push_toast("SQLite file was not found.");
            return;
        }
        self.prompt_for(path_prompt::PathPurpose::Backup { id });
    }

    fn restore_selected(&mut self) {
        let Some(id) = self.focus_id() else {
            self.push_toast("Select a connection to restore.");
            return;
        };
        if self.read_only {
            self.push_toast("Read-only is on. Restore was not run.");
            return;
        }
        let Some(config) = self.store.get(id).cloned() else {
            return;
        };
        if config.engine == EngineKind::Redis {
            self.push_toast("Restore is supported for SQL databases.");
            return;
        }
        self.prompt_for(path_prompt::PathPurpose::Restore { id });
    }

    fn open_table(&mut self, connection_id: Uuid, schema: &str, table: &str) {
        self.open_table_mode(connection_id, schema, table, TableMode::Data, false);
    }

    fn open_table_mode(
        &mut self,
        connection_id: Uuid,
        schema: &str,
        table: &str,
        mode: TableMode,
        force_new: bool,
    ) {
        self.note_navigation(connection_id, schema, table);
        if !force_new {
            if let Some(index) = self.tabs.iter().position(|tab| {
                tab.kind == TabKind::Table
                    && tab.connection_id == Some(connection_id)
                    && tab.schema == schema
                    && tab.table == table
            }) {
                self.active_tab = index;
                if mode != TableMode::Data {
                    self.tabs[index].mode = mode;
                }
                self.reload_table(index);
                return;
            }
        }
        let title = table.to_string();
        let id = self.alloc_tab_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Table,
            title,
            connection_id: Some(connection_id),
            sql: String::new(),
            schema: schema.to_string(),
            table: table.to_string(),
            limit: 300,
            offset: 0,
            request: 0,
            loading: false,
            error: None,
            result: None,
            message: String::new(),
            elapsed_ms: None,
            cursor: 0,
            file_path: None,
            row_limit: None,
            log: Vec::new(),
            count_request: 0,
            meta_request: 0,
            row_total: None,
            meta: TableMeta::default(),
            mode,
            filters: Vec::new(),
            applied_filters: Vec::new(),
            filters_open: false,
            columns_open: false,
            column_draft: Vec::new(),
            limit_open: false,
            limit_draft: String::new(),
            offset_draft: String::new(),
            sort_column: None,
            sort_desc: true,
            known_columns: Vec::new(),
            hidden_columns: Vec::new(),
            pending: HashMap::new(),
            pending_deletes: HashSet::new(),
            pending_inserts: Vec::new(),
            pending_history: pending_history::PendingHistory::default(),
            pk_columns: Vec::new(),
            pk_known: false,
            pk_request: 0,
            column_meta: HashMap::new(),
            structure_columns: Vec::new(),
            nullable_request: 0,
            held_edits: None,
            restore_held: false,
            pages: Vec::new(),
            active_page: 0,
            query_params: HashMap::new(),
            quick_find: String::new(),
            quick_find_open: false,
        });
        self.active_tab = self.tabs.len() - 1;
        let index = self.active_tab;
        self.reload_table(index);
    }

    fn open_query(&mut self, connection_id: Uuid, title: &str, sql: &str) {
        let id = self.alloc_tab_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Query,
            title: title.to_string(),
            connection_id: Some(connection_id),
            sql: sql.to_string(),
            schema: String::new(),
            table: String::new(),
            limit: QUERY_ROW_CAP,
            offset: 0,
            request: 0,
            loading: false,
            error: None,
            result: None,
            message: String::new(),
            elapsed_ms: None,
            cursor: 0,
            file_path: None,
            row_limit: None,
            log: Vec::new(),
            count_request: 0,
            meta_request: 0,
            row_total: None,
            meta: TableMeta::default(),
            mode: TableMode::Data,
            filters: Vec::new(),
            applied_filters: Vec::new(),
            filters_open: false,
            columns_open: false,
            column_draft: Vec::new(),
            limit_open: false,
            limit_draft: String::new(),
            offset_draft: String::new(),
            sort_column: None,
            sort_desc: true,
            known_columns: Vec::new(),
            hidden_columns: Vec::new(),
            pending: HashMap::new(),
            pending_deletes: HashSet::new(),
            pending_inserts: Vec::new(),
            pending_history: pending_history::PendingHistory::default(),
            pk_columns: Vec::new(),
            pk_known: false,
            pk_request: 0,
            column_meta: HashMap::new(),
            structure_columns: Vec::new(),
            nullable_request: 0,
            held_edits: None,
            restore_held: false,
            pages: Vec::new(),
            active_page: 0,
            query_params: HashMap::new(),
            quick_find: String::new(),
            quick_find_open: false,
        });
        self.active_tab = self.tabs.len() - 1;
    }

    fn new_query(&mut self) {
        let connection_id = self
            .selected
            .filter(|id| self.is_connected(*id))
            .or_else(|| self.focus_id().filter(|id| self.is_connected(*id)));
        let count = self
            .tabs
            .iter()
            .filter(|tab| tab.kind == TabKind::Query)
            .count();
        let title = if count == 0 {
            "SQL Query".to_string()
        } else {
            format!("SQL Query {}", count + 1)
        };
        let id = self.alloc_tab_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Query,
            title,
            connection_id,
            sql: String::new(),
            schema: String::new(),
            table: String::new(),
            limit: QUERY_ROW_CAP,
            offset: 0,
            request: 0,
            loading: false,
            error: None,
            result: None,
            message: String::new(),
            elapsed_ms: None,
            cursor: 0,
            file_path: None,
            row_limit: None,
            log: Vec::new(),
            count_request: 0,
            meta_request: 0,
            row_total: None,
            meta: TableMeta::default(),
            mode: TableMode::Data,
            filters: Vec::new(),
            applied_filters: Vec::new(),
            filters_open: false,
            columns_open: false,
            column_draft: Vec::new(),
            limit_open: false,
            limit_draft: String::new(),
            offset_draft: String::new(),
            sort_column: None,
            sort_desc: true,
            known_columns: Vec::new(),
            hidden_columns: Vec::new(),
            pending: HashMap::new(),
            pending_deletes: HashSet::new(),
            pending_inserts: Vec::new(),
            pending_history: pending_history::PendingHistory::default(),
            pk_columns: Vec::new(),
            pk_known: false,
            pk_request: 0,
            column_meta: HashMap::new(),
            structure_columns: Vec::new(),
            nullable_request: 0,
            held_edits: None,
            restore_held: false,
            pages: Vec::new(),
            active_page: 0,
            query_params: HashMap::new(),
            quick_find: String::new(),
            quick_find_open: false,
        });
        self.active_tab = self.tabs.len() - 1;
        self.screen = Screen::Workspace;
        self.sidebar_tab = SidebarTab::Queries;
        if connection_id.is_none() {
            self.status = "Query tab is not attached to a live connection yet".into();
        }
    }

    fn ensure_filter_row(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if !tab.filters_open || !tab.filters.is_empty() {
            return;
        }
        let column = tab.known_columns.first().cloned().unwrap_or_default();
        tab.filters.push(table_sql::RowFilter::new(column));
    }

    fn cycle_sort(&mut self, index: usize, column: &str) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if tab.sort_column.as_deref() != Some(column) {
            tab.sort_column = Some(column.to_string());
            tab.sort_desc = true;
        } else if tab.sort_desc {
            tab.sort_desc = false;
        } else {
            tab.sort_column = None;
        }
    }

    fn reload_table(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let Some(connection_id) = tab.connection_id else {
            return;
        };
        if !self.is_connected(connection_id) {
            self.tabs[index].error = Some("Not connected".into());
            self.tabs[index].loading = false;
            return;
        }
        let tab_id = tab.id;
        self.flush_grid_edit();
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let schema = tab.schema.clone();
        let table = tab.table.clone();
        let limit = tab.limit.max(1);
        let offset = tab.offset;
        let mode = tab.mode;
        let hidden = tab.hidden_columns.clone();
        let columns = tab.known_columns.clone();
        let filters = tab.applied_filters.clone();
        let sort_column = tab.sort_column.clone();
        let sort_desc = tab.sort_desc;
        let config = self.store.get(connection_id).cloned();
        let engine = config
            .as_ref()
            .map(|config| config.engine)
            .unwrap_or(EngineKind::Sqlite);
        let meta_schema = if engine == EngineKind::Mysql && schema.is_empty() {
            config
                .as_ref()
                .map(|config| config.database.clone())
                .unwrap_or_default()
        } else {
            schema.clone()
        };
        // Redis has no Structure/Index; keep the keys browser on Data.
        let mode = if engine.is_redis() && mode != TableMode::Data {
            self.tabs[index].mode = TableMode::Data;
            TableMode::Data
        } else {
            mode
        };
        let request = self.alloc_request();
        self.tabs[index].request = request;
        self.tabs[index].count_request = 0;
        self.tabs[index].meta_request = 0;
        self.tabs[index].pk_request = 0;
        self.tabs[index].nullable_request = 0;
        self.tabs[index].loading = true;
        self.tabs[index].error = None;
        if self
            .grid_edit
            .as_ref()
            .is_some_and(|edit| edit.tab_id == tab_id)
        {
            self.grid_edit = None;
        }

        if engine.is_redis() {
            self.note_table_sql(
                index,
                &format!("-- Redis SCAN {schema}.{table} LIMIT {limit} OFFSET {offset}"),
            );
            self.engine
                .fetch_table(request, connection_id, schema, table, limit, offset);
            self.request_tick();
            return;
        }

        let count_filters: &[table_sql::RowFilter] = if mode == TableMode::Data {
            &filters
        } else {
            &[]
        };
        let pk_columns = self.tabs[index].pk_columns.clone();
        let load_sql = match mode {
            TableMode::Data => table_sql::table_select_sql_with_pk(
                engine,
                &schema,
                &table,
                &columns,
                &hidden,
                &filters,
                sort_column.as_deref(),
                sort_desc,
                &pk_columns,
                limit,
                offset,
            ),
            TableMode::Structure => table_sql::structure_sql(engine, &meta_schema, &table),
            TableMode::Index => table_sql::index_sql(engine, &meta_schema, &table),
            TableMode::Relation => table_sql::relation_sql(engine, &meta_schema, &table),
        };
        let Some(load_sql) = load_sql else {
            self.tabs[index].error =
                Some("Could not build the table query. Choose at least one column.".into());
            self.tabs[index].loading = false;
            return;
        };
        let count_sql = table_sql::table_count_sql(engine, &schema, &table, count_filters);
        let meta_sql = table_meta_sql(engine, &meta_schema, &table);
        let pk_sql = if mode == TableMode::Data {
            table_sql::primary_key_sql(engine, &meta_schema, &table)
        } else {
            None
        };
        let nullable_sql = if mode == TableMode::Data {
            table_sql::structure_sql(engine, &meta_schema, &table)
        } else {
            None
        };
        let count_request = self.alloc_request();
        let meta_request = self.alloc_request();
        let pk_request = if pk_sql.is_some() {
            self.alloc_request()
        } else {
            0
        };
        let nullable_request = if nullable_sql.is_some() {
            self.alloc_request()
        } else {
            0
        };
        self.tabs[index].count_request = count_request;
        self.tabs[index].meta_request = meta_request;
        self.tabs[index].pk_request = pk_request;
        self.tabs[index].nullable_request = nullable_request;
        if pk_sql.is_some() && !self.tabs[index].pk_known {
            self.tabs[index].pk_columns.clear();
        }
        if nullable_sql.is_some() {
            self.tabs[index].column_meta.clear();
        }
        self.note_table_sql(index, &load_sql);
        if let Some(sql) = &count_sql {
            self.note_table_sql(index, sql);
        }
        let max_rows = match mode {
            TableMode::Data => limit,
            TableMode::Structure | TableMode::Index | TableMode::Relation => 500,
        };
        self.engine
            .execute(request, connection_id, load_sql, max_rows);
        if let Some(sql) = count_sql {
            self.engine.execute(count_request, connection_id, sql, 1);
        }
        if let Some(sql) = meta_sql {
            self.engine.execute(meta_request, connection_id, sql, 1);
        }
        if let Some(sql) = pk_sql {
            self.engine.execute(pk_request, connection_id, sql, 32);
        }
        if let Some(sql) = nullable_sql {
            self.engine
                .execute(nullable_request, connection_id, sql, 500);
        }
        self.request_tick();
    }

    fn note_table_sql(&mut self, index: usize, sql: &str) {
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.log.push(ConsoleEntry {
                at: timestamp_now(),
                sql: sql.to_string(),
                failed: false,
            });
        }
        self.push_log(sql, false);
    }

    fn run_query(&mut self, index: usize) {
        self.run_editor(index, false);
    }

    fn run_all_queries(&mut self, index: usize) {
        self.run_editor(index, true);
    }

    fn run_editor(&mut self, index: usize, all: bool) {
        self.launch_editor(index, all);
    }

    fn load_schema(&mut self, connection_id: Uuid, schema: &str) {
        if let Some(live) = self.live.get_mut(&connection_id) {
            if let Some(node) = live.schemas.iter_mut().find(|node| node.name == schema) {
                if node.loading {
                    return;
                }
                node.loading = true;
                node.error = None;
            }
        }
        if let Some(engine) = self.store.get(connection_id).map(|config| config.engine) {
            let sql = relations_log_sql(engine, schema);
            self.log_on_connection(connection_id, &sql);
        }
        self.engine.list_relations(connection_id, schema);
        self.request_tick();
    }

    fn log_schema_list(&mut self, connection_id: Uuid) {
        let Some(engine) = self.store.get(connection_id).map(|config| config.engine) else {
            return;
        };
        self.log_on_connection(connection_id, tablex_engine::schema_list_sql(engine));
    }

    fn run_side(&mut self, connection_id: Uuid, sql: String, kind: SideKind, max_rows: u64) {
        let request = self.alloc_request();
        self.log_on_connection(connection_id, &sql);
        self.side_queries.insert(
            request,
            SideQuery {
                connection_id,
                kind,
            },
        );
        self.engine.execute(request, connection_id, sql, max_rows);
        self.request_tick();
    }

    fn start_script(&mut self, mut batch: ScriptBatch, statements: Vec<String>) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        if statements.is_empty() {
            self.push_toast("Nothing to run.");
            return;
        }
        let connection_id = batch.connection_id;
        let batch_id = self.alloc_request();
        let mut queue: std::collections::VecDeque<String> = statements.into();
        let first_sql = queue.pop_front().unwrap();
        batch.remaining = queue;
        self.script_batches.insert(batch_id, batch);

        let request = self.alloc_request();
        self.log_on_connection(connection_id, &first_sql);
        self.script_requests.insert(request, batch_id);
        self.engine.execute(request, connection_id, first_sql, 1);

        self.status = "Running…".into();
        self.request_tick();
    }

    fn finish_side(&mut self, query: SideQuery, result: Option<ResultSet>) {
        match query.kind {
            SideKind::OverviewCount { schema, name } => {
                if let Some(overview) = self.overview_mut(&schema, &name) {
                    overview.rows = first_count(&result);
                }
            }
            SideKind::OverviewMeta { schema, name } => {
                if let Some(overview) = self.overview_mut(&schema, &name) {
                    apply_table_meta(&mut overview.meta, &result);
                }
            }
            SideKind::OverviewDdl { schema, name } => {
                let text = result.as_ref().map(scripts::ddl_text).unwrap_or_default();
                if let Some(overview) = self.overview_mut(&schema, &name) {
                    overview.ddl = text;
                }
            }
            SideKind::CopyDdl => {
                let text = result.as_ref().map(scripts::ddl_text).unwrap_or_default();
                self.copy_text_toast(&text);
            }
            SideKind::Catalog {
                schema,
                name,
                purpose,
            } => {
                let columns = result
                    .as_ref()
                    .map(scripts::parse_columns)
                    .unwrap_or_default();
                if columns.is_empty() {
                    self.push_toast("No columns came back for that table.");
                    return;
                }
                let engine = self
                    .store
                    .get(query.connection_id)
                    .map(|config| config.engine)
                    .unwrap_or(EngineKind::Sqlite);
                match purpose {
                    CatalogUse::Laravel => {
                        let php = scripts::laravel_migration(&name, &columns);
                        self.copy_text_toast(&php);
                    }
                    CatalogUse::Create | CatalogUse::Overview => {
                        match scripts::create_script(engine, &schema, &name, &columns) {
                            Ok(sql) => match purpose {
                                CatalogUse::Overview => {
                                    if let Some(overview) = self.overview_mut(&schema, &name) {
                                        overview.ddl = sql;
                                    }
                                }
                                _ => self.copy_text_toast(&sql),
                            },
                            Err(_) => self.push_toast("Could not build the creation script."),
                        }
                    }
                }
            }
            SideKind::ExportColumns => self.note_export_columns(result),
            SideKind::ExportData { index } => self.note_export_data(index, result),
            SideKind::ExportCatalog { index } => self.note_export_catalog(index, result),
            SideKind::ColumnCatalog => {
                self.store_column_catalog(query.connection_id, result);
            }
            SideKind::DiagramColumns { schema } => self.note_diagram_columns(&schema, result),
            SideKind::DiagramForeignKeys { schema } => self.note_diagram_fks(&schema, result),
            SideKind::UsersList => self.note_users(result),
            SideKind::UserGrants { user, host } => {
                let _ = (user, host);
                self.note_user_grants(result);
            }
            SideKind::RedisLoad => {
                let pair = self
                    .redis_draft
                    .as_ref()
                    .is_some_and(|draft| matches!(draft.type_name.as_str(), "hash" | "zset"));
                let body = result
                    .as_ref()
                    .map(|set| redis_result_body(set, pair))
                    .unwrap_or_default();
                if let Some(draft) = self.redis_draft.as_mut() {
                    draft.body = body;
                    draft.dirty = false;
                }
                self.status = "Redis value loaded.".into();
            }
        }
    }

    fn fail_side(&mut self, query: SideQuery, message: &str) {
        if matches!(query.kind, SideKind::ColumnCatalog) {
            return;
        }
        self.log_on_connection(query.connection_id, &format!("-- {message}"));
        if let SideKind::OverviewMeta { schema, name } = &query.kind {
            let sqlite = self
                .store
                .get(query.connection_id)
                .is_some_and(|config| config.engine == EngineKind::Sqlite);
            if sqlite {
                let path = self
                    .store
                    .get(query.connection_id)
                    .map(|config| config.file_path.clone());
                if let Some(overview) = self.overview_mut(schema, name) {
                    fill_sqlite_file_size(path.as_deref(), &mut overview.meta);
                }
                return;
            }
        }
        if matches!(
            query.kind,
            SideKind::ExportColumns | SideKind::ExportData { .. } | SideKind::ExportCatalog { .. }
        ) {
            self.fail_export(message);
            return;
        }
        match &query.kind {
            SideKind::DiagramColumns { .. } => {
                self.diagram_failed(message, true);
                return;
            }
            SideKind::DiagramForeignKeys { .. } => {
                self.diagram_failed(message, false);
                return;
            }
            SideKind::UsersList | SideKind::UserGrants { .. } => {
                if let Some(session) = self.users.as_mut() {
                    session.loading = false;
                    session.status = message.to_string();
                }
            }
            _ => {}
        }
        self.push_toast(message.to_string());
    }

    fn overview_mut(&mut self, schema: &str, name: &str) -> Option<&mut ItemOverview> {
        self.overview
            .as_mut()
            .filter(|overview| overview.schema == schema && overview.name == name)
    }

    fn copy_text_toast(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            self.push_toast("Nothing to copy.");
            return;
        }
        self.ctx.copy_text(text.to_string());
        self.push_toast("Copied.");
    }

    fn finish_script(&mut self, batch_id: u64, ok: bool, message: Option<String>) {
        let Some(batch) = self.script_batches.get_mut(&batch_id) else {
            return;
        };
        if !ok {
            batch.failed = true;
            if batch.message.is_empty() {
                batch.message = message
                    .clone()
                    .unwrap_or_else(|| "The statement failed.".into());
            }
            batch.remaining.clear();
        } else if let Some(next_sql) = batch.remaining.pop_front() {
            let connection_id = batch.connection_id;
            let request = self.alloc_request();
            self.log_on_connection(connection_id, &next_sql);
            self.script_requests.insert(request, batch_id);
            self.engine.execute(request, connection_id, next_sql, 1);
            self.request_tick();
            return;
        }
        let batch = self.script_batches.remove(&batch_id).unwrap();
        if batch.failed {
            let message = batch.message;
            let user_admin = batch.user_admin;
            self.log_on_connection(batch.connection_id, &format!("-- {message}"));
            if user_admin {
                self.users_script_finished(false, &message);
            }
            self.push_toast(message);
            return;
        }
        let connection_id = batch.connection_id;
        for (schema, old_name, new_name) in &batch.rename_tabs {
            for tab in &mut self.tabs {
                if tab.connection_id == Some(connection_id)
                    && tab.table == *old_name
                    && tab.schema == *schema
                {
                    tab.table = new_name.clone();
                    tab.title = format!("{schema}.{new_name}");
                }
            }
        }
        for (schema, name) in &batch.deleted {
            self.close_tabs_for(connection_id, schema, name);
            if let Some(pins) = self.pinned_items.get_mut(&connection_id) {
                pins.retain(|(pinned_schema, pinned_name)| {
                    pinned_schema != schema || pinned_name != name
                });
            }
            self.sidebar_selected
                .retain(|item| !item.same(schema, name));
        }
        for schema in &batch.schemas {
            self.load_schema(connection_id, schema);
        }
        let refresh = batch.refresh.clone();
        let toast = batch.toast.clone();
        let user_admin = batch.user_admin;
        for (schema, name) in refresh {
            let indexes: Vec<usize> = self
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(index, tab)| {
                    if tab.kind == TabKind::Table
                        && tab.connection_id == Some(connection_id)
                        && tab.schema == schema
                        && tab.table == name
                    {
                        Some(index)
                    } else {
                        None
                    }
                })
                .collect();
            for index in indexes {
                self.reload_table(index);
            }
        }
        if user_admin {
            self.users_script_finished(true, &toast);
        }
        self.push_toast(toast);
    }

    fn close_tabs_for(&mut self, connection_id: Uuid, schema: &str, name: &str) {
        let mut index = self.tabs.len();
        while index > 0 {
            index -= 1;
            let tab = &self.tabs[index];
            if tab.kind == TabKind::Table
                && tab.connection_id == Some(connection_id)
                && tab.schema == schema
                && tab.table == name
            {
                self.close_tab(index);
            }
        }
    }

    fn log_on_connection(&mut self, connection_id: Uuid, sql: &str) {
        let index = if self
            .tabs
            .get(self.active_tab)
            .is_some_and(|tab| tab.connection_id == Some(connection_id))
        {
            Some(self.active_tab)
        } else {
            self.tabs
                .iter()
                .rposition(|tab| tab.connection_id == Some(connection_id))
        };
        if let Some(index) = index {
            self.note_table_sql(index, sql);
        } else {
            self.push_log(sql, false);
        }
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let id = self.tabs[index].id;
        self.selected_rows.remove(&id);
        self.selection_anchor.remove(&id);
        if self.grid_edit.as_ref().is_some_and(|e| e.tab_id == id) {
            self.grid_edit = None;
        }
        if self.field_editor.as_ref().is_some_and(|e| e.tab_id == id) {
            self.field_editor = None;
        }
        self.tabs.remove(index);
        if self.active_tab > index {
            self.active_tab -= 1;
        }
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len().saturating_sub(1);
        }
        if self.tabs.is_empty() && self.panes.len() > 1 {
            self.pane_close_after = Some(self.panes.active());
        }
        // An emptied pane must yield to its sibling before later shortcut code
        // (or this same frame's paint) indexes `self.tabs`.
        self.panes
            .collapse_empty(&mut self.tabs, &mut self.active_tab);
        if !self.tabs.iter().any(|t| t.kind == TabKind::Diagram) {
            self.diagram = None;
        }
    }

    pub(super) fn close_other_tabs(&mut self, keep: usize) {
        if keep >= self.tabs.len() || self.tabs.len() <= 1 {
            return;
        }
        let mut idx = self.tabs.len();
        while idx > 0 {
            idx -= 1;
            if idx != keep {
                self.close_tab(idx);
            }
        }
    }

    pub(super) fn close_tabs_to_right(&mut self, index: usize) {
        while self.tabs.len() > index + 1 {
            let last = self.tabs.len() - 1;
            self.close_tab(last);
        }
    }

    pub(super) fn close_all_tabs(&mut self) {
        while !self.tabs.is_empty() {
            let last = self.tabs.len() - 1;
            self.close_tab(last);
        }
    }

    fn close_tabs_matching(&mut self, predicate: impl Fn(&Tab) -> bool) {
        let mut removed_ids = Vec::new();
        for tab in &self.tabs {
            if predicate(tab) {
                removed_ids.push(tab.id);
            }
        }
        for pane_idx in 0..self.panes.len() {
            if pane_idx == self.panes.active() {
                continue;
            }
            for tab in self.panes.parked_items(pane_idx).0 {
                if predicate(tab) {
                    removed_ids.push(tab.id);
                }
            }
        }
        for id in &removed_ids {
            self.selected_rows.remove(id);
            self.selection_anchor.remove(id);
            if self.grid_edit.as_ref().is_some_and(|e| e.tab_id == *id) {
                self.grid_edit = None;
            }
            if self.field_editor.as_ref().is_some_and(|e| e.tab_id == *id) {
                self.field_editor = None;
            }
        }
        self.panes
            .retain_where(&mut self.tabs, &mut self.active_tab, |tab| !predicate(tab));
    }

    fn commit_table_edits(&mut self) {
        self.flush_grid_edit();
        let Some(index) = self.active_table_index() else {
            self.push_toast("Nothing to commit.");
            return;
        };
        // A second Ctrl+S while the first save is still running must not queue
        // another batch, and must not toast "Nothing to commit." once the
        // in-flight save has already cleared the staged edits.
        let tab_id = self.tabs[index].id;
        if self.commit_requests.values().any(|id| *id == tab_id) {
            return;
        }
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        if !tab_has_staged_edits(&self.tabs[index]) {
            self.push_toast("Nothing to commit.");
            return;
        }
        let Some(connection_id) = self.tabs[index].connection_id else {
            self.push_toast("Connect to a database before committing.");
            return;
        };
        let Some(engine) = self.store.get(connection_id).map(|config| config.engine) else {
            return;
        };
        let Some(result) = self.tabs[index].result.clone() else {
            self.push_toast("Nothing to commit.");
            return;
        };
        if engine == EngineKind::Redis {
            let mut cmds = Vec::new();
            let mut skipped_rows = std::collections::HashSet::new();
            let rq = |s: &str| {
                format!(
                    "\"{}\"",
                    s.replace('\\', "\\\\")
                        .replace('"', "\\\"")
                        .replace('\n', "\\n")
                        .replace('\r', "\\r")
                        .replace('\t', "\\t")
                )
            };
            let mut delete_rows: Vec<usize> = self.tabs[index].pending_deletes.iter().copied().collect();
            delete_rows.sort_unstable();
            for row in delete_rows {
                if let Some(key) = result.rows.get(row).and_then(|r| r.first()).map(|c| c.display()) {
                    cmds.push(format!("DEL {}", rq(&key)));
                }
            }
            let mut edited_rows: Vec<usize> = self.tabs[index].pending.keys().copied().collect();
            edited_rows.sort_unstable();
            for row in edited_rows {
                if self.tabs[index].pending_deletes.contains(&row) {
                    continue;
                }
                let Some(cells) = self.tabs[index].pending.get(&row) else {
                    continue;
                };
                if cells.is_empty() {
                    continue;
                }
                let Some(orig) = result.rows.get(row) else {
                    continue;
                };
                let orig_key = orig.first().map(|c| c.display()).unwrap_or_default().to_string();
                let type_name = orig.get(1).map(|c| c.display()).unwrap_or_default().to_string();
                let mut active_key = orig_key.clone();
                if let Some(new_key_val) = cells.get("key") {
                    let new_key = match new_key_val {
                        table_sql::PendingValue::Text(t) => t.clone(),
                        _ => String::new(),
                    };
                    if !new_key.is_empty() && new_key != orig_key {
                        cmds.push(format!("RENAME {} {}", rq(&orig_key), rq(&new_key)));
                        active_key = new_key;
                    }
                }
                if let Some(preview_val) = cells.get("preview") {
                    if type_name == "string" {
                        let orig_size = orig
                            .get(3)
                            .map(|c| c.display())
                            .and_then(|s| s.parse::<usize>().ok())
                            .unwrap_or(0);
                        let orig_preview = orig.get(4).map(|c| c.display()).unwrap_or_default();
                        if orig_size > 80 || orig_preview.starts_with("\\x") {
                            self.push_toast(format!(
                                "Skipped {active_key}: open in the right inspector to edit long or binary Redis values."
                            ));
                            skipped_rows.insert(row);
                            continue;
                        }
                        let text = match preview_val {
                            table_sql::PendingValue::Text(t) => t.clone(),
                            table_sql::PendingValue::Null => String::new(),
                            table_sql::PendingValue::Bool(b) => b.to_string(),
                            table_sql::PendingValue::Default | table_sql::PendingValue::Now => String::new(),
                        };
                        cmds.push(format!("SET {} {}", rq(&active_key), rq(&text)));
                    } else {
                        self.push_toast(format!(
                            "Skipped {active_key}: edit complex Redis types (hash/list/set/zset) in the right inspector."
                        ));
                        skipped_rows.insert(row);
                        continue;
                    }
                }
                if let Some(ttl_val) = cells.get("ttl") {
                    let ttl_str = match ttl_val {
                        table_sql::PendingValue::Text(t) => t.trim().to_string(),
                        _ => String::new(),
                    };
                    if ttl_str.is_empty() || ttl_str == "∞" || ttl_str == "-1" {
                        cmds.push(format!("PERSIST {}", rq(&active_key)));
                    } else if let Ok(secs) = ttl_str.parse::<i64>() {
                        if secs > 0 {
                            cmds.push(format!("EXPIRE {} {secs}", rq(&active_key)));
                        } else {
                            cmds.push(format!("PERSIST {}", rq(&active_key)));
                        }
                    } else {
                        self.push_toast("TTL must be a positive number of seconds, -1, or ∞.");
                        return;
                    }
                }
            }
            for insert in &self.tabs[index].pending_inserts {
                let key = match insert.get("key") {
                    Some(table_sql::PendingValue::Text(t)) if !t.trim().is_empty() => t.trim().to_string(),
                    _ => {
                        self.push_toast("New Redis rows require a key name.");
                        return;
                    }
                };
                let val = match insert.get("preview") {
                    Some(table_sql::PendingValue::Text(t)) => t.clone(),
                    _ => String::new(),
                };
                cmds.push(format!("SET {} {}", rq(&key), rq(&val)));
            }
            if cmds.is_empty() {
                if skipped_rows.is_empty() {
                    self.push_toast("Nothing to commit.");
                }
                return;
            }
            self.commit_failed = false;
            if skipped_rows.is_empty() {
                self.commit_skipped_rows.remove(&tab_id);
            } else {
                self.commit_skipped_rows.insert(tab_id, skipped_rows);
            }
            for cmd in cmds {
                let request = self.alloc_request();
                self.note_table_sql(index, &cmd);
                self.commit_requests.insert(request, tab_id);
                self.engine.execute(request, connection_id, cmd, 1);
            }
            self.status = "Saving…".into();
            self.request_tick();
            return;
        }
        let needs_pk = !self.tabs[index].pending_deletes.is_empty()
            || self.tabs[index]
                .pending
                .values()
                .any(|cells| !cells.is_empty());
        if needs_pk && !self.tabs[index].pk_known {
            self.push_toast("Still reading the primary key for this table.");
            return;
        }
        let columns: Vec<String> = result
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect();
        let pk = self.tabs[index].pk_columns.clone();
        let schema = self.tabs[index].schema.clone();
        let table = self.tabs[index].table.clone();
        let pending = self.tabs[index].pending.clone();
        let deletes = self.tabs[index].pending_deletes.clone();
        let inserts = self.tabs[index].pending_inserts.clone();
        let mut statements = Vec::new();
        let mut delete_rows: Vec<usize> = deletes.iter().copied().collect();
        delete_rows.sort_unstable();
        for row in delete_rows {
            let Some(original) = result.rows.get(row) else {
                continue;
            };
            match table_sql::delete_sql(engine, &schema, &table, &pk, &columns, original) {
                Ok(sql) => statements.push(sql),
                Err(err) => {
                    self.push_toast(err.message());
                    return;
                }
            }
        }
        for (row, cells) in &pending {
            if cells.is_empty() || deletes.contains(row) {
                continue;
            }
            let Some(original) = result.rows.get(*row) else {
                continue;
            };
            let changes: Vec<(String, table_sql::PendingValue)> = cells
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            match table_sql::update_sql(engine, &schema, &table, &pk, &columns, original, &changes)
            {
                Ok(sql) if sql.is_empty() => {}
                Ok(sql) => statements.push(sql),
                Err(err) => {
                    self.push_toast(err.message());
                    return;
                }
            }
        }
        for values in &inserts {
            match table_sql::insert_row_sql(engine, &schema, &table, values) {
                Some(sql) => statements.push(sql),
                None => {
                    self.push_toast("This engine cannot insert a staged row.");
                    return;
                }
            }
        }
        if statements.is_empty() {
            self.push_toast("Nothing to commit.");
            return;
        }
        self.commit_failed = false;
        let use_txn = engine != EngineKind::Redis && statements.len() > 1;
        if use_txn {
            self.note_table_sql(
                index,
                if engine == EngineKind::SqlServer {
                    "BEGIN TRANSACTION"
                } else {
                    "BEGIN"
                },
            );
            for sql in &statements {
                self.note_table_sql(index, sql);
            }
            self.note_table_sql(index, "COMMIT");
            let request = self.alloc_request();
            self.commit_requests.insert(request, tab_id);
            self.engine
                .execute_transaction(request, connection_id, statements);
        } else {
            for sql in statements {
                let request = self.alloc_request();
                self.note_table_sql(index, &sql);
                self.commit_requests.insert(request, tab_id);
                self.engine.execute(request, connection_id, sql, 1);
            }
        }
        self.status = "Saving…".into();
        self.request_tick();
    }

    fn discard_table_edits(&mut self) {
        self.grid_edit = None;
        self.field_editor = None;
        let Some(index) = self.active_table_index() else {
            self.push_toast("Nothing to discard.");
            return;
        };
        if !tab_has_staged_edits(&self.tabs[index]) {
            self.push_toast("Nothing to discard.");
            return;
        }
        self.tabs[index].pending.clear();
        self.tabs[index].pending_deletes.clear();
        self.tabs[index].pending_inserts.clear();
        self.tabs[index].pending_history.clear();
        self.tabs[index].held_edits = None;
        self.tabs[index].restore_held = false;
        self.push_toast("Discarded uncommitted edits.");
    }

    fn can_undo_pending(&self) -> bool {
        self.active_table_index()
            .map(|index| self.tabs[index].pending_history.can_undo())
            .unwrap_or(false)
    }

    fn can_redo_pending(&self) -> bool {
        self.active_table_index()
            .map(|index| self.tabs[index].pending_history.can_redo())
            .unwrap_or(false)
    }

    fn apply_deferred_history(&mut self) {
        let redo = self.defer_redo;
        let undo = self.defer_undo;
        let space = self.defer_space;
        self.defer_redo = false;
        self.defer_undo = false;
        self.defer_space = false;
        if redo {
            self.redo_pending_edits();
            self.ctx.request_repaint();
        } else if undo {
            self.undo_pending_edits();
            self.ctx.request_repaint();
        }
        // The grid click in this frame has already written `encoding_focus`.
        // A popup opened by that same click keeps the key.
        if space && !egui::Popup::is_any_open(&self.ctx) && !self.toggle_focused_bool() {
            self.apply_menu(menu::MenuAction::ToggleRight);
        }
    }

    fn undo_pending_edits(&mut self) {
        // Drop an in-progress cell editor without staging it; TextEdit undo
        // already owns Cmd/Ctrl+Z while a field has focus.
        self.grid_edit = None;
        self.field_editor = None;
        let Some(index) = self.active_table_index() else {
            self.push_toast("Nothing to undo.");
            return;
        };
        let tab = &mut self.tabs[index];
        let mut rows = pending_history::capture_rows(&tab.pending_deletes, &tab.pending_inserts);
        if !tab.pending_history.undo(&mut tab.pending, &mut rows) {
            self.push_toast("Nothing to undo.");
            return;
        }
        pending_history::apply_rows(&mut tab.pending_deletes, &mut tab.pending_inserts, rows);
        self.status = "Undid pending edit.".into();
    }

    fn redo_pending_edits(&mut self) {
        self.grid_edit = None;
        let Some(index) = self.active_table_index() else {
            self.push_toast("Nothing to redo.");
            return;
        };
        let tab = &mut self.tabs[index];
        let mut rows = pending_history::capture_rows(&tab.pending_deletes, &tab.pending_inserts);
        if !tab.pending_history.redo(&mut tab.pending, &mut rows) {
            self.push_toast("Nothing to redo.");
            return;
        }
        pending_history::apply_rows(&mut tab.pending_deletes, &mut tab.pending_inserts, rows);
        self.status = "Redid pending edit.".into();
    }

    fn flush_grid_edit(&mut self) {
        let Some(edit) = self.grid_edit.take() else {
            return;
        };
        if edit.text.is_empty() {
            if let Some(tab) = self.tabs.iter().find(|t| t.id == edit.tab_id) {
                let base = tab.result.as_ref().map(|r| r.rows.len()).unwrap_or(0);
                if edit.row >= base {
                    let col_name = tab
                        .result
                        .as_ref()
                        .and_then(|r| r.columns.get(edit.column))
                        .map(|c| c.name.as_str());
                    let already_set = col_name.is_some_and(|name| {
                        tab.pending_inserts
                            .get(edit.row - base)
                            .is_some_and(|m| m.contains_key(name))
                    });
                    if !already_set {
                        return;
                    }
                }
            }
        }
        self.write_cell(
            edit.tab_id,
            edit.row,
            edit.column,
            table_sql::PendingValue::Text(edit.text),
        );
    }

    fn note_pane_edit(
        &mut self,
        tab_id: u64,
        rows: &[usize],
        column: &str,
        value: &table_sql::PendingValue,
    ) {
        let column_index = {
            let Some(edit) = self.grid_edit.as_ref() else {
                return;
            };
            if edit.tab_id != tab_id || !rows.contains(&edit.row) {
                return;
            }
            edit.column
        };
        let same_column = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.result.as_ref())
            .and_then(|set| set.columns.get(column_index))
            .is_some_and(|info| info.name == column);
        if !same_column {
            return;
        }
        match value {
            table_sql::PendingValue::Text(text) => {
                if let Some(edit) = self.grid_edit.as_mut() {
                    edit.text = text.clone();
                }
            }
            table_sql::PendingValue::Null
            | table_sql::PendingValue::Default
            | table_sql::PendingValue::Now
            | table_sql::PendingValue::Bool(_) => {
                self.grid_edit = None;
            }
        }
    }

    /// Flip the selected boolean cell between TRUE and FALSE. Returns false when
    /// the focused cell is not a boolean column, so Space can keep toggling the
    /// right sidebar.
    fn toggle_focused_bool(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let Some((tab_id, row, column)) = self.encoding_focus else {
            return false;
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return false;
        };
        if self.tabs[index].mode != TableMode::Data {
            return false;
        }
        let Some(result) = self.tabs[index].result.clone() else {
            return false;
        };
        let Some(info) = result.columns.get(column) else {
            return false;
        };
        let meta = self.tabs[index]
            .column_meta
            .get(&info.name)
            .cloned()
            .unwrap_or_default();
        if !(meta.boolean || crate::value_menu::is_bool_column(&info.type_name)) {
            return false;
        }
        let name = info.name.clone();
        let base = result.rows.len();
        let pending_value = if row >= base {
            self.tabs[index]
                .pending_inserts
                .get(row - base)
                .and_then(|cells| cells.get(&name))
                .cloned()
        } else {
            self.tabs[index]
                .pending
                .get(&row)
                .and_then(|cells| cells.get(&name))
                .cloned()
        };
        let current = if let Some(value) = pending_value {
            match value {
                table_sql::PendingValue::Bool(flag) => flag,
                table_sql::PendingValue::Text(text) => {
                    crate::value_menu::parse_bool_token(&text).unwrap_or(false)
                }
                table_sql::PendingValue::Null
                | table_sql::PendingValue::Default
                | table_sql::PendingValue::Now => false,
            }
        } else if row >= base {
            false
        } else {
            let cell = result
                .rows
                .get(row)
                .and_then(|cells| cells.get(column))
                .cloned()
                .unwrap_or(CellValue::Null);
            crate::value_menu::cell_matches_bool(&cell, true)
        };
        self.write_cell(tab_id, row, column, table_sql::PendingValue::Bool(!current));
        true
    }

    fn write_cell(
        &mut self,
        tab_id: u64,
        row: usize,
        column: usize,
        value: table_sql::PendingValue,
    ) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        let name = self.tabs[index]
            .result
            .as_ref()
            .and_then(|set| set.columns.get(column).map(|column| column.name.clone()));
        let Some(name) = name else {
            return;
        };
        let selected = self.selected_rows.get(&tab_id).cloned().unwrap_or_default();
        let targets = if selected.contains(&row) {
            selected
        } else {
            vec![row]
        };
        self.write_rows(index, &targets, &name, value);
    }

    fn write_rows(
        &mut self,
        index: usize,
        rows: &[usize],
        column: &str,
        value: table_sql::PendingValue,
    ) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(result) = self.tabs[index].result.clone() else {
            return;
        };
        let Some(col) = result.columns.iter().position(|item| item.name == column) else {
            return;
        };
        let base = result.rows.len();
        let rows_before = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        let pending_before = self.tabs[index].pending.clone();
        let base_rows: Vec<usize> = rows.iter().copied().filter(|row| *row < base).collect();
        let before = pending_history::snapshot_cells(&self.tabs[index].pending, &base_rows, column);
        for &row in rows {
            if row >= base {
                let insert_at = row - base;
                let Some(map) = self.tabs[index].pending_inserts.get_mut(insert_at) else {
                    continue;
                };
                apply_insert_cell(map, column, &value);
                continue;
            }
            let original = result
                .rows
                .get(row)
                .and_then(|cells| cells.get(col))
                .cloned()
                .unwrap_or(CellValue::Null);
            let type_name = result
                .columns
                .get(col)
                .map(|info| info.type_name.as_str())
                .unwrap_or("");
            let boolean = self.tabs[index]
                .column_meta
                .get(column)
                .is_some_and(|meta| meta.boolean)
                || crate::value_menu::is_bool_column(type_name);
            let same = match (&original, &value) {
                (CellValue::Null, table_sql::PendingValue::Null) => true,
                (CellValue::Text(text), table_sql::PendingValue::Text(next)) => text == next,
                (cell, table_sql::PendingValue::Bool(flag)) if boolean => {
                    crate::value_menu::cell_matches_bool(cell, *flag)
                }
                _ => false,
            };
            let pending = &mut self.tabs[index].pending;
            if same {
                if let Some(cells) = pending.get_mut(&row) {
                    cells.remove(column);
                    if cells.is_empty() {
                        pending.remove(&row);
                    }
                }
            } else {
                pending
                    .entry(row)
                    .or_default()
                    .insert(column.to_string(), value.clone());
            }
        }
        let mut after =
            pending_history::snapshot_cells(&self.tabs[index].pending, &base_rows, column);
        let rows_after = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        let mut before = before;
        // A staged edit must be undoable even when the per-column snapshot
        // compared equal. Record the real pending-map diff in that case.
        if before == after
            && rows_before == rows_after
            && pending_before != self.tabs[index].pending
        {
            let (full_before, full_after) =
                pending_history::map_diff(&pending_before, &self.tabs[index].pending);
            before = full_before;
            after = full_after;
        }
        self.tabs[index]
            .pending_history
            .push(pending_history::PendingEdit {
                before,
                after,
                rows_before,
                rows_after,
            });
    }

    fn stage_insert_row(&mut self) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(index) = self.active_table_index() else {
            self.push_toast("Open a table before adding a row.");
            return;
        };
        let mode = self.tabs[index].mode;
        let sql = self.tabs[index]
            .connection_id
            .and_then(|id| self.store.get(id))
            .is_some_and(|config| config.engine.is_sql());
        if mode != TableMode::Data || !sql {
            match mode {
                TableMode::Data => {
                    self.push_toast("Adding rows is not available for this engine.");
                }
                TableMode::Structure => {
                    self.open_schema_edit(edit_actions::SchemaKind::AddColumn);
                }
                TableMode::Index => self.open_schema_edit(edit_actions::SchemaKind::AddIndex),
                TableMode::Relation => {
                    if let Some(conn_id) = self.tabs[index].connection_id {
                        let engine = self.store.get(conn_id).map(|c| c.engine).unwrap_or(tablex_core::EngineKind::Postgres);
                        let schema = self.tabs[index].schema.clone();
                        let table = self.tabs[index].table.clone();
                        let sql = table_sql::add_foreign_key_template(engine, &schema, &table);
                        self.open_query(conn_id, "Add Foreign Key", &sql);
                    }
                }
            }
            return;
        }
        let fallback = if !self.tabs[index].structure_columns.is_empty() {
            Some(self.tabs[index].structure_columns.clone())
        } else if !self.tabs[index].known_columns.is_empty() {
            Some(
                self.tabs[index]
                    .known_columns
                    .iter()
                    .map(|name| tablex_core::ColumnInfo {
                        name: name.clone(),
                        type_name: "text".into(),
                    })
                    .collect(),
            )
        } else if !self.tabs[index].column_meta.is_empty() {
            let mut cols: Vec<String> = self.tabs[index].column_meta.keys().cloned().collect();
            cols.sort();
            Some(
                cols.into_iter()
                    .map(|name| tablex_core::ColumnInfo {
                        name,
                        type_name: "text".into(),
                    })
                    .collect(),
            )
        } else {
            None
        };

        if self.tabs[index].result.is_none() {
            if let Some(cols) = fallback.clone() {
                self.tabs[index].result = Some(tablex_core::ResultSet {
                    columns: cols,
                    rows: Vec::new(),
                    truncated: false,
                });
            } else {
                self.push_toast("Wait for the table to load.");
                return;
            }
        }
        if let Some(cols) = fallback {
            if let Some(set) = self.tabs[index].result.as_mut() {
                if set.columns.is_empty() {
                    set.columns = cols;
                }
            }
        }
        let rows_before = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        self.tabs[index].pending_inserts.push(HashMap::new());
        let rows_after = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        self.tabs[index]
            .pending_history
            .push(pending_history::PendingEdit {
                before: Vec::new(),
                after: Vec::new(),
                rows_before,
                rows_after,
            });
        let base = self.tabs[index]
            .result
            .as_ref()
            .map(|set| set.rows.len())
            .unwrap_or(0);
        let row = base + self.tabs[index].pending_inserts.len() - 1;
        let tab_id = self.tabs[index].id;
        self.selected_rows.insert(tab_id, vec![row]);
        self.selection_anchor.insert(tab_id, row);
        self.encoding_focus = Some((tab_id, row, 0));
        self.grid_edit = Some(crate::grid::GridEdit {
            tab_id,
            row,
            column: 0,
            text: String::new(),
            focus: true,
        });
        self.status = "Row staged. Commit to insert it.".into();
    }

    fn stage_delete_selected(&mut self) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(index) = self.active_table_index() else {
            return;
        };
        if self.tabs[index].mode != TableMode::Data {
            return;
        }
        let sql = self.tabs[index]
            .connection_id
            .and_then(|id| self.store.get(id))
            .is_some_and(|config| config.engine.is_sql());
        if !sql {
            return;
        }
        let tab_id = self.tabs[index].id;
        let selected = self.selected_rows.get(&tab_id).cloned().unwrap_or_default();
        if selected.is_empty() {
            return;
        }
        let base = self.tabs[index]
            .result
            .as_ref()
            .map(|set| set.rows.len())
            .unwrap_or(0);
        let rows_before = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        let mut drop_inserts = Vec::new();
        for row in &selected {
            if *row >= base {
                drop_inserts.push(*row - base);
            } else {
                self.tabs[index].pending_deletes.insert(*row);
            }
        }
        drop_inserts.sort_unstable();
        drop_inserts.dedup();
        for offset in drop_inserts.into_iter().rev() {
            if offset < self.tabs[index].pending_inserts.len() {
                self.tabs[index].pending_inserts.remove(offset);
            }
        }
        let rows_after = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        self.tabs[index]
            .pending_history
            .push(pending_history::PendingEdit {
                before: Vec::new(),
                after: Vec::new(),
                rows_before,
                rows_after,
            });
        let kept: Vec<usize> = selected.into_iter().filter(|row| *row < base).collect();
        if kept.is_empty() {
            self.selected_rows.remove(&tab_id);
            self.selection_anchor.remove(&tab_id);
        } else {
            self.selection_anchor.insert(tab_id, kept[0]);
            self.selected_rows.insert(tab_id, kept);
        }
        self.status = "Delete staged. Commit to run it.".into();
    }

    fn persist_chrome(&mut self) {
        self.store
            .set_chrome(self.show_sidebar, self.show_inspector, self.show_log);
        if let Err(err) = self.store.save() {
            self.status = format!("Could not save layout: {err}");
        }
    }

    fn command_backspace(&mut self) {
        let text_focused = self.ctx.egui_wants_keyboard_input();
        let is_structure = self.active_table_index().is_some_and(|index| {
            self.tabs[index].kind == TabKind::Table && self.tabs[index].mode == TableMode::Structure
        });
        let is_index = self.active_table_index().is_some_and(|index| {
            self.tabs[index].kind == TabKind::Table && self.tabs[index].mode == TableMode::Index
        });
        if !text_focused && (is_structure || is_index) {
            let item_name = self.selected_structure_name();
            if !item_name.is_empty() {
                let kind = if is_structure {
                    edit_actions::SchemaKind::DropColumn
                } else {
                    edit_actions::SchemaKind::DropIndex
                };
                self.open_schema_edit(kind);
                return;
            }
        }
        let table_data = self.active_table_index().is_some_and(|index| {
            self.tabs[index].kind == TabKind::Table && self.tabs[index].mode == TableMode::Data
        });
        let rows_selected = self.active_table_index().is_some_and(|index| {
            let id = self.tabs[index].id;
            self.selected_rows
                .get(&id)
                .is_some_and(|rows| !rows.is_empty())
        });
        match crate::edit_keys::route_command_backspace(text_focused, table_data, rows_selected) {
            crate::edit_keys::CommandBackspace::DeleteToLineStart => {
                crate::edit_keys::arm(&self.ctx);
            }
            crate::edit_keys::CommandBackspace::StageDeleteRows => self.stage_delete_selected(),
            crate::edit_keys::CommandBackspace::Ignore => {}
        }
    }

    fn set_theme(&mut self, theme: ThemePreference) {
        self.store.set_theme(theme);
        theme::apply(&self.ctx, theme);
        if let Err(err) = self.store.save() {
            self.status = format!("Could not save theme: {err}");
        }
    }

    pub(super) fn is_text_focused(&self) -> bool {
        self.ctx.memory(|mem| mem.focused().is_some())
            || self.ctx.text_edit_focused()
            || self.ctx.egui_wants_keyboard_input()
    }

    pub(super) fn is_modal_open(&self) -> bool {
        self.show_form
            || self.confirm_delete.is_some()
            || self.settings_open
            || self.save_as_open
            || self.export_dialog.is_some()
            || self.path_prompt.is_some()
            || self.schema_edit.is_some()
            || self.table_designer.is_some()
            || self.confirm_query.is_some()
            || self.field_editor.is_some()
            || self.users.is_some()
            || self.open_anything.is_some()
            || self.encoding_open
            || self.rename_dialog.is_some()
            || self.clone_dialog.is_some()
            || self.destructive.is_some()
            || self.overview.is_some()
            || self.workspace_prompt
            || self.toolbar_custom_open
            || self.show_shortcuts
            || self.notice_dialog.is_some()
            || self.snippet_prompt.is_some()
    }
}

impl eframe::App for TableXApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.ctx = ui.ctx().clone();
        self.sample_frame_time();
        self.poll();
        self.finish_pending_restore();
        self.e2e_tick();
        self.handle_file_drops(ui.ctx());
        if self.busy() {
            self.request_tick();
        }
        self.ctx.set_zoom_factor(self.ui_zoom);
        self.pasted_this_frame = false;
        // A modal owns Escape and Enter before the sidebar, a leftover context
        // menu, or a text field can spend the key.
        self.dismiss_blocked_context_menus();
        let modal_enter = self.take_modal_keys();
        self.handle_menu_shortcuts();
        self.cut_from_platform();
        self.copy_from_platform();
        self.paste_from_platform();
        self.sync_selection();
        self.show_menu_bar(ui);
        self.show_fullscreen_reveal_spacer(ui);
        match self.screen {
            Screen::Welcome => self.show_welcome(ui),
            Screen::Workspace => self.show_workspace(ui),
            Screen::Import => self.show_import(ui),
        }
        self.paint_drop_overlay(ui);
        self.overlays();
        self.apply_modal_enter(modal_enter);
        self.dismiss_blocked_context_menus();
        self.apply_deferred_history();
        self.paint_toast();
        self.paint_frame_time(ui);
        self.position_macos_traffic_lights(frame);
    }
}

impl TableXApp {
    /// macOS full screen: the host measures how far the menu bar covers the
    /// window (`tablex.fullscreen_top_inset`). That is only the menu, not the
    /// traffic-light strip — the lights are drawn inside the toolbar row.
    /// Zero means the menu is hidden. Reserving nothing is what keeps a Space
    /// swipe from leaving a black strip.
    fn show_fullscreen_reveal_spacer(&self, ui: &mut egui::Ui) {
        let id = egui::Id::unique("tablex.fullscreen_top_inset");
        let inset: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.0);
        if inset <= 0.5 {
            return;
        }
        let pal = crate::theme::palette(ui.visuals().dark_mode);
        egui::Panel::top("fullscreen-reveal-spacer")
            .resizable(false)
            .exact_size(inset)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(pal.chrome))
            .show(ui, |_| {});
    }

    /// Keep traffic lights vertically centered in the unified toolbar row.
    /// AppKit resets their position on layout passes, so this runs every frame.
    #[cfg(target_os = "macos")]
    fn position_macos_traffic_lights(&self, frame: &mut eframe::Frame) {
        if self.screen != Screen::Workspace && self.screen != Screen::Welcome {
            return;
        }
        let fullscreen = self
            .ctx
            .input(|input| input.viewport().fullscreen.unwrap_or(false));
        // Full screen positions the buttons itself (eframe leaves them in the
        // system title-bar window). The defer flag is set while those buttons
        // are still parented to our theme frame, which eframe would otherwise
        // resize down to the title-bar height.
        if fullscreen {
            return;
        }
        let defer_lights: bool = self
            .ctx
            .data(|data| data.get_temp(egui::Id::unique("tablex.traffic_lights_defer")))
            .unwrap_or(false);
        if defer_lights {
            return;
        }
        frame.set_traffic_lights_position(
            &self.ctx,
            egui::Rangef::new(0.0, crate::theme::toolbar_height()),
            crate::theme::TOOLBAR_TRAFFIC_LEFT,
        );
    }

    #[cfg(not(target_os = "macos"))]
    fn position_macos_traffic_lights(&self, _frame: &mut eframe::Frame) {}
}

/// Statement that contains the caret, or the nearest one when the caret sits in a gap.
fn first_count(result: &Option<ResultSet>) -> Option<u64> {
    let cell = result.as_ref()?.rows.first()?.first()?;
    match cell {
        CellValue::Text(text) => text.trim().replace(',', "").parse().ok(),
        CellValue::Null => None,
    }
}

fn apply_table_meta(meta: &mut TableMeta, result: &Option<ResultSet>) {
    let Some(set) = result.as_ref() else {
        return;
    };
    let Some(row) = set.rows.first() else {
        return;
    };
    for (column, cell) in set.columns.iter().zip(row.iter()) {
        let text = match cell {
            CellValue::Text(text) => text.trim().to_string(),
            CellValue::Null => String::new(),
        };
        let size = if text.is_empty() {
            None
        } else {
            text.replace(',', "").parse::<u64>().ok()
        };
        match column.name.to_ascii_lowercase().as_str() {
            "data_size" => meta.data_size = size,
            "index_size" => meta.index_size = size,
            "total_size" => meta.total_size = size,
            "comment" => meta.comment = text,
            _ => {}
        }
    }
}

fn pk_names(result: &Option<ResultSet>) -> Vec<String> {
    let Some(set) = result else {
        return Vec::new();
    };
    set.rows
        .iter()
        .filter_map(|row| match row.first() {
            Some(CellValue::Text(text)) if !text.trim().is_empty() => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn fill_sqlite_file_size(path: Option<&str>, meta: &mut TableMeta) {
    let Some(path) = path.filter(|path| !path.is_empty()) else {
        return;
    };
    let Ok(info) = std::fs::metadata(path) else {
        return;
    };
    let bytes = info.len();
    if meta.data_size.is_none() {
        meta.data_size = Some(bytes);
    }
    if meta.index_size.is_none() {
        meta.index_size = Some(0);
    }
    if meta.total_size.is_none() {
        meta.total_size = Some(bytes);
    }
}

fn tab_has_staged_edits(tab: &Tab) -> bool {
    !tab.pending.is_empty()
        || !tab.pending_deletes.is_empty()
        || !tab.pending_inserts.is_empty()
        || tab.held_edits.is_some()
}

fn apply_insert_cell(
    map: &mut HashMap<String, table_sql::PendingValue>,
    column: &str,
    value: &table_sql::PendingValue,
) {
    match value {
        table_sql::PendingValue::Null => {
            map.insert(column.to_string(), table_sql::PendingValue::Null);
        }
        other => {
            map.insert(column.to_string(), other.clone());
        }
    }
}

fn sql_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn redis_result_body(result: &ResultSet, pair_rows: bool) -> String {
    let cell_text = |cell: &CellValue| -> String {
        match cell {
            CellValue::Text(text) => text.clone(),
            CellValue::Null => String::new(),
        }
    };
    if result.columns.len() >= 2 {
        return result
            .rows
            .iter()
            .map(|row| {
                let left = row.first().map(cell_text).unwrap_or_default();
                let right = row.get(1).map(cell_text).unwrap_or_default();
                format!("{left}\t{right}")
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    let values: Vec<String> = result
        .rows
        .iter()
        .map(|row| row.first().map(cell_text).unwrap_or_default())
        .collect();
    if pair_rows {
        let mut lines = Vec::new();
        let mut index = 0;
        while index < values.len() {
            let left = &values[index];
            let right = values.get(index + 1).map(String::as_str).unwrap_or("");
            lines.push(format!("{left}\t{right}"));
            index += 2;
        }
        lines.join("\n")
    } else {
        values.join("\n")
    }
}

/// Engine-specific size and comment query. Identifiers and literals are quoted.
fn table_meta_sql(engine: EngineKind, schema: &str, table: &str) -> Option<String> {
    match engine {
        EngineKind::Sqlite => {
            let name = sql_literal(table);
            Some(format!(
                "SELECT \
                 (SELECT SUM(pgsize) FROM dbstat WHERE name = {name}) AS data_size, \
                 (SELECT SUM(pgsize) FROM dbstat WHERE name IN \
                    (SELECT name FROM sqlite_master WHERE tbl_name = {name} AND type = 'index')) AS index_size, \
                 (SELECT SUM(pgsize) FROM dbstat WHERE name = {name} OR name IN \
                    (SELECT name FROM sqlite_master WHERE tbl_name = {name} AND type = 'index')) AS total_size, \
                 '' AS comment"
            ))
        }
        EngineKind::Postgres => {
            let qualified = qualified_name(engine, schema, table).ok()?;
            let lit = sql_literal(&qualified);
            Some(format!(
                "SELECT pg_relation_size({lit}::regclass) AS data_size, \
                 pg_indexes_size({lit}::regclass) AS index_size, \
                 pg_total_relation_size({lit}::regclass) AS total_size, \
                 obj_description({lit}::regclass) AS comment"
            ))
        }
        EngineKind::Mysql => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            let table_lit = sql_literal(table);
            Some(format!(
                "SELECT DATA_LENGTH AS data_size, INDEX_LENGTH AS index_size, \
                 DATA_LENGTH + IFNULL(INDEX_LENGTH, 0) AS total_size, TABLE_COMMENT AS comment \
                 FROM information_schema.TABLES \
                 WHERE TABLE_SCHEMA = {schema_lit} AND TABLE_NAME = {table_lit}"
            ))
        }
        EngineKind::SqlServer => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            let table_lit = sql_literal(table);
            Some(format!(
                "SELECT SUM(CASE WHEN i.index_id < 2 THEN p.rows ELSE 0 END) * 0 AS data_size, \
                 0 AS index_size, 0 AS total_size, \
                 CAST(ep.value AS nvarchar(4000)) AS comment \
                 FROM sys.tables t \
                 INNER JOIN sys.schemas s ON s.schema_id = t.schema_id \
                 LEFT JOIN sys.indexes i ON i.object_id = t.object_id \
                 LEFT JOIN sys.partitions p ON p.object_id = i.object_id AND p.index_id = i.index_id \
                 LEFT JOIN sys.extended_properties ep \
                   ON ep.major_id = t.object_id AND ep.minor_id = 0 AND ep.name = 'MS_Description' \
                 WHERE s.name = {schema_lit} AND t.name = {table_lit} \
                 GROUP BY ep.value"
            ))
        }
        EngineKind::Redis => None,
    }
}

fn statement_at(sql: &str, cursor: usize) -> String {
    let chars: Vec<char> = sql.chars().collect();
    let mut ranges = Vec::new();
    let mut start = 0usize;
    let mut quoted = false;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            if quoted && index + 1 < chars.len() && chars[index + 1] == '\'' {
                index += 2;
                continue;
            }
            quoted = !quoted;
            index += 1;
            continue;
        }
        if ch == ';' && !quoted {
            if chars[start..index].iter().any(|ch| !ch.is_whitespace()) {
                ranges.push((start, index));
            }
            start = index + 1;
        }
        index += 1;
    }
    if chars[start..].iter().any(|ch| !ch.is_whitespace()) {
        ranges.push((start, chars.len()));
    }
    let Some(pick) = ranges
        .iter()
        .find(|(from, to)| cursor >= *from && cursor <= *to)
        .copied()
        .or_else(|| ranges.iter().rev().find(|(_, to)| cursor > *to).copied())
        .or_else(|| ranges.first().copied())
    else {
        return String::new();
    };
    chars[pick.0..pick.1]
        .iter()
        .collect::<String>()
        .trim()
        .to_string()
}

fn cursor_status(sql: &str, cursor: usize) -> (usize, usize, usize) {
    let total = sql.chars().count();
    let cursor = cursor.min(total);
    let mut line = 1usize;
    let mut column = 1usize;
    for (seen, ch) in sql.chars().enumerate() {
        if seen >= cursor {
            break;
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column, cursor)
}

fn beautify_sql(sql: &str) -> String {
    let tokens = sql_tokens(sql);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut select_list = false;
    let mut indent_body = false;
    let mut depth = 0i32;

    let push_line = |lines: &mut Vec<String>, line: &mut String| {
        let trimmed = line.trim_end();
        if !trimmed.trim().is_empty() {
            lines.push(trimmed.to_string());
        }
        line.clear();
    };

    for token in tokens {
        match token {
            SqlToken::Space => {}
            SqlToken::Comment(text) | SqlToken::String(text) => {
                if line.is_empty() && indent_body {
                    line.push_str("    ");
                } else if needs_space(&line) {
                    line.push(' ');
                }
                line.push_str(&text);
            }
            SqlToken::Word(word) => {
                let upper = word.to_ascii_uppercase();
                let previous = last_word(&line);
                let join_tail = upper == "JOIN"
                    && matches!(
                        previous.as_deref(),
                        Some("LEFT" | "RIGHT" | "INNER" | "FULL" | "CROSS")
                    );
                let by_tail =
                    upper == "BY" && matches!(previous.as_deref(), Some("GROUP" | "ORDER"));
                let stacked = matches!(upper.as_str(), "SELECT" | "FROM" | "WHERE" | "HAVING")
                    && depth == 0
                    && !join_tail;
                let clause = matches!(
                    upper.as_str(),
                    "GROUP"
                        | "ORDER"
                        | "LIMIT"
                        | "OFFSET"
                        | "UNION"
                        | "JOIN"
                        | "VALUES"
                        | "SET"
                        | "UPDATE"
                        | "INSERT"
                        | "DELETE"
                ) && depth == 0
                    && !join_tail
                    && !by_tail;
                let logic =
                    matches!(upper.as_str(), "AND" | "OR") && depth == 0 && !line.trim().is_empty();
                if stacked || clause {
                    push_line(&mut lines, &mut line);
                    select_list = upper == "SELECT";
                    indent_body = stacked;
                    line.push_str(&upper);
                    if stacked {
                        push_line(&mut lines, &mut line);
                    }
                } else if logic {
                    push_line(&mut lines, &mut line);
                    line.push_str("    ");
                    line.push_str(&upper);
                } else {
                    if line.is_empty() && indent_body {
                        line.push_str("    ");
                    } else if needs_space(&line) {
                        line.push(' ');
                    }
                    if is_sql_keyword(&upper) {
                        line.push_str(&upper);
                    } else {
                        line.push_str(&word);
                    }
                }
            }
            SqlToken::Punct(ch) => {
                if ch == '(' {
                    depth += 1;
                    line.push('(');
                } else if ch == ')' {
                    depth = depth.saturating_sub(1);
                    line.push(')');
                } else if ch == ',' && select_list && depth == 0 {
                    line.push(',');
                    push_line(&mut lines, &mut line);
                } else if ch == ',' {
                    line.push(',');
                    line.push(' ');
                } else if ch == ';' {
                    line.push(';');
                } else if ch == '.' {
                    line.push('.');
                } else {
                    if needs_space(&line) {
                        line.push(' ');
                    }
                    line.push(ch);
                }
            }
        }
    }
    push_line(&mut lines, &mut line);
    let mut cleaned = lines.join("\n");
    if sql.trim_end().ends_with(';') && !cleaned.trim_end().ends_with(';') {
        cleaned.push(';');
    }
    cleaned
}

enum SqlToken {
    Word(String),
    String(String),
    Comment(String),
    Punct(char),
    Space,
}

fn sql_tokens(sql: &str) -> Vec<SqlToken> {
    let chars: Vec<char> = sql.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() {
            tokens.push(SqlToken::Space);
            index += 1;
            continue;
        }
        if ch == '-' && index + 1 < chars.len() && chars[index + 1] == '-' {
            let start = index;
            index += 2;
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            tokens.push(SqlToken::Comment(chars[start..index].iter().collect()));
            continue;
        }
        // Quotes and brackets are one token. Spaces and keyword case must not
        // leak into `"notnull"`, `` `table` ``, or `[from]`.
        if ch == '\'' || ch == '"' || ch == '`' || ch == '[' {
            let start = index;
            let closer = if ch == '[' { ']' } else { ch };
            index += 1;
            while index < chars.len() {
                if chars[index] == closer {
                    if index + 1 < chars.len() && chars[index + 1] == closer {
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                index += 1;
            }
            tokens.push(SqlToken::String(chars[start..index].iter().collect()));
            continue;
        }
        // Multi-character operators stay one token (`||`, `<=`, `->`, …).
        if matches!(ch, '|' | '<' | '>' | '!' | ':' | '-') {
            let next = chars.get(index + 1).copied();
            let glue = match (ch, next) {
                ('|', Some('|'))
                | ('<', Some('=' | '>'))
                | ('>', Some('='))
                | ('!', Some('='))
                | (':', Some(':'))
                | ('-', Some('>')) => true,
                _ => false,
            };
            if glue {
                let mut end = index + 2;
                if ch == '-' && chars.get(end) == Some(&'>') {
                    end += 1;
                }
                let op: String = chars[index..end].iter().collect();
                tokens.push(SqlToken::Word(op));
                index = end;
                continue;
            }
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = index;
            index += 1;
            while index < chars.len()
                && (chars[index].is_ascii_alphanumeric() || chars[index] == '_')
            {
                index += 1;
            }
            tokens.push(SqlToken::Word(chars[start..index].iter().collect()));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = index;
            index += 1;
            while index < chars.len() && (chars[index].is_ascii_digit() || chars[index] == '.') {
                index += 1;
            }
            tokens.push(SqlToken::Word(chars[start..index].iter().collect()));
            continue;
        }
        tokens.push(SqlToken::Punct(ch));
        index += 1;
    }
    tokens
}

fn needs_space(out: &str) -> bool {
    !out.is_empty()
        && !out.ends_with('\n')
        && !out.ends_with(' ')
        && !out.ends_with('(')
        && !out.ends_with('.')
}

fn last_word(out: &str) -> Option<String> {
    let line = out.lines().last().unwrap_or("");
    line.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .filter(|part| !part.is_empty())
        .last()
        .map(|word| word.to_ascii_uppercase())
}

fn is_sql_keyword(upper: &str) -> bool {
    matches!(
        upper,
        "SELECT"
            | "FROM"
            | "WHERE"
            | "AND"
            | "OR"
            | "NOT"
            | "IN"
            | "IS"
            | "NULL"
            | "AS"
            | "ON"
            | "JOIN"
            | "LEFT"
            | "RIGHT"
            | "INNER"
            | "FULL"
            | "CROSS"
            | "GROUP"
            | "BY"
            | "ORDER"
            | "HAVING"
            | "LIMIT"
            | "OFFSET"
            | "UNION"
            | "ALL"
            | "DISTINCT"
            | "INSERT"
            | "INTO"
            | "VALUES"
            | "UPDATE"
            | "SET"
            | "DELETE"
            | "CREATE"
            | "TABLE"
            | "DROP"
            | "ALTER"
            | "INDEX"
            | "VIEW"
            | "ASC"
            | "DESC"
            | "CASE"
            | "WHEN"
            | "THEN"
            | "ELSE"
            | "END"
            | "LIKE"
            | "BETWEEN"
            | "EXISTS"
            | "WITH"
            | "TRUE"
            | "FALSE"
    )
}

fn relations_log_sql(engine: EngineKind, schema: &str) -> String {
    match engine {
        EngineKind::Sqlite => {
            let master = if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
                "sqlite_master".to_string()
            } else {
                quote_ident(EngineKind::Sqlite, schema)
                    .map(|name| format!("{name}.sqlite_master"))
                    .unwrap_or_else(|_| "sqlite_master".into())
            };
            format!(
                "SELECT name, type AS kind FROM {master} WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name"
            )
        }
        EngineKind::Mysql => {
            let schema = schema.replace('\'', "''");
            format!(
                "SELECT table_name AS name, table_type AS kind FROM information_schema.tables WHERE table_schema = '{schema}' ORDER BY table_name"
            )
        }
        EngineKind::Postgres => {
            let schema = schema.replace('\'', "''");
            format!(
                "SELECT c.relname AS name, CASE c.relkind WHEN 'v' THEN 'view' WHEN 'm' THEN 'view' ELSE 'table' END AS kind FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = '{schema}' AND c.relkind IN ('r', 'p', 'v', 'm', 'f') ORDER BY c.relname"
            )
        }
        EngineKind::SqlServer => {
            let schema = schema.replace('\'', "''");
            format!(
                "SELECT t.name AS name, CASE WHEN t.type = 'V' THEN 'view' ELSE 'table' END AS kind \
                 FROM sys.objects t \
                 INNER JOIN sys.schemas s ON s.schema_id = t.schema_id \
                 WHERE s.name = '{schema}' AND t.type IN ('U', 'V') \
                 ORDER BY t.name"
            )
        }
        EngineKind::Redis => format!("-- Redis keys browser for {schema}"),
    }
}

fn timestamp_now() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = tod / 3600;
    let minute = (tod % 3600) / 60;
    let second = tod % 60;
    let frac = dur.subsec_micros() / 100;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{frac:04}")
}

/// Howard Hinnant's civil_from_days, days since Unix epoch.
fn civil_from_days(unix_days: i64) -> (i32, u32, u32) {
    let z = unix_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year as i32, month as u32, day as u32)
}

fn tokenize_sql_words(sql: &str, engine: Option<EngineKind>) -> (Vec<String>, bool) {
    let allow_hash_comment = matches!(engine, Some(EngineKind::Mysql));
    let allow_backslash_escape = matches!(engine, Some(EngineKind::Mysql));
    let allow_dollar_quote = matches!(engine, None | Some(EngineKind::Postgres));

    let chars: Vec<char> = sql.chars().collect();
    let mut index = 0;
    let mut tokens = Vec::new();
    let mut current_word = String::new();
    let mut has_equals = false;

    while index < chars.len() {
        let ch = chars[index];
        // Line comments: -- (all SQL) or # (MySQL only)
        if (ch == '-' && chars.get(index + 1) == Some(&'-')) || (ch == '#' && allow_hash_comment) {
            if !current_word.is_empty() {
                tokens.push(std::mem::take(&mut current_word).to_ascii_lowercase());
            }
            index += if ch == '#' { 1 } else { 2 };
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        // Block comments: /* ... */ (MySQL executable comments `/*! ... */` are tokenized as SQL!)
        if ch == '/' && chars.get(index + 1) == Some(&'*') {
            if !current_word.is_empty() {
                tokens.push(std::mem::take(&mut current_word).to_ascii_lowercase());
            }
            if chars.get(index + 2) == Some(&'!') {
                index += 3;
                while index < chars.len() && chars[index].is_ascii_digit() {
                    index += 1;
                }
                continue;
            }
            index += 2;
            let mut depth = 1;
            while index < chars.len() && depth > 0 {
                if chars[index] == '/' && chars.get(index + 1) == Some(&'*') {
                    depth += 1;
                    index += 2;
                } else if chars[index] == '*' && chars.get(index + 1) == Some(&'/') {
                    depth -= 1;
                    index += 2;
                } else {
                    index += 1;
                }
            }
            continue;
        }
        // Single quote literal: '...'
        if ch == '\'' {
            let is_pg_escape_str = matches!(engine, None | Some(EngineKind::Postgres))
                && index > 0
                && matches!(chars[index - 1], 'e' | 'E')
                && (index == 1
                    || !(chars[index - 2].is_ascii_alphanumeric() || chars[index - 2] == '_'));
            let backslash_escape = allow_backslash_escape || is_pg_escape_str;
            if !current_word.is_empty() {
                tokens.push(std::mem::take(&mut current_word).to_ascii_lowercase());
            }
            index += 1;
            while index < chars.len() {
                if backslash_escape && chars[index] == '\\' && index + 1 < chars.len() {
                    index += 2;
                    continue;
                }
                if chars[index] == '\'' {
                    if chars.get(index + 1) == Some(&'\'') {
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }
        // Double quote identifier: "..."
        if ch == '"' {
            if !current_word.is_empty() {
                tokens.push(std::mem::take(&mut current_word).to_ascii_lowercase());
            }
            index += 1;
            while index < chars.len() {
                if chars[index] == '"' {
                    if chars.get(index + 1) == Some(&'"') {
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }
        // Backtick identifier: `...`
        if ch == '`' {
            if !current_word.is_empty() {
                tokens.push(std::mem::take(&mut current_word).to_ascii_lowercase());
            }
            index += 1;
            while index < chars.len() {
                if chars[index] == '`' {
                    if chars.get(index + 1) == Some(&'`') {
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }
        // Postgres dollar quoting: $tag$...$tag$ or $$...$$ (never inside an identifier like x$q$)
        if ch == '$' && allow_dollar_quote {
            let prev_is_ident = index > 0
                && (chars[index - 1].is_ascii_alphanumeric()
                    || chars[index - 1] == '_'
                    || chars[index - 1] == '$');
            if !prev_is_ident {
                let mut end = index + 1;
                let valid_start = match chars.get(end) {
                    Some('$') => true,
                    Some(c) if c.is_ascii_alphabetic() || *c == '_' => true,
                    _ => false,
                };
                if valid_start {
                    while end < chars.len()
                        && (chars[end].is_ascii_alphanumeric() || chars[end] == '_')
                    {
                        end += 1;
                    }
                    if end < chars.len() && chars[end] == '$' {
                        let tag: String = chars[index..=end].iter().collect();
                        if !current_word.is_empty() {
                            tokens.push(std::mem::take(&mut current_word).to_ascii_lowercase());
                        }
                        index = end + 1;
                        let tag_chars: Vec<char> = tag.chars().collect();
                        while index + tag_chars.len() <= chars.len() {
                            if chars[index..index + tag_chars.len()] == tag_chars[..] {
                                index += tag_chars.len();
                                break;
                            }
                            index += 1;
                        }
                        continue;
                    }
                }
            }
        }

        if ch == '=' {
            has_equals = true;
        }

        if ch.is_ascii_alphanumeric() || ch == '_' {
            current_word.push(ch);
        } else if !current_word.is_empty() {
            tokens.push(std::mem::take(&mut current_word).to_ascii_lowercase());
        }
        index += 1;
    }

    if !current_word.is_empty() {
        tokens.push(current_word.to_ascii_lowercase());
    }

    (tokens, has_equals)
}

/// SELECT, WITH, EXPLAIN, SHOW, and safe PRAGMA statements are allowed while the lock is on.
#[cfg(test)]
fn statement_is_read_only(sql: &str) -> bool {
    statement_is_read_only_for(sql, None)
}

fn statement_is_read_only_for(sql: &str, engine: Option<EngineKind>) -> bool {
    let (tokens, has_equals) = tokenize_sql_words(sql, engine);
    if tokens.is_empty() {
        return true;
    }
    let head = &tokens[0];
    if engine == Some(EngineKind::Redis) {
        if head == "config" {
            return tokens.get(1).is_some_and(|sub| sub == "get");
        }
        return matches!(
            head.as_str(),
            "get"
                | "mget"
                | "strlen"
                | "getrange"
                | "keys"
                | "hget"
                | "hmget"
                | "hgetall"
                | "hkeys"
                | "hvals"
                | "hlen"
                | "hexists"
                | "lrange"
                | "llen"
                | "lindex"
                | "smembers"
                | "scard"
                | "sismember"
                | "zrange"
                | "zrevrange"
                | "zcard"
                | "zscore"
                | "zrank"
                | "zcount"
                | "xrange"
                | "xrevrange"
                | "xlen"
                | "type"
                | "ttl"
                | "pttl"
                | "exists"
                | "dbsize"
                | "info"
                | "ping"
                | "echo"
                | "time"
                | "scan"
                | "hscan"
                | "sscan"
                | "zscan"
        );
    }
    let allowed_head = matches!(
        head.as_str(),
        "select" | "with" | "explain" | "show" | "pragma" | "describe" | "desc" | "values"
    );
    if !allowed_head {
        return false;
    }

    if head == "pragma" {
        if has_equals {
            return false;
        }
        let Some(pragma_name) = tokens.get(1) else {
            return false;
        };
        let safe_pragma = matches!(
            pragma_name.as_str(),
            "table_info"
                | "table_xinfo"
                | "index_list"
                | "index_info"
                | "index_xinfo"
                | "foreign_key_list"
                | "foreign_key_check"
                | "database_list"
                | "table_list"
                | "collation_list"
                | "compile_options"
                | "pragma_list"
                | "integrity_check"
                | "quick_check"
        );
        if !safe_pragma {
            return false;
        }
    }

    for (i, token) in tokens.iter().enumerate() {
        match token.as_str() {
            "insert" | "update" | "delete" | "drop" | "alter" | "create" | "truncate"
            | "grant" | "revoke" | "into" | "analyze" | "setval" | "nextval" | "get_lock"
            | "release_lock" | "pg_terminate_backend" | "pg_cancel_backend"
            | "pg_advisory_lock" | "pg_reload_conf" | "lo_import" | "lo_export" | "lo_unlink"
            | "copy" | "merge" | "vacuum" | "reindex" | "attach" | "detach" | "exec"
            | "execute" | "call" | "set" | "begin" | "commit" | "rollback" => {
                return false;
            }
            "for" => {
                if let Some(next) = tokens.get(i + 1) {
                    if matches!(next.as_str(), "update" | "share" | "no") {
                        return false;
                    }
                }
            }
            _ => {}
        }
    }

    true
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "sqlite".to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        beautify_sql, cursor_status, statement_at, statement_is_read_only, table_meta_sql,
        timestamp_now,
    };
    use tablex_core::EngineKind;

    #[test]
    fn current_statement_follows_the_caret() {
        let sql = "SELECT 1;\nSELECT 2;";
        assert_eq!(statement_at(sql, 0), "SELECT 1");
        assert_eq!(statement_at(sql, sql.len()), "SELECT 2");
        assert_eq!(
            statement_at("SELECT 'a;b' AS note; SELECT 2", 4),
            "SELECT 'a;b' AS note"
        );
    }

    #[test]
    fn read_only_allows_queries_and_blocks_writes() {
        assert!(statement_is_read_only("SELECT 1"));
        assert!(statement_is_read_only(
            "-- note\nWITH t AS (SELECT 1) SELECT * FROM t"
        ));
        assert!(statement_is_read_only("SELECT * FROM \"delete\""));
        assert!(statement_is_read_only("SELECT * FROM logs WHERE msg = 'delete from orders'"));
        assert!(statement_is_read_only("PRAGMA table_info('orders')"));
        assert!(statement_is_read_only("EXPLAIN SELECT 1"));

        assert!(!statement_is_read_only("UPDATE customers SET city = 'X'"));
        assert!(!statement_is_read_only("  delete from customers"));
        assert!(!statement_is_read_only(
            "WITH d AS (DELETE FROM orders WHERE id<=20 RETURNING 1) SELECT count(*) FROM d"
        ));
        assert!(!statement_is_read_only("EXPLAIN ANALYZE DELETE FROM orders WHERE id<=10"));
        assert!(!statement_is_read_only("SELECT * INTO qa.sneaky FROM orders"));
        assert!(!statement_is_read_only("WITH x AS (SELECT 1) DELETE FROM clients"));
        assert!(!statement_is_read_only("PRAGMA journal_mode=DELETE"));
        assert!(!statement_is_read_only("PRAGMA writable_schema=ON"));
        assert!(!statement_is_read_only("SELECT setval('my_seq', 1)"));
        assert!(!statement_is_read_only("SELECT nextval('my_seq')"));
        assert!(!statement_is_read_only("SELECT get_lock('k', 1)"));
        assert!(!statement_is_read_only("PRAGMA user_version(7)"));
        assert!(!statement_is_read_only("SELECT pg_terminate_backend(1234)"));
        assert!(!statement_is_read_only("SELECT * FROM orders FOR UPDATE"));
        // P0-2 dialect bypass regressions:
        assert!(!statement_is_read_only(
            "SELECT 1 AS x$q$; DELETE FROM orders WHERE id<5; SELECT 1 AS y$q$"
        ));
        assert!(!statement_is_read_only(
            "SELECT 1 # 1; DELETE FROM orders WHERE id<10"
        ));
        assert!(!statement_is_read_only(
            "SELECT 'a\\'; DELETE FROM orders; --'"
        ));
        // MySQL executable comment bypass:
        assert!(!super::statement_is_read_only_for(
            "SELECT 1; /*! DELETE FROM orders */",
            Some(EngineKind::Mysql)
        ));
        // V3-7 false-positive regressions:
        assert!(statement_is_read_only("SELECT replace('abc', 'a', 'b')"));
        assert!(super::statement_is_read_only_for(
            "GET user:1:name",
            Some(EngineKind::Redis)
        ));
        assert!(super::statement_is_read_only_for(
            "KEYS *",
            Some(EngineKind::Redis)
        ));
        assert!(super::statement_is_read_only_for(
            "CONFIG GET save",
            Some(EngineKind::Redis)
        ));
        assert!(!super::statement_is_read_only_for(
            "CONFIG SET save \"\"",
            Some(EngineKind::Redis)
        ));
        assert!(!super::statement_is_read_only_for(
            "SET user:1:name foo",
            Some(EngineKind::Redis)
        ));
    }

    #[test]
    fn cursor_status_counts_lines() {
        assert_eq!(cursor_status("ab\ncd", 0), (1, 1, 0));
        assert_eq!(cursor_status("ab\ncd", 3), (2, 1, 3));
    }

    #[test]
    fn table_meta_sql_is_scoped_to_the_engine() {
        let sqlite = table_meta_sql(EngineKind::Sqlite, "main", "customers").unwrap();
        assert!(sqlite.contains("dbstat"));
        assert!(sqlite.contains("'customers'"));
        assert!(!sqlite.contains("information_schema"));

        let mysql = table_meta_sql(EngineKind::Mysql, "shop", "orders").unwrap();
        assert!(mysql.contains("information_schema.TABLES"));
        assert!(mysql.contains("'shop'"));
        assert!(mysql.contains("'orders'"));

        let postgres = table_meta_sql(EngineKind::Postgres, "public", "orders").unwrap();
        assert!(postgres.contains("pg_total_relation_size"));
        assert!(postgres.contains("\"public\".\"orders\""));
    }

    #[test]
    fn beautify_breaks_clauses_and_keeps_strings() {
        let pretty = beautify_sql("select a,b from t where name = 'from here'");
        assert!(pretty.contains("SELECT\n    a,"));
        assert!(pretty.contains("\n    b\nFROM"));
        assert!(pretty.contains("FROM\n    t\nWHERE"));
        assert!(pretty.contains("WHERE\n    name = 'from here'"));
    }

    #[test]
    fn beautify_keeps_dots_quotes_and_operators() {
        // Same function the statement log and the SQL editor Format command use.
        let sql = r#"SELECT c.name, c."notnull" AS "default", f."table" || f."from" FROM pragma_foreign_key_list(m.name) f WHERE f."from" = c.name"#;
        let pretty = beautify_sql(sql);
        assert!(pretty.contains("c.name"), "{pretty}");
        assert!(pretty.contains(r#"c."notnull""#), "{pretty}");
        assert!(pretty.contains(r#""default""#), "{pretty}");
        assert!(pretty.contains(r#"f."table""#), "{pretty}");
        assert!(pretty.contains(r#"f."from""#), "{pretty}");
        assert!(pretty.contains("m.name"), "{pretty}");
        assert!(pretty.contains("||"), "{pretty}");
        assert!(!pretty.contains("c. name"), "{pretty}");
        assert!(!pretty.contains(" TABLE "), "{pretty}");
        assert!(!pretty.contains("| |"), "{pretty}");
        let ticks = beautify_sql("SELECT a.`table`.b, [from] FROM t");
        assert!(ticks.contains("`table`"), "{ticks}");
        assert!(ticks.contains("[from]"), "{ticks}");
        assert!(!ticks.contains("` table `"), "{ticks}");
    }

    #[test]
    fn toast_stays_up_for_two_and_a_half_seconds() {
        assert!((super::TOAST_SECS - 2.5).abs() < f64::EPSILON);
    }

    #[test]
    fn timestamp_has_four_fraction_digits() {
        let stamp = timestamp_now();
        let fraction = stamp.rsplit('.').next().unwrap();
        assert_eq!(fraction.len(), 4);
        assert!(fraction.chars().all(|ch| ch.is_ascii_digit()));
    }
}
