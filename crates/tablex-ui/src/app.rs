use std::collections::HashMap;
use std::time::Duration;

use eframe::egui::{self, RichText};
use tablex_core::{
    demo_database_path, parse_connection_url, CellValue, ConnectionConfig, ConnectionStore,
    EngineKind, RelationInfo, ResultSet, SslMode, ThemePreference,
};
use tablex_engine::{EngineEvent, EngineHandle};
use uuid::Uuid;

use crate::highlight;
use crate::theme;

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
}

struct FormState {
    id: Uuid,
    name: String,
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
        theme::apply(&cc.egui_ctx, store.theme());
        Self {
            ctx: cc.egui_ctx.clone(),
            store,
            engine: EngineHandle::spawn(),
            selected: None,
            filter: String::new(),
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
        }
    }

    fn request_tick(&self) {
        self.ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn busy(&self) -> bool {
        self.demo_pending.is_some()
            || self.tabs.iter().any(|tab| tab.loading)
            || self.live.values().any(|live| {
                matches!(live.state, LiveState::Connecting)
                    || live.schemas.iter().any(|schema| schema.loading)
            })
    }

    fn is_connected(&self, id: Uuid) -> bool {
        self.live.get(&id).is_some_and(LiveConn::is_connected)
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
                    if open_demo {
                        self.demo_pending = None;
                        self.open_table(connection_id, "main", "customers");
                        self.open_query(connection_id, "Demo query", DEMO_SQL);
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
                            node.relations = Some(relations);
                        }
                    }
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
                    }
                    self.status = message;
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
                let mut form = FormState::from_config(&parsed);
                form.id = id;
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
        let mut config = self
            .store
            .connections()
            .iter()
            .find(|config| config.engine == EngineKind::Sqlite && config.file_path == path_text)
            .cloned()
            .unwrap_or_else(|| ConnectionConfig::sqlite("Demo SQLite", path_text));
        config.create_if_missing = true;
        let id = config.id;
        self.store.upsert(config.clone());
        if let Err(err) = self.store.save() {
            self.status = format!("Could not save the demo connection: {err}");
            return;
        }
        self.selected = Some(id);
        if self.is_connected(id) {
            self.open_table(id, "main", "customers");
            self.open_query(id, "Demo query", DEMO_SQL);
            return;
        }
        self.demo_pending = Some(id);
        self.live.insert(id, LiveConn::connecting());
        self.engine.open_demo(config);
        self.status = format!("Opening demo database at {}", path.display());
        self.request_tick();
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
        });
        self.active_tab = self.tabs.len() - 1;
    }

    fn new_query(&mut self) {
        let connection_id = self.selected.filter(|id| self.is_connected(*id));
        let count = self
            .tabs
            .iter()
            .filter(|tab| tab.kind == TabKind::Query)
            .count()
            + 1;
        let id = self.alloc_tab_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Query,
            title: format!("Query {count}"),
            connection_id,
            sql: "SELECT 1;\n".into(),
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
        });
        self.active_tab = self.tabs.len() - 1;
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
        let sql = self.tabs[index].sql.clone();
        self.tabs[index].request = request;
        self.tabs[index].loading = true;
        self.tabs[index].error = None;
        self.engine
            .execute(request, connection_id, sql, QUERY_ROW_CAP);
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
}

impl eframe::App for TableXApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.ctx = ui.ctx().clone();
        self.poll();
        if self.busy() {
            self.request_tick();
        }
        self.handle_shortcut();

        egui::Panel::top("toolbar")
            .resizable(false)
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status")
            .resizable(false)
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(280.0)
            .min_size(220.0)
            .max_size(480.0)
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default().show(ui, |ui| self.workspace(ui));
        self.overlays();
    }
}

