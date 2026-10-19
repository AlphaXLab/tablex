use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;
use tablex_core::{
    demo_database_path, parse_connection_url, ConnectionConfig, ConnectionStore, EngineKind,
    Environment, RelationInfo, ResultSet, SslMode, ThemePreference,
};
use tablex_engine::{EngineEvent, EngineHandle};
use uuid::Uuid;

use crate::theme;

mod form;
mod import;
mod welcome;
mod workspace;

const QUERY_ROW_CAP: u64 = 500;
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
    console: Vec<ConsoleEntry>,
    highlight_sql: bool,
    editor_ratio: f32,
    selected_rows: HashMap<u64, usize>,
    import: import::ImportState,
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

struct LiveConn {
    state: LiveState,
    schemas: Vec<SchemaNode>,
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
    /// `None` means the query runs without a row cap ("No limit").
    row_limit: Option<u64>,
    /// Statements run from this SQL Query tab. Table tabs leave it empty.
    log: Vec<ConsoleEntry>,
}

struct FormState {
    id: Uuid,
    name: String,
    group: String,
    environment: Environment,
    engine: EngineKind,
    host: String,
    port: String,
    username: String,
    password: String,
    database: String,
    ssl_mode: SslMode,
    file_path: String,
    create_if_missing: bool,
    import_url: String,
    error: Option<String>,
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
            engine: config.engine,
            host: config.host.clone(),
            port: if config.port == 0 {
                String::new()
            } else {
                config.port.to_string()
            },
            username: config.username.clone(),
            password: config.password.clone(),
            database: config.database.clone(),
            ssl_mode: config.ssl_mode,
            file_path: config.file_path.clone(),
            create_if_missing: config.create_if_missing,
            import_url: String::new(),
            error: None,
        }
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
        Self {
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
            show_sidebar: true,
            show_inspector: true,
            collapsed_groups: HashSet::new(),
            show_tables: true,
            show_views: true,
            show_functions: true,
            console: Vec::new(),
            highlight_sql: true,
            editor_ratio: 0.5,
            selected_rows: HashMap::new(),
            import: import::ImportState::default(),
        }
    }

    fn request_tick(&self) {
        self.ctx.request_repaint_after(Duration::from_millis(50));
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
        if let Some(id) = self.selected {
            if self.store.get(id).is_some() {
                return Some(id);
            }
        }
        self.tabs
            .get(self.active_tab)
            .and_then(|tab| tab.connection_id)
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
        self.console.push(ConsoleEntry {
            at: timestamp_now(),
            sql,
            failed,
        });
        if self.console.len() > 400 {
            let extra = self.console.len() - 400;
            self.console.drain(0..extra);
        }
    }

    fn sync_selection(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Some(index) = self.selected_rows.get(&tab.id).copied() else {
            return;
        };
        let len = tab.result.as_ref().map(|set| set.rows.len()).unwrap_or(0);
        if index >= len {
            self.selected_rows.remove(&tab.id);
        }
    }

    fn poll(&mut self) {
        for event in self.engine.drain() {
            match event {
                EngineEvent::Connected {
                    connection_id,
                    schemas,
                    elapsed_ms,
                } => {
                    self.live.insert(
                        connection_id,
                        LiveConn {
                            state: LiveState::Connected,
                            schemas: schemas
                                .into_iter()
                                .map(|schema| SchemaNode::new(schema.name))
                                .collect(),
                        },
                    );
                    self.status = format!("Connected in {elapsed_ms} ms");
                    let open_demo = self.demo_pending == Some(connection_id);
                    self.import.note_connected(elapsed_ms);
                    if open_demo || self.screen != Screen::Import {
                        self.screen = Screen::Workspace;
                    }
                    if open_demo {
                        self.demo_pending = None;
                        self.sidebar_tab = SidebarTab::Items;
                        self.open_query(connection_id, "Demo query", DEMO_SQL);
                        self.open_table(connection_id, "main", "customers");
                    }
                }
                EngineEvent::ConnectFailed {
                    connection_id,
                    message,
                } => {
                    self.live.insert(
                        connection_id,
                        LiveConn {
                            state: LiveState::Failed(message.clone()),
                            schemas: Vec::new(),
                        },
                    );
                    if self.demo_pending == Some(connection_id) {
                        self.demo_pending = None;
                    }
                    self.import.note_connect_failed(&message);
                    self.status = message;
                }
                EngineEvent::Disconnected { connection_id } => {
                    self.live.remove(&connection_id);
                    self.status = "Disconnected".into();
                }
                EngineEvent::Schemas {
                    connection_id,
                    schemas,
                } => {
                    if let Some(live) = self.live.get_mut(&connection_id) {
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
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.request == request_id) {
                        tab.loading = false;
                        tab.error = None;
                        tab.message = outcome.message.clone();
                        tab.result = outcome.result;
                        tab.elapsed_ms = Some(elapsed_ms);
                        self.status = format!("{} · {elapsed_ms} ms", tab.message);
                    }
                }
                EngineEvent::QueryFailed {
                    request_id,
                    message,
                } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.request == request_id) {
                        tab.loading = false;
                        tab.error = Some(message.clone());
                        tab.elapsed_ms = None;
                        if tab.kind == TabKind::Query {
                            tab.log.push(ConsoleEntry {
                                at: timestamp_now(),
                                sql: format!("-- {message}"),
                                failed: true,
                            });
                        }
                    }
                    self.push_log(format!("-- {message}"), true);
                    self.status = message;
                }
                EngineEvent::ImportReady { request_id, sheets } => {
                    self.import_on_ready(request_id, sheets);
                }
                EngineEvent::ImportFinished {
                    request_id,
                    statements,
                    elapsed_ms,
                } => {
                    self.import_on_finished(request_id, statements, elapsed_ms);
                }
                EngineEvent::ImportFailed {
                    request_id,
                    message,
                } => {
                    self.import_on_failed(request_id, message);
                }
            }
        }
    }

    fn handle_shortcut(&mut self) {
        let pressed = self.ctx.input_mut(|input| {
            input.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::Enter,
            ))
        });
        if !pressed || self.tabs.is_empty() {
            return;
        }
        let index = self.active_tab.min(self.tabs.len() - 1);
        match self.tabs[index].kind {
            TabKind::Query => self.run_query(index),
            TabKind::Table => self.reload_table(index),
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
        self.form = FormState::from_config(&config);
        self.show_form = true;
    }

    fn save_form(&mut self, connect: bool) -> bool {
        let config = match self.form_config() {
            Ok(config) => config,
            Err(message) => {
                self.form.error = Some(message);
                return false;
            }
        };
        let id = config.id;
        self.store.upsert(config);
        if let Err(err) = self.store.save() {
            self.form.error = Some(err.to_string());
            return false;
        }
        self.selected = Some(id);
        self.show_form = false;
        self.status = "Connection saved".into();
        if connect {
            self.connect_id(id);
        }
        true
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
        match self.form.engine {
            EngineKind::Sqlite => {
                if self.form.file_path.trim().is_empty() {
                    return Err("SQLite file path is required".into());
                }
                config.file_path = self.form.file_path.trim().to_string();
                config.create_if_missing = self.form.create_if_missing;
                config.port = 0;
            }
            EngineKind::Postgres | EngineKind::Mysql => {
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
            }
        }
        Ok(config)
    }

    fn apply_import_url(&mut self) {
        match parse_connection_url(&self.form.import_url) {
            Ok(parsed) => {
                let id = self.form.id;
                let keep_name =
                    !self.form.name.trim().is_empty() && self.form.name.trim() != "New connection";
                let name = self.form.name.clone();
                let group = self.form.group.clone();
                let environment = self.form.environment;
                let mut form = FormState::from_config(&parsed);
                form.id = id;
                form.group = group;
                form.environment = environment;
                if keep_name {
                    form.name = name;
                }
                self.form = form;
            }
            Err(err) => self.form.error = Some(err.to_string()),
        }
    }

    fn connect_id(&mut self, id: Uuid) {
        let Some(config) = self.store.get(id).cloned() else {
            return;
        };
        self.selected = Some(id);
        self.live.insert(id, LiveConn::connecting());
        self.engine.connect(config);
        self.status = "Connecting…".into();
        self.screen = Screen::Workspace;
        self.request_tick();
    }

    fn disconnect_id(&mut self, id: Uuid) {
        self.engine.disconnect(id);
        self.request_tick();
    }

    fn delete_connection(&mut self, id: Uuid) {
        self.engine.disconnect(id);
        self.live.remove(&id);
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
        let Some(id) = self.selected else {
            self.status = "Select a connection to back up".into();
            return;
        };
        let Some(config) = self.store.get(id).cloned() else {
            return;
        };
        if config.engine != EngineKind::Sqlite {
            self.status =
                "Backup in this version copies a SQLite file. Server dumps are not available yet."
                    .into();
            return;
        }
        let src = Path::new(&config.file_path);
        if !src.is_file() {
            self.status = "SQLite file was not found".into();
            return;
        }
        let dest = format!("{}.bak", config.file_path);
        match std::fs::copy(src, &dest) {
            Ok(bytes) => self.status = format!("Backed up {bytes} bytes to {dest}"),
            Err(err) => self.status = format!("Backup failed: {err}"),
        }
    }

    fn restore_selected(&mut self) {
        let Some(id) = self.selected else {
            self.status = "Select a connection to restore".into();
            return;
        };
        let Some(config) = self.store.get(id).cloned() else {
            return;
        };
        if config.engine != EngineKind::Sqlite {
            self.status =
                "Restore in this version copies a SQLite .bak file back over the database.".into();
            return;
        }
        let bak = format!("{}.bak", config.file_path);
        if !Path::new(&bak).is_file() {
            self.status = format!("No backup file at {bak}");
            return;
        }
        self.disconnect_id(id);
        self.live.remove(&id);
        match std::fs::copy(&bak, &config.file_path) {
            Ok(_) => {
                self.status = format!("Restored from {bak}. Connect again to open it.");
            }
            Err(err) => self.status = format!("Restore failed: {err}"),
        }
    }

    fn open_table(&mut self, connection_id: Uuid, schema: &str, table: &str) {
        if let Some(index) = self.tabs.iter().position(|tab| {
            tab.kind == TabKind::Table
                && tab.connection_id == Some(connection_id)
                && tab.schema == schema
                && tab.table == table
        }) {
            self.active_tab = index;
            self.reload_table(index);
            return;
        }
        let title = if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
            table.to_string()
        } else {
            format!("{schema}.{table}")
        };
        let id = self.alloc_tab_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Table,
            title,
            connection_id: Some(connection_id),
            sql: String::new(),
            schema: schema.to_string(),
            table: table.to_string(),
            limit: 100,
            offset: 0,
            request: 0,
            loading: false,
            error: None,
            result: None,
            message: String::new(),
            elapsed_ms: None,
            cursor: 0,
            row_limit: None,
            log: Vec::new(),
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
            row_limit: None,
            log: Vec::new(),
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
            row_limit: None,
            log: Vec::new(),
        });
        self.active_tab = self.tabs.len() - 1;
        self.screen = Screen::Workspace;
        self.sidebar_tab = SidebarTab::Queries;
        if connection_id.is_none() {
            self.status = "Query tab is not attached to a live connection yet".into();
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
        let request = self.alloc_request();
        let schema = self.tabs[index].schema.clone();
        let table = self.tabs[index].table.clone();
        let limit = self.tabs[index].limit;
        let offset = self.tabs[index].offset;
        self.tabs[index].request = request;
        self.tabs[index].loading = true;
        self.tabs[index].error = None;
        let sql = if schema.is_empty() {
            format!("SELECT * FROM {table} LIMIT {limit} OFFSET {offset};")
        } else {
            format!("SELECT * FROM {schema}.{table} LIMIT {limit} OFFSET {offset};")
        };
        self.push_log(sql, false);
        self.engine
            .fetch_table(request, connection_id, schema, table, limit, offset);
        self.request_tick();
    }

    fn run_query(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.sql.trim().is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        let Some(connection_id) = tab.connection_id else {
            self.tabs[index].error = Some("Connect to a database before running SQL".into());
            return;
        };
        if !self.is_connected(connection_id) {
            self.tabs[index].error = Some("Not connected".into());
            self.tabs[index].loading = false;
            return;
        }
        let request = self.alloc_request();
        let cursor = self.tabs[index].cursor;
        let sql = statement_at(&self.tabs[index].sql, cursor);
        if sql.is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        let max_rows = self.tabs[index].row_limit.unwrap_or(u64::MAX);
        self.tabs[index].request = request;
        self.tabs[index].loading = true;
        self.tabs[index].error = None;
        self.tabs[index].log.push(ConsoleEntry {
            at: timestamp_now(),
            sql: sql.clone(),
            failed: false,
        });
        self.push_log(sql.clone(), false);
        self.engine.execute(request, connection_id, sql, max_rows);
        self.status = "Running query…".into();
        self.request_tick();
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
        self.engine.list_relations(connection_id, schema);
        self.request_tick();
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let id = self.tabs[index].id;
        self.selected_rows.remove(&id);
        self.tabs.remove(index);
        if self.active_tab > index {
            self.active_tab -= 1;
        }
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len().saturating_sub(1);
        }
    }

    fn set_theme(&mut self, theme: ThemePreference) {
        self.store.set_theme(theme);
        theme::apply(&self.ctx, theme);
        if let Err(err) = self.store.save() {
            self.status = format!("Could not save theme: {err}");
        }
    }

    fn active_row(&self) -> Option<Vec<(String, tablex_core::CellValue)>> {
        let tab = self.tabs.get(self.active_tab)?;
        let result = tab.result.as_ref()?;
        let row_index = *self.selected_rows.get(&tab.id)?;
        let row = result.rows.get(row_index)?;
        Some(
            result
                .columns
                .iter()
                .enumerate()
                .map(|(index, column)| {
                    (
                        column.name.clone(),
                        row.get(index)
                            .cloned()
                            .unwrap_or(tablex_core::CellValue::Null),
                    )
                })
                .collect(),
        )
    }
}

impl eframe::App for TableXApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.ctx = ui.ctx().clone();
        self.poll();
        if self.busy() {
            self.request_tick();
        }
        if self.screen == Screen::Workspace {
            self.handle_shortcut();
        }
        self.sync_selection();
        match self.screen {
            Screen::Welcome => self.show_welcome(ui),
            Screen::Workspace => self.show_workspace(ui),
            Screen::Import => self.show_import(ui),
        }
        self.overlays();
    }
}

/// Statement that contains the caret, or the nearest one when the caret sits in a gap.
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
    let mut out = String::new();
    for token in tokens {
        match token {
            SqlToken::Space => {}
            SqlToken::Comment(text) | SqlToken::String(text) => {
                if needs_space(&out) {
                    out.push(' ');
                }
                out.push_str(&text);
            }
            SqlToken::Word(word) => {
                let upper = word.to_ascii_uppercase();
                let join_tail = upper == "JOIN"
                    && matches!(
                        last_word(&out).as_deref(),
                        Some("LEFT" | "RIGHT" | "INNER" | "FULL" | "CROSS")
                    );
                let clause = matches!(
                    upper.as_str(),
                    "SELECT"
                        | "FROM"
                        | "WHERE"
                        | "GROUP"
                        | "ORDER"
                        | "HAVING"
                        | "LIMIT"
                        | "OFFSET"
                        | "UNION"
                        | "JOIN"
                        | "VALUES"
                        | "SET"
                        | "UPDATE"
                        | "INSERT"
                        | "DELETE"
                ) && !join_tail;
                if clause && !out.is_empty() {
                    out.push('\n');
                } else if needs_space(&out) {
                    out.push(' ');
                }
                if is_sql_keyword(&upper) {
                    out.push_str(&upper);
                } else {
                    out.push_str(&word);
                }
            }
            SqlToken::Punct(ch) => {
                if ch == ',' {
                    out.push(',');
                    out.push(' ');
                } else if ch == ';' {
                    out.push(';');
                    out.push('\n');
                } else if ch == '(' || ch == ')' || ch == '.' {
                    out.push(ch);
                } else {
                    if needs_space(&out) && ch != ',' {
                        out.push(' ');
                    }
                    out.push(ch);
                }
            }
        }
    }
    let mut cleaned = String::new();
    for line in out.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !cleaned.is_empty() {
            cleaned.push('\n');
        }
        cleaned.push_str(trimmed);
    }
    if sql.trim_end().ends_with(';') && !cleaned.ends_with(';') {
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
        if ch == '\'' {
            let start = index;
            index += 1;
            while index < chars.len() {
                if chars[index] == '\'' {
                    if index + 1 < chars.len() && chars[index + 1] == '\'' {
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
    !out.is_empty() && !out.ends_with('\n') && !out.ends_with(' ') && !out.ends_with('(')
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

fn timestamp_now() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();
    let millis = dur.subsec_millis();
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = tod / 3600;
    let minute = (tod % 3600) / 60;
    let second = tod % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{millis:03}")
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

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "sqlite".to_string())
}

#[cfg(test)]
mod tests {
    use super::{beautify_sql, cursor_status, statement_at};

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
    fn cursor_status_counts_lines() {
        assert_eq!(cursor_status("ab\ncd", 0), (1, 1, 0));
        assert_eq!(cursor_status("ab\ncd", 3), (2, 1, 3));
    }

    #[test]
    fn beautify_breaks_clauses_and_keeps_strings() {
        let pretty = beautify_sql("select a,b from t where name = 'from here'");
        assert!(pretty.contains("SELECT"));
        assert!(pretty.contains("\nFROM"));
        assert!(pretty.contains("\nWHERE"));
        assert!(pretty.contains("'from here'"));
    }
}