impl TableXApp {
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let current = self.store.theme();
        let mut toggle = false;
        ui.horizontal(|ui| {
            ui.heading("TableX");
            ui.label(RichText::new("native database client").weak());
            ui.separator();
            if ui.button("New connection").clicked() {
                self.begin_new_connection();
            }
            if ui.button("Open demo").clicked() {
                self.open_demo();
            }
            if ui.button("New query").clicked() {
                self.new_query();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(format!("Theme: {}", current.label())).clicked() {
                    toggle = true;
                }
            });
        });
        if toggle {
            self.set_theme(current.toggled());
        }
    }

    fn set_theme(&mut self, theme: ThemePreference) {
        self.store.set_theme(theme);
        theme::apply(&self.ctx, theme);
        if let Err(err) = self.store.save() {
            self.status = format!("Could not save theme: {err}");
        }
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(&self.status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Ctrl/Cmd+Enter runs the active tab").weak());
            });
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("New").clicked() {
                self.begin_new_connection();
            }
            if ui.button("Demo").clicked() {
                self.open_demo();
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filter connections")
                .desired_width(f32::INFINITY),
        );

        let filter = self.filter.to_ascii_lowercase();
        let rows: Vec<(Uuid, String, EngineKind, bool)> = self
            .store
            .connections()
            .iter()
            .filter(|config| {
                filter.is_empty() || config.name.to_ascii_lowercase().contains(&filter)
            })
            .map(|config| {
                let connected = self.is_connected(config.id);
                (config.id, config.name.clone(), config.engine, connected)
            })
            .collect();

        let mut select = None;
        let mut connect_now = false;
        egui::ScrollArea::vertical()
            .id_salt("connection-list")
            .max_height(220.0)
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.label(RichText::new("No saved connections").weak());
                }
                for (id, name, engine, connected) in &rows {
                    let selected = self.selected == Some(*id);
                    let dot = if *connected { "●" } else { "○" };
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(engine.short_label())
                                .color(theme::engine_color(*engine, ui.visuals().dark_mode))
                                .strong(),
                        );
                        let response = ui.selectable_label(selected, format!("{dot} {name}"));
                        if response.clicked() {
                            select = Some(*id);
                        }
                        if response.double_clicked() {
                            select = Some(*id);
                            connect_now = true;
                        }
                    });
                }
            });
        if let Some(id) = select {
            self.selected = Some(id);
        }

        let has_selection = self.selected.is_some();
        let mut connect = connect_now;
        let mut disconnect = false;
        let mut edit = false;
        let mut delete = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(has_selection, egui::Button::new("Connect"))
                .clicked()
            {
                connect = true;
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Disconnect"))
                .clicked()
            {
                disconnect = true;
            }
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(has_selection, egui::Button::new("Edit"))
                .clicked()
            {
                edit = true;
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Delete"))
                .clicked()
            {
                delete = true;
            }
        });
        if connect {
            if let Some(id) = self.selected {
                self.connect_id(id);
            }
        }
        if disconnect {
            if let Some(id) = self.selected {
                self.disconnect_id(id);
            }
        }
        if edit {
            if let Some(id) = self.selected {
                self.edit_connection(id);
            }
        }
        if delete {
            self.confirm_delete = self.selected;
        }

        ui.separator();
        self.schema_tree(ui);
    }

    fn schema_tree(&mut self, ui: &mut egui::Ui) {
        let Some(connection_id) = self.selected else {
            ui.label(RichText::new("Select a connection to browse it.").weak());
            return;
        };
        let Some(live) = self.live.get(&connection_id) else {
            ui.label(RichText::new("Connect to browse schemas and tables.").weak());
            return;
        };
        match &live.state {
            LiveState::Connecting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Connecting…");
                });
                return;
            }
            LiveState::Failed(message) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
                return;
            }
            LiveState::Connected => {}
        }

        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.strong("Schemas");
            if ui.small_button("Refresh").clicked() {
                refresh = true;
            }
        });

        let snapshot = live.schemas.clone();
        let mut load = Vec::new();
        let mut open: Option<(String, String)> = None;
        egui::ScrollArea::vertical()
            .id_salt(("schema-tree", connection_id))
            .show(ui, |ui| {
                if snapshot.is_empty() {
                    ui.label(RichText::new("No schemas").weak());
                }
                for schema in snapshot {
                    egui::CollapsingHeader::new(&schema.name)
                        .id_salt(("schema", connection_id, &schema.name))
                        .show(ui, |ui| {
                            if let Some(error) = &schema.error {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            }
                            match &schema.relations {
                                None => {
                                    if !schema.loading {
                                        load.push(schema.name.clone());
                                    }
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label("Loading…");
                                    });
                                }
                                Some(relations) if relations.is_empty() => {
                                    ui.label(RichText::new("No tables or views").weak());
                                }
                                Some(relations) => {
                                    for relation in relations {
                                        let label =
                                            format!("{}  {}", relation.kind.label(), relation.name);
                                        if ui.selectable_label(false, label).clicked() {
                                            open =
                                                Some((schema.name.clone(), relation.name.clone()));
                                        }
                                    }
                                }
                            }
                        });
                }
            });

        if refresh {
            if let Some(live) = self.live.get_mut(&connection_id) {
                for node in &mut live.schemas {
                    node.relations = None;
                    node.loading = false;
                    node.error = None;
                }
            }
            self.engine.refresh_schemas(connection_id);
            self.request_tick();
        }
        for schema in load {
            self.load_schema(connection_id, &schema);
        }
        if let Some((schema, table)) = open {
            self.open_table(connection_id, &schema, &table);
        }
    }

    fn workspace(&mut self, ui: &mut egui::Ui) {
        if self.tabs.is_empty() {
            self.empty_workspace(ui);
            return;
        }
        self.tab_strip(ui);
        if self.tabs.is_empty() {
            self.empty_workspace(ui);
            return;
        }
        self.active_tab = self.active_tab.min(self.tabs.len() - 1);
        let index = self.active_tab;
        match self.tabs[index].kind {
            TabKind::Query => self.query_tab(ui, index),
            TabKind::Table => self.table_tab(ui, index),
        }
    }

    fn empty_workspace(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(48.0);
            ui.heading("TableX");
            ui.label("PostgreSQL, MySQL / MariaDB, and SQLite in a native window.");
            ui.add_space(12.0);
            if ui.button("New connection").clicked() {
                self.begin_new_connection();
            }
            if ui.button("Open the demo SQLite database").clicked() {
                self.open_demo();
            }
        });
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let mut close = None;
        egui::ScrollArea::horizontal()
            .id_salt("tabs")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for index in 0..self.tabs.len() {
                        let selected = index == self.active_tab;
                        let title = if self.tabs[index].loading {
                            format!("{} …", self.tabs[index].title)
                        } else {
                            self.tabs[index].title.clone()
                        };
                        if ui.selectable_label(selected, title).clicked() {
                            self.active_tab = index;
                        }
                        if ui.small_button("×").clicked() {
                            close = Some(index);
                        }
                    }
                });
            });
        if let Some(index) = close {
            self.tabs.remove(index);
            if self.active_tab > index {
                self.active_tab -= 1;
            }
            if self.active_tab >= self.tabs.len() {
                self.active_tab = self.tabs.len().saturating_sub(1);
            }
        }
    }

    fn query_tab(&mut self, ui: &mut egui::Ui, index: usize) {
        let tab_id = self.tabs[index].id;
        let mut run = false;
        ui.horizontal(|ui| {
            if ui.button("Run").clicked() {
                run = true;
            }
            ui.label(RichText::new("Ctrl/Cmd+Enter").weak());
            if let Some(elapsed) = self.tabs[index].elapsed_ms {
                ui.label(format!("{elapsed} ms"));
            }
            if self.tabs[index].connection_id.is_none() {
                ui.colored_label(ui.visuals().error_fg_color, "No connection");
            }
        });

        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
            highlight::layout(ui, text.as_str())
        };
        egui::ScrollArea::both()
            .id_salt(("editor-scroll", tab_id))
            .max_height(240.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.tabs[index].sql)
                        .id_salt(("sql", tab_id))
                        .code_editor()
                        .desired_rows(8)
                        .desired_width(f32::INFINITY)
                        .layouter(&mut layouter),
                );
            });

        self.tab_body(ui, index);
        if run {
            self.run_query(index);
        }
    }

    fn table_tab(&mut self, ui: &mut egui::Ui, index: usize) {
        let tab_id = self.tabs[index].id;
        let mut reload = false;
        let mut delta = 0i64;
        let current_limit = self.tabs[index].limit;
        let mut picked_limit = current_limit;
        let can_prev = self.tabs[index].offset > 0;
        let can_next = self.tabs[index]
            .result
            .as_ref()
            .is_some_and(|set| set.truncated);
        let page = self.tabs[index].offset / current_limit.max(1) + 1;

        ui.horizontal(|ui| {
            if ui.button("Refresh").clicked() {
                reload = true;
            }
            if ui
                .add_enabled(can_prev, egui::Button::new("Prev"))
                .clicked()
            {
                delta = -1;
            }
            ui.label(format!("page {page}"));
            if ui
                .add_enabled(can_next, egui::Button::new("Next"))
                .clicked()
            {
                delta = 1;
            }
            egui::ComboBox::from_id_salt(("page-size", tab_id))
                .selected_text(format!("{current_limit} rows"))
                .show_ui(ui, |ui| {
                    for size in [50u64, 100, 200, 500] {
                        ui.selectable_value(&mut picked_limit, size, format!("{size} rows"));
                    }
                });
            if let Some(elapsed) = self.tabs[index].elapsed_ms {
                ui.label(format!("{elapsed} ms"));
            }
        });

        self.tab_body(ui, index);

        if picked_limit != current_limit {
            self.tabs[index].limit = picked_limit;
            self.tabs[index].offset = 0;
            self.reload_table(index);
        } else if delta < 0 {
            let limit = self.tabs[index].limit;
            self.tabs[index].offset = self.tabs[index].offset.saturating_sub(limit);
            self.reload_table(index);
        } else if delta > 0 {
            let limit = self.tabs[index].limit;
            self.tabs[index].offset = self.tabs[index].offset.saturating_add(limit);
            self.reload_table(index);
        } else if reload {
            self.reload_table(index);
        }
    }

    fn tab_body(&self, ui: &mut egui::Ui, index: usize) {
        if let Some(error) = &self.tabs[index].error {
            error_banner(ui, error);
        }
        if self.tabs[index].loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Working…");
            });
        }
        let tab_id = self.tabs[index].id;
        show_grid(ui, tab_id, self.tabs[index].result.as_ref());
        if !self.tabs[index].message.is_empty() {
            ui.label(RichText::new(&self.tabs[index].message).weak());
        }
    }

    fn overlays(&mut self) {
        if self.show_form {
            let mut open = true;
            let ctx = self.ctx.clone();
            egui::Window::new("Connection")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(460.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(&ctx, |ui| self.form_contents(ui));
            if !open {
                self.show_form = false;
            }
        }
        if let Some(id) = self.confirm_delete {
            let name = self
                .store
                .get(id)
                .map(|config| config.name.clone())
                .unwrap_or_else(|| "this connection".into());
            let mut open = true;
            let mut confirmed = false;
            let mut cancel = false;
            let ctx = self.ctx.clone();
            egui::Window::new("Delete connection")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 40.0))
                .show(&ctx, |ui| {
                    ui.label(format!(
                        "Delete \"{name}\"? Saved settings for it will be removed."
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            confirmed = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirmed {
                self.delete_connection(id);
            } else if cancel || !open {
                self.confirm_delete = None;
            }
        }
    }

    fn form_contents(&mut self, ui: &mut egui::Ui) {
        ui.label("Import URL");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.form.import_url)
                    .hint_text("postgres://user@localhost/db")
                    .desired_width(320.0),
            );
            if ui.button("Apply").clicked() {
                self.apply_import_url();
            }
        });
        ui.separator();

        labeled(ui, "Name", |ui| {
            ui.text_edit_singleline(&mut self.form.name);
        });

        let previous = self.form.engine;
        labeled(ui, "Engine", |ui| {
            egui::ComboBox::from_id_salt("connection-engine")
                .selected_text(self.form.engine.label())
                .show_ui(ui, |ui| {
                    for engine in EngineKind::all() {
                        ui.selectable_value(&mut self.form.engine, engine, engine.label());
                    }
                });
        });
        if self.form.engine != previous {
            let port = self.form.port.trim().to_string();
            let was_default =
                port.is_empty() || port == "0" || port == previous.default_port().to_string();
            if was_default && self.form.engine != EngineKind::Sqlite {
                self.form.port = self.form.engine.default_port().to_string();
            }
        }

        match self.form.engine {
            EngineKind::Sqlite => {
                labeled(ui, "File", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.form.file_path)
                            .hint_text("/path/to/database.db")
                            .desired_width(f32::INFINITY),
                    );
                });
                ui.checkbox(
                    &mut self.form.create_if_missing,
                    "Create the file if it is missing",
                );
            }
            EngineKind::Postgres | EngineKind::Mysql => {
                labeled(ui, "Host", |ui| {
                    ui.text_edit_singleline(&mut self.form.host);
                });
                labeled(ui, "Port", |ui| {
                    ui.text_edit_singleline(&mut self.form.port);
                });
                labeled(ui, "User", |ui| {
                    ui.text_edit_singleline(&mut self.form.username);
                });
                labeled(ui, "Password", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.form.password).password(true));
                });
                labeled(ui, "Database", |ui| {
                    ui.text_edit_singleline(&mut self.form.database);
                });
                labeled(ui, "SSL", |ui| {
                    egui::ComboBox::from_id_salt("ssl-mode")
                        .selected_text(self.form.ssl_mode.label())
                        .show_ui(ui, |ui| {
                            for mode in [SslMode::Disable, SslMode::Prefer, SslMode::Require] {
                                ui.selectable_value(&mut self.form.ssl_mode, mode, mode.label());
                            }
                        });
                });
                ui.label(
                    RichText::new(
                        "prefer tries TLS and then falls back. verify-ca / verify-full are stored as require.",
                    )
                    .weak()
                    .small(),
                );
            }
        }

        if let Some(error) = &self.form.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                self.save_form(false);
            }
            if ui.button("Save & connect").clicked() {
                self.save_form(true);
            }
            if ui.button("Cancel").clicked() {
                self.show_form = false;
            }
        });
        ui.label(
            RichText::new(format!("Saved to {}", self.store.path().display()))
                .weak()
                .small(),
        );
    }
}

fn labeled(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([88.0, 18.0], egui::Label::new(label));
        add(ui);
    });
}

fn error_banner(ui: &mut egui::Ui, message: &str) {
    let fill = if ui.visuals().dark_mode {
        theme::hex(0x481c1c)
    } else {
        theme::hex(0xfde8e8)
    };
    let color = ui.visuals().error_fg_color;
    egui::Frame::new()
        .fill(fill)
        .inner_margin(8)
        .corner_radius(6)
        .show(ui, |ui| {
            ui.label(RichText::new(message).color(color));
        });
}

fn show_grid(ui: &mut egui::Ui, tab_id: u64, result: Option<&ResultSet>) {
    let Some(result) = result else {
        return;
    };
    if result.columns.is_empty() && result.rows.is_empty() {
        ui.label(RichText::new("No rows").weak());
        return;
    }
    egui::ScrollArea::both()
        .id_salt(("grid-scroll", tab_id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new(("grid", tab_id))
                .striped(true)
                .num_columns(result.columns.len().max(1))
                .min_col_width(96.0)
                .spacing(egui::vec2(12.0, 4.0))
                .show(ui, |ui| {
                    for column in &result.columns {
                        ui.label(RichText::new(&column.name).strong().monospace())
                            .on_hover_text(&column.type_name);
                    }
                    ui.end_row();
                    for row in &result.rows {
                        for cell in row {
                            cell_label(ui, cell);
                        }
                        ui.end_row();
                    }
                });
        });
}

fn cell_label(ui: &mut egui::Ui, cell: &CellValue) {
    match cell {
        CellValue::Null => {
            ui.label(RichText::new("NULL").weak().italics());
        }
        CellValue::Text(text) => {
            let count = text.chars().count();
            let shown: String = if count > 180 {
                text.chars().take(180).collect::<String>() + "…"
            } else {
                text.clone()
            };
            ui.label(RichText::new(shown).monospace())
                .on_hover_text(text);
        }
    }
}
