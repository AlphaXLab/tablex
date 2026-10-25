//! Import wizard: source on the left, target on the right, mapping underneath.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind,
};
use tablex_core::{
    script_for, CsvOptions, ImportAction, ImportRunStatus, ImportSourceSpec, ParsedSheet,
    RelationKind, SourceKind, SourceRef, TableMapping,
};
use uuid::Uuid;

use crate::highlight;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::widgets;

use super::TableXApp;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DelimiterChoice {
    Auto,
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl DelimiterChoice {
    fn all() -> [Self; 5] {
        [
            Self::Auto,
            Self::Comma,
            Self::Semicolon,
            Self::Tab,
            Self::Pipe,
        ]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto-detect",
            Self::Comma => "Comma",
            Self::Semicolon => "Semicolon",
            Self::Tab => "Tab",
            Self::Pipe => "Pipe",
        }
    }

    fn byte(self) -> Option<u8> {
        match self {
            Self::Auto => None,
            Self::Comma => Some(b','),
            Self::Semicolon => Some(b';'),
            Self::Tab => Some(b'\t'),
            Self::Pipe => Some(b'|'),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DbMode {
    Tables,
    Query,
}

struct SourceTable {
    schema: String,
    name: String,
    checked: bool,
}

struct UiMapping {
    source_label: String,
    action: ImportAction,
    target_table: String,
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    preview: String,
    included: bool,
    origin: SourceRef,
    run_status: Option<ImportRunStatus>,
    rows_written: u64,
    run_message: String,
}

pub(super) struct ImportState {
    source_kind: SourceKind,
    delimiter: DelimiterChoice,
    has_header: bool,
    empty_as_null: bool,
    trim_fields: bool,
    infer_types: bool,
    rollback_on_error: bool,
    csv_paths: String,
    source_connection: Option<Uuid>,
    db_mode: DbMode,
    query_sql: String,
    source_tables: Vec<SourceTable>,
    target_connection: Option<Uuid>,
    target_schema: String,
    mappings: Vec<UiMapping>,
    script: String,
    error: Option<String>,
    status: String,
    busy: bool,
    importing: bool,
    connecting: bool,
    awaiting_schemas: bool,
    request: u64,
    /// When set, the first preview appends into this table.
    preferred_table: Option<String>,
    /// Origins for the preview that is in flight, in sheet order.
    pending_origins: Vec<SourceRef>,
}

impl Default for ImportState {
    fn default() -> Self {
        Self {
            source_kind: SourceKind::Csv,
            delimiter: DelimiterChoice::Auto,
            has_header: true,
            empty_as_null: false,
            trim_fields: false,
            infer_types: true,
            rollback_on_error: true,
            csv_paths: String::new(),
            source_connection: None,
            db_mode: DbMode::Tables,
            query_sql: "SELECT * FROM customers".into(),
            source_tables: Vec::new(),
            target_connection: None,
            target_schema: "main".into(),
            mappings: Vec::new(),
            script: String::new(),
            error: None,
            status: "Choose a source, then preview it.".into(),
            busy: false,
            importing: false,
            connecting: false,
            awaiting_schemas: false,
            request: 0,
            preferred_table: None,
            pending_origins: Vec::new(),
        }
    }
}

impl ImportState {
    pub(super) fn prepare_csv_target(
        &mut self,
        connection: Option<Uuid>,
        schema: &str,
        table: &str,
    ) {
        self.source_kind = SourceKind::Csv;
        self.target_connection = connection;
        self.target_schema = schema.to_string();
        self.preferred_table = Some(table.to_string());
    }
}

impl ImportState {
    pub(super) fn is_busy(&self) -> bool {
        self.busy
    }

    /// Returns true when this connect was started from the import screen.
    pub(super) fn note_connected(&mut self, elapsed_ms: u128) -> bool {
        if !self.connecting {
            return false;
        }
        self.connecting = false;
        self.busy = false;
        self.error = None;
        self.status = format!("Connected in {elapsed_ms} ms");
        true
    }

    pub(super) fn note_connect_failed(&mut self, message: &str) {
        if !self.connecting {
            return;
        }
        self.connecting = false;
        self.busy = false;
        self.error = Some(message.to_string());
        self.status = message.to_string();
    }

    pub(super) fn take_awaiting_schemas(&mut self) -> bool {
        let waiting = self.awaiting_schemas;
        self.awaiting_schemas = false;
        if waiting {
            self.busy = false;
        }
        waiting
    }

    pub(super) fn mark_loading_tables(&mut self) {
        self.status = "Loading tables…".into();
    }
}

impl TableXApp {
    pub(super) fn open_import_kind(&mut self, kind: SourceKind) {
        self.import.preferred_table = None;
        self.import.source_kind = kind;
        self.open_import();
    }

    pub(super) fn open_import(&mut self) {
        if self
            .focus_id()
            .and_then(|id| self.store.get(id))
            .is_some_and(|config| config.engine.is_redis())
        {
            self.push_toast("Import is not available for Redis connections.");
            return;
        }
        self.screen = super::Screen::Import;
        if self.import.target_schema.trim().is_empty() {
            self.import.target_schema = self.suggested_schema();
        }
    }

    pub(super) fn show_import(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let mut back = false;
        let mut workspace = false;
        let mut preview = false;
        let mut generate = false;
        let mut run = false;
        let mut stop = false;
        let mut connect_source = false;
        let mut connect_target = false;
        let mut refresh_tables = false;

        egui::Panel::top("import-toolbar")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(pal.chrome)
                    .inner_margin(Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if widgets::icon_button(ui, Icon::Home, "Connections", false, 28.0).clicked() {
                        back = true;
                    }
                    if widgets::icon_button(ui, Icon::Table, "Workspace", false, 28.0).clicked() {
                        workspace = true;
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Import")
                            .font(theme::semi(16.0))
                            .color(pal.text),
                    );
                    ui.label(
                        RichText::new(self.import_title())
                            .color(pal.text_muted)
                            .size(12.5),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if self.import.importing {
                            if accent_button(ui, Icon::CircleX, "Stop").clicked() {
                                stop = true;
                            }
                        } else if accent_button(ui, Icon::Play, "Run").clicked() {
                            run = true;
                        }
                        if quiet_button(ui, Icon::Query, "Generate script").clicked() {
                            generate = true;
                        }
                        if self.import.busy {
                            ui.spinner();
                        }
                    });
                });
                let line = ui.max_rect();
                ui.painter().hline(
                    line.x_range(),
                    line.bottom(),
                    Stroke::new(1.0, pal.separator),
                );
            });

        if !self.import.script.is_empty() {
            egui::Panel::bottom("import-script")
                .resizable(true)
                .default_size(196.0)
                .min_size(120.0)
                .max_size(360.0)
                .frame(
                    Frame::new()
                        .fill(pal.chrome)
                        .inner_margin(Margin::symmetric(12, 8)),
                )
                .show(ui, |ui| self.script_panel(ui));
        }

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(pal.canvas)
                    .inner_margin(Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                if let Some(error) = &self.import.error {
                    widgets::error_banner(ui, error);
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let gap = 44.0;
                    let card_w = ((ui.available_width() - gap) * 0.5).max(240.0);
                    ui.vertical(|ui| {
                        ui.set_width(card_w);
                        self.source_card(
                            ui,
                            &mut preview,
                            &mut connect_source,
                            &mut refresh_tables,
                        );
                    });
                    let (gap_rect, _) =
                        ui.allocate_exact_size(egui::vec2(gap, 28.0), Sense::hover());
                    paint_flow_arrow(ui.painter(), gap_rect.center(), pal);
                    ui.vertical(|ui| {
                        ui.set_width(card_w);
                        self.target_card(ui, &mut connect_target);
                    });
                });
                ui.add_space(14.0);
                self.mapping_grid(ui);
            });

        if back {
            self.screen = super::Screen::Welcome;
        }
        if workspace {
            self.screen = super::Screen::Workspace;
        }
        if connect_source {
            if let Some(id) = self.import_source_id() {
                self.connect_for_import(id);
            }
        }
        if connect_target {
            if let Some(id) = self.import_target_id() {
                self.connect_for_import(id);
            }
        }
        if refresh_tables {
            self.refresh_import_tables();
        }
        if preview {
            self.import_preview();
        }
        if generate {
            self.import_generate();
        }
        if run {
            self.import_run();
        }
        if stop {
            self.import_stop();
        }
    }

    pub(super) fn import_on_ready(&mut self, request_id: u64, sheets: Vec<ParsedSheet>) {
        if request_id != self.import.request {
            return;
        }
        self.import.busy = false;
        let rows: usize = sheets.iter().map(|sheet| sheet.rows.len()).sum();
        let truncated = sheets.iter().any(|sheet| sheet.truncated);
        self.apply_sheets(sheets);
        self.import.error = None;
        self.import.status = if truncated {
            format!("Preview loaded {rows} rows (capped).")
        } else {
            format!("Preview loaded {rows} rows.")
        };
    }

    pub(super) fn import_on_finished(
        &mut self,
        request_id: u64,
        statements: usize,
        elapsed_ms: u128,
        per_source: &[tablex_core::ImportSourceReport],
    ) {
        if request_id != self.import.request {
            return;
        }
        self.import.busy = false;
        self.import.importing = false;
        self.import.error = None;
        let failed = per_source
            .iter()
            .any(|source| source.status == ImportRunStatus::Error);
        self.import.status = if per_source.is_empty() {
            format!("Imported {statements} statements in {elapsed_ms} ms.")
        } else {
            let rows: u64 = per_source.iter().map(|source| source.rows_written).sum();
            let bad = per_source
                .iter()
                .filter(|source| source.status == ImportRunStatus::Error)
                .count();
            if bad == 0 {
                format!("Imported {rows} rows in {elapsed_ms} ms.")
            } else {
                format!("Imported {rows} rows in {elapsed_ms} ms. {bad} source(s) failed.")
            }
        };
        if failed {
            let detail = per_source
                .iter()
                .filter(|source| source.status == ImportRunStatus::Error)
                .map(|source| source.message.clone())
                .collect::<Vec<_>>()
                .join(" ");
            if !detail.is_empty() {
                self.import.error = Some(detail);
            }
        }
        self.status = self.import.status.clone();
    }

    pub(super) fn import_on_progress(
        &mut self,
        request_id: u64,
        source_index: usize,
        status: ImportRunStatus,
        rows_written: u64,
        message: &str,
    ) {
        if request_id != self.import.request {
            return;
        }
        let Some(mapping) = self
            .import
            .mappings
            .iter_mut()
            .filter(|row| row.included)
            .nth(source_index)
        else {
            return;
        };
        mapping.run_status = Some(status);
        mapping.rows_written = rows_written;
        if !message.is_empty() {
            mapping.run_message = message.to_string();
        }
        self.import.status = match status {
            ImportRunStatus::Queued => format!("Queued {}", mapping.source_label),
            ImportRunStatus::Running => {
                format!("Running {} · {rows_written} rows written", mapping.source_label)
            }
            ImportRunStatus::Done => {
                format!("Done {} · {rows_written} rows", mapping.source_label)
            }
            ImportRunStatus::Error => format!("Error in {}", mapping.source_label),
            ImportRunStatus::Cancelled => "Import cancelled".into(),
        };
        self.status = self.import.status.clone();
    }

    pub(super) fn import_on_failed(&mut self, request_id: u64, message: String) {
        if self.import.request != 0 && request_id != self.import.request {
            return;
        }
        self.import.busy = false;
        self.import.importing = false;
        self.import.error = Some(message.clone());
        self.import.status = message;
    }

    pub(super) fn import_note_relations(
        &mut self,
        connection_id: Uuid,
        schema: &str,
        relations: &[tablex_core::RelationInfo],
    ) {
        let Some(source) = self.import_source_id() else {
            return;
        };
        if source != connection_id || self.import.source_kind != SourceKind::Database {
            return;
        }
        for relation in relations {
            if relation.kind != RelationKind::Table {
                continue;
            }
            let known = self
                .import
                .source_tables
                .iter()
                .any(|table| table.schema == schema && table.name == relation.name);
            if !known {
                self.import.source_tables.push(SourceTable {
                    schema: schema.to_string(),
                    name: relation.name.clone(),
                    checked: true,
                });
            }
        }
        self.import.source_tables.sort_by(|left, right| {
            left.schema
                .cmp(&right.schema)
                .then_with(|| left.name.cmp(&right.name))
        });
    }

    pub(super) fn connect_for_import(&mut self, id: Uuid) {
        let Some(config) = self.store.get(id).cloned() else {
            self.import.error = Some("That connection is not saved.".into());
            return;
        };
        if self.is_connected(id) {
            self.import.status = format!("{} is already connected.", config.name);
            return;
        }
        self.live.insert(id, super::LiveConn::connecting());
        self.engine.connect(config);
        self.import.busy = true;
        self.import.connecting = true;
        self.import.error = None;
        self.import.status = "Connecting…".into();
        self.request_tick();
    }

    fn import_title(&self) -> String {
        let source = self.import.source_kind.label();
        let target = self
            .import
            .mappings
            .first()
            .map(|mapping| mapping.target_table.as_str())
            .unwrap_or("database");
        format!("{source}  →  {target}")
    }

    fn source_card(
        &mut self,
        ui: &mut egui::Ui,
        preview: &mut bool,
        connect_source: &mut bool,
        refresh_tables: &mut bool,
    ) {
        let pal = theme::palette(ui.visuals().dark_mode);
        card(ui, pal, |ui| {
            section_title(ui, Icon::Table, "Source", pal);
            ui.add_space(8.0);
            let mut kind = self.import.source_kind;
            egui::ComboBox::from_id_salt("import-source-kind")
                .selected_text(kind.label())
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for option in SourceKind::all() {
                        let label = if option.enabled() {
                            option.label().to_string()
                        } else {
                            format!("{}  ·  coming soon", option.label())
                        };
                        ui.selectable_value(&mut kind, option, label);
                    }
                });
            if kind != self.import.source_kind {
                self.import.source_kind = kind;
                self.import.error = None;
            }
            ui.add_space(10.0);
            if !self.import.source_kind.enabled() {
                ui.label(
                    RichText::new(format!(
                        "{} is not in this version yet. CSV files and Database are ready.",
                        self.import.source_kind.label()
                    ))
                    .color(pal.text_muted)
                    .size(12.5),
                );
                return;
            }
            match self.import.source_kind {
                SourceKind::Csv => self.csv_fields(ui, preview),
                SourceKind::Database => {
                    self.database_fields(ui, preview, connect_source, refresh_tables)
                }
                _ => {}
            }
        });
    }

    fn csv_fields(&mut self, ui: &mut egui::Ui, preview: &mut bool) {
        let pal = theme::palette(ui.visuals().dark_mode);
        field_label(ui, "Files", pal);
        ui.add(
            egui::TextEdit::multiline(&mut self.import.csv_paths)
                .hint_text("One file path per line")
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        field_label(ui, "Delimiter", pal);
        let mut delimiter = self.import.delimiter;
        egui::ComboBox::from_id_salt("import-delimiter")
            .selected_text(delimiter.label())
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for option in DelimiterChoice::all() {
                    ui.selectable_value(&mut delimiter, option, option.label());
                }
            });
        self.import.delimiter = delimiter;
        ui.add_space(8.0);
        ui.checkbox(&mut self.import.has_header, "Has header row");
        ui.checkbox(&mut self.import.empty_as_null, "Empty values as NULL");
        ui.checkbox(&mut self.import.trim_fields, "Trim whitespace");
        ui.checkbox(&mut self.import.infer_types, "Infer column types");
        ui.add_space(10.0);
        if quiet_button(ui, Icon::Search, "Preview source").clicked() {
            *preview = true;
        }
    }

    fn database_fields(
        &mut self,
        ui: &mut egui::Ui,
        preview: &mut bool,
        connect_source: &mut bool,
        refresh_tables: &mut bool,
    ) {
        let pal = theme::palette(ui.visuals().dark_mode);
        field_label(ui, "Connection", pal);
        self.connection_combo(ui, "import-source-conn", true);
        ui.add_space(6.0);
        let source_id = self.import_source_id();
        let connected = source_id.is_some_and(|id| self.is_connected(id));
        ui.horizontal(|ui| {
            if quiet_button(ui, Icon::Plug, "Connect").clicked() {
                *connect_source = true;
            }
            ui.label(widgets::faint(
                if connected {
                    "Connected"
                } else {
                    "Not connected yet"
                },
                pal,
            ));
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.import.db_mode == DbMode::Tables, "Copy tables")
                .clicked()
            {
                self.import.db_mode = DbMode::Tables;
            }
            if ui
                .selectable_label(self.import.db_mode == DbMode::Query, "Query result")
                .clicked()
            {
                self.import.db_mode = DbMode::Query;
            }
        });
        ui.add_space(8.0);
        match self.import.db_mode {
            DbMode::Tables => {
                ui.horizontal(|ui| {
                    if quiet_button(ui, Icon::Refresh, "Load tables").clicked() {
                        *refresh_tables = true;
                    }
                    if quiet_button(ui, Icon::Search, "Preview selected").clicked() {
                        *preview = true;
                    }
                });
                ui.add_space(6.0);
                if self.import.source_tables.is_empty() {
                    ui.label(widgets::faint(
                        "Load tables from the source connection.",
                        pal,
                    ));
                }
                let mut checks = self
                    .import
                    .source_tables
                    .iter()
                    .map(|table| table.checked)
                    .collect::<Vec<_>>();
                ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                    for (index, table) in self.import.source_tables.iter().enumerate() {
                        let label = if table.schema.is_empty()
                            || table.schema.eq_ignore_ascii_case("main")
                        {
                            table.name.clone()
                        } else {
                            format!("{}.{}", table.schema, table.name)
                        };
                        ui.checkbox(&mut checks[index], label);
                    }
                });
                for (table, checked) in self.import.source_tables.iter_mut().zip(checks) {
                    table.checked = checked;
                }
            }
            DbMode::Query => {
                field_label(ui, "SQL", pal);
                ui.add(
                    egui::TextEdit::multiline(&mut self.import.query_sql)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);
                if quiet_button(ui, Icon::Search, "Preview query").clicked() {
                    *preview = true;
                }
            }
        }
    }

    fn target_card(&mut self, ui: &mut egui::Ui, connect_target: &mut bool) {
        let pal = theme::palette(ui.visuals().dark_mode);
        card(ui, pal, |ui| {
            section_title(ui, Icon::Import, "Target", pal);
            ui.add_space(8.0);
            field_label(ui, "Connection", pal);
            self.connection_combo(ui, "import-target-conn", false);
            let target_id = self.import_target_id();
            let connected = target_id.is_some_and(|id| self.is_connected(id));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if quiet_button(ui, Icon::Plug, "Connect").clicked() {
                    *connect_target = true;
                }
                ui.label(widgets::faint(
                    if connected {
                        "Connected"
                    } else {
                        "Not connected yet"
                    },
                    pal,
                ));
            });
            ui.add_space(8.0);
            field_label(ui, "Schema", pal);
            let schemas = target_id
                .and_then(|id| self.live.get(&id))
                .map(|live| {
                    live.schemas
                        .iter()
                        .map(|schema| schema.name.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if schemas.is_empty() {
                ui.add(
                    egui::TextEdit::singleline(&mut self.import.target_schema)
                        .hint_text("main")
                        .desired_width(f32::INFINITY),
                );
            } else {
                let mut schema = self.import.target_schema.clone();
                egui::ComboBox::from_id_salt("import-schema")
                    .selected_text(if schema.is_empty() {
                        "schema".to_string()
                    } else {
                        schema.clone()
                    })
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for name in &schemas {
                            ui.selectable_value(&mut schema, name.clone(), name);
                        }
                    });
                self.import.target_schema = schema;
            }
            ui.add_space(10.0);
            ui.checkbox(
                &mut self.import.rollback_on_error,
                "Rollback table on error",
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Create table/append creates a missing table and otherwise appends. Append data errors when the table is missing. Truncate and import clears the table inside the transaction (DELETE on MySQL, where TRUNCATE would commit immediately) so a failed import restores the original rows. Drop and create cannot be undone on MySQL.",
                )
                .color(pal.text_muted)
                .size(12.0),
            )
            .on_hover_text(
                "Drop and create cannot be undone on MySQL. MySQL commits DROP and CREATE immediately, so rollback only undoes rows inserted after the new table exists.",
            );
        });
    }

    fn connection_combo(&mut self, ui: &mut egui::Ui, salt: &str, source: bool) {
        let current = if source {
            self.import.source_connection
        } else {
            self.import.target_connection
        };
        let label = match current {
            None => "Current connection".to_string(),
            Some(id) => self
                .store
                .get(id)
                .map(|config| format!("{}  ·  {}", config.name, config.engine.badge()))
                .unwrap_or_else(|| "Saved connection".into()),
        };
        let mut picked = current;
        let options: Vec<(Option<Uuid>, String)> =
            std::iter::once((None, "Current connection".into()))
                .chain(self.store.connections().iter().map(|config| {
                    (
                        Some(config.id),
                        format!("{}  ·  {}", config.name, config.engine.badge()),
                    )
                }))
                .collect();
        egui::ComboBox::from_id_salt(salt)
            .selected_text(label)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (id, name) in options {
                    ui.selectable_value(&mut picked, id, name);
                }
            });
        if source {
            if picked != self.import.source_connection {
                self.import.source_tables.clear();
            }
            self.import.source_connection = picked;
        } else {
            self.import.target_connection = picked;
        }
    }

    fn mapping_grid(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Map source tables / files")
                    .font(theme::semi(14.0))
                    .color(pal.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(&self.import.status)
                        .color(pal.text_faint)
                        .size(12.0),
                );
            });
        });
        ui.add_space(6.0);
        let header = ui.available_width();
        paint_map_header(ui, header, pal);
        if self.import.mappings.is_empty() {
            ui.add_space(18.0);
            ui.label(widgets::faint(
                "Preview a source to fill this grid. Each row is one file, table, or query.",
                pal,
            ));
            return;
        }
        let count = self.import.mappings.len();
        ScrollArea::vertical()
            .id_salt("import-map")
            .auto_shrink([false, false])
            .max_height(ui.available_height())
            .show(ui, |ui| {
                for index in 0..count {
                    let mut included = self.import.mappings[index].included;
                    let mut action = self.import.mappings[index].action;
                    let mut target = self.import.mappings[index].target_table.clone();
                    let source = self.import.mappings[index].source_label.clone();
                    let preview = self.import.mappings[index].preview.clone();
                    let columns = self.import.mappings[index].columns.join(", ");
                    let status = status_text(&self.import.mappings[index]);
                    let width = ui.available_width();
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 32.0), Sense::hover());
                    if index % 2 == 1 {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::ZERO, pal.zebra);
                    }
                    ui.painter().hline(
                        rect.x_range(),
                        rect.bottom(),
                        Stroke::new(1.0, pal.grid_line),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(4.0, 2.0))),
                    );
                    child.horizontal(|ui| {
                        ui.checkbox(&mut included, "");
                        ui.set_min_width(0.0);
                        labeled_clip(ui, &source, 150.0, pal.text);
                        egui::ComboBox::from_id_salt(("import-action", index))
                            .selected_text(action.label())
                            .width(168.0)
                            .show_ui(ui, |ui| {
                                for option in ImportAction::all() {
                                    ui.selectable_value(&mut action, option, option.label());
                                }
                            });
                        ui.add(
                            egui::TextEdit::singleline(&mut target)
                                .desired_width(140.0)
                                .font(egui::TextStyle::Monospace),
                        );
                        labeled_clip(ui, &preview, 160.0, pal.text_muted);
                        labeled_clip(ui, &status, 150.0, status_color(self.import.mappings[index].run_status, pal));
                        labeled_clip(ui, &columns, ui.available_width().max(80.0), pal.text_faint);
                    });
                    self.import.mappings[index].included = included;
                    self.import.mappings[index].action = action;
                    self.import.mappings[index].target_table = target;
                }
            });
    }

    fn script_panel(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Generated script")
                    .font(theme::semi(13.0))
                    .color(pal.text),
            );
            ui.label(widgets::faint(
                "Preview only. Run streams the full source.",
                pal,
            ));
        });
        ui.add_space(4.0);
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
            highlight::layout(ui, text.as_str())
        };
        ScrollArea::vertical()
            .id_salt("import-script-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.import.script)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(8)
                        .code_editor()
                        .layouter(&mut layouter),
                );
            });
    }

    fn import_preview(&mut self) {
        self.import.error = None;
        match self.import.source_kind {
            SourceKind::Csv => {
                let paths = self
                    .import
                    .csv_paths
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                if paths.is_empty() {
                    self.import.error = Some("Add at least one CSV path.".into());
                    return;
                }
                let request = self.alloc_request();
                self.import.request = request;
                self.import.busy = true;
                self.import.pending_origins = paths
                    .iter()
                    .map(|path| SourceRef::Csv { path: path.clone() })
                    .collect();
                self.import.status = "Reading files…".into();
                let mut options = self.csv_options();
                options.delimiter = self.import.delimiter.byte();
                options.has_header = self.import.has_header;
                self.engine.preview_csv_with(request, paths, options);
                self.request_tick();
            }
            SourceKind::Database => {
                let Some(id) = self.import_source_id() else {
                    self.import.error = Some("Choose a source connection.".into());
                    return;
                };
                if !self.is_connected(id) {
                    self.import.error = Some("Connect the source before previewing.".into());
                    return;
                }
                let request = self.alloc_request();
                self.import.request = request;
                self.import.busy = true;
                match self.import.db_mode {
                    DbMode::Query => {
                        let sql = self.import.query_sql.trim().to_string();
                        if sql.is_empty() {
                            self.import.busy = false;
                            self.import.error = Some("The query is empty.".into());
                            return;
                        }
                        self.import.status = "Running source query…".into();
                        self.import.pending_origins = vec![SourceRef::Query {
                            connection_id: id,
                            sql: sql.clone(),
                        }];
                        self.engine.preview_query(request, id, sql, "query");
                    }
                    DbMode::Tables => {
                        let tables = self
                            .import
                            .source_tables
                            .iter()
                            .filter(|table| table.checked)
                            .map(|table| (table.schema.clone(), table.name.clone()))
                            .collect::<Vec<_>>();
                        if tables.is_empty() {
                            self.import.busy = false;
                            self.import.error =
                                Some("Select at least one table, or load them first.".into());
                            return;
                        }
                        self.import.status = "Reading source tables…".into();
                        self.import.pending_origins = tables
                            .iter()
                            .map(|(schema, name)| SourceRef::Table {
                                connection_id: id,
                                schema: schema.clone(),
                                name: name.clone(),
                            })
                            .collect();
                        self.engine.preview_tables(request, id, tables);
                    }
                }
                self.request_tick();
            }
            other => {
                self.import.error = Some(format!("{} is not in this version yet.", other.label()));
            }
        }
    }

    fn import_generate(&mut self) -> bool {
        let Some(engine) = self.import_target_engine() else {
            self.import.error = Some("Choose a target connection.".into());
            return false;
        };
        let mappings = self.mappings_for_script();
        if mappings.is_empty() {
            self.import.error = Some("Preview a source and include at least one row.".into());
            return false;
        }
        match script_for(engine, self.import.target_schema.trim(), &mappings) {
            Ok(script) => {
                self.import.script = script.text;
                self.import.error = None;
                self.import.status = format!("{} statements ready.", script.statements.len());
                true
            }
            Err(err) => {
                self.import.error = Some(err.to_string());
                false
            }
        }
    }

    fn import_run(&mut self) {
        if self.import.importing {
            return;
        }
        if self.read_only {
            let message = "Read-only is on. Import was not run.".to_string();
            self.import.error = Some(message.clone());
            self.push_toast(message);
            return;
        }
        let Some(id) = self.import_target_id() else {
            self.import.error = Some("Choose a target connection.".into());
            return;
        };
        if !self.is_connected(id) {
            self.import.error = Some("Connect the target before running the import.".into());
            return;
        }
        let sources = self.import_sources();
        if sources.is_empty() {
            self.import.error = Some("Preview a source and include at least one row.".into());
            return;
        }
        for mapping in &mut self.import.mappings {
            mapping.run_status = None;
            mapping.rows_written = 0;
            mapping.run_message.clear();
        }
        let request = self.alloc_request();
        self.import.request = request;
        self.import.busy = true;
        self.import.importing = true;
        self.import.error = None;
        self.import.status = format!("Importing {} source(s)…", sources.len());
        self.push_log(
            format!(
                "-- import into {} ({} source(s))",
                self.import.target_schema,
                sources.len()
            ),
            false,
        );
        self.engine.run_import(
            request,
            id,
            self.import.target_schema.trim(),
            sources,
            self.import.rollback_on_error,
        );
        self.request_tick();
    }

    fn import_stop(&mut self) {
        if !self.import.importing {
            return;
        }
        self.engine.cancel_import(self.import.request);
        self.import.status = "Stopping…".into();
        self.request_tick();
    }

    fn csv_options(&self) -> CsvOptions {
        CsvOptions {
            delimiter: self.import.delimiter.byte(),
            has_header: self.import.has_header,
            empty_as_null: self.import.empty_as_null,
            trim: self.import.trim_fields,
            infer_types: self.import.infer_types,
        }
    }

    fn import_sources(&self) -> Vec<ImportSourceSpec> {
        self.import
            .mappings
            .iter()
            .filter(|row| row.included)
            .map(|row| ImportSourceSpec {
                label: row.source_label.clone(),
                source: row.origin.clone(),
                target_table: row.target_table.clone(),
                action: row.action,
                column_map: None,
                csv: self.csv_options(),
            })
            .collect()
    }

    fn refresh_import_tables(&mut self) {
        let Some(id) = self.import_source_id() else {
            self.import.error = Some("Choose a source connection.".into());
            return;
        };
        if !self.is_connected(id) {
            self.import.error = Some("Connect the source before loading tables.".into());
            return;
        }
        let schemas = self
            .live
            .get(&id)
            .map(|live| {
                live.schemas
                    .iter()
                    .map(|schema| schema.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if schemas.is_empty() {
            self.engine.refresh_schemas(id);
            self.import.awaiting_schemas = true;
            self.import.busy = true;
            self.import.status = "Refreshing schemas…".into();
            self.request_tick();
            return;
        }
        for schema in schemas {
            self.load_schema(id, &schema);
        }
        self.import.status = "Loading tables…".into();
        self.request_tick();
    }

    fn apply_sheets(&mut self, sheets: Vec<ParsedSheet>) {
        let preferred = self.import.preferred_table.clone();
        let origins = std::mem::take(&mut self.import.pending_origins);
        let mut next = Vec::new();
        for (index, sheet) in sheets.into_iter().enumerate() {
            let previous = self
                .import
                .mappings
                .iter()
                .find(|row| row.source_label == sheet.source_label);
            let forced = index == 0
                && preferred
                    .as_ref()
                    .is_some_and(|name| !name.trim().is_empty());
            let target_table = if forced {
                preferred.clone().unwrap_or_default()
            } else {
                previous
                    .map(|row| row.target_table.clone())
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| fallback_table_name(&sheet.source_label))
            };
            let preview = sheet.preview_text();
            next.push(UiMapping {
                source_label: sheet.source_label,
                action: if forced {
                    ImportAction::Append
                } else {
                    previous
                        .map(|row| row.action)
                        .unwrap_or(ImportAction::CreateOrAppend)
                },
                target_table,
                columns: sheet.columns,
                rows: sheet.rows,
                preview,
                included: previous.map(|row| row.included).unwrap_or(true),
                origin: origins.get(index).cloned().unwrap_or(SourceRef::Csv {
                    path: String::new(),
                }),
                run_status: None,
                rows_written: 0,
                run_message: String::new(),
            });
        }
        self.import.mappings = next;
    }

    fn mappings_for_script(&self) -> Vec<TableMapping> {
        self.import
            .mappings
            .iter()
            .filter(|row| row.included)
            .map(|row| TableMapping {
                source_label: row.source_label.clone(),
                action: row.action,
                target_table: row.target_table.clone(),
                columns: row.columns.clone(),
                rows: row.rows.clone(),
                infer_types: self.import.infer_types,
            })
            .collect()
    }

    pub(super) fn import_source_id(&self) -> Option<Uuid> {
        self.import.source_connection.or_else(|| self.focus_id())
    }

    fn import_target_id(&self) -> Option<Uuid> {
        self.import.target_connection.or_else(|| self.focus_id())
    }

    fn import_target_engine(&self) -> Option<tablex_core::EngineKind> {
        let id = self.import_target_id()?;
        self.store.get(id).map(|config| config.engine)
    }

    fn suggested_schema(&self) -> String {
        let Some(id) = self.focus_id() else {
            return "main".into();
        };
        let Some(config) = self.store.get(id) else {
            return "main".into();
        };
        if let Some(live) = self.live.get(&id) {
            if let Some(schema) = live.schemas.first() {
                return schema.name.clone();
            }
        }
        match config.engine {
            tablex_core::EngineKind::Sqlite => "main".into(),
            tablex_core::EngineKind::Postgres => "public".into(),
            tablex_core::EngineKind::Mysql => {
                if config.database.is_empty() {
                    "public".into()
                } else {
                    config.database.clone()
                }
            }
            tablex_core::EngineKind::SqlServer => "dbo".into(),
            tablex_core::EngineKind::Redis => {
                let db = if config.database.is_empty() {
                    "0"
                } else {
                    config.database.as_str()
                };
                format!("db{db}")
            }
        }
    }
}

fn status_text(mapping: &UiMapping) -> String {
    match mapping.run_status {
        None => String::new(),
        Some(ImportRunStatus::Queued) => "Queued".into(),
        Some(ImportRunStatus::Running) => format!("Running · {} written", mapping.rows_written),
        Some(ImportRunStatus::Done) => format!("Done · {} rows", mapping.rows_written),
        Some(ImportRunStatus::Error) => {
            let detail = mapping.run_message.chars().take(48).collect::<String>();
            if detail.is_empty() {
                "Error".into()
            } else {
                format!("Error · {detail}")
            }
        }
        Some(ImportRunStatus::Cancelled) => "Cancelled".into(),
    }
}

fn status_color(status: Option<ImportRunStatus>, pal: Palette) -> Color32 {
    match status {
        Some(ImportRunStatus::Done) => pal.ok,
        Some(ImportRunStatus::Error) => pal.danger,
        Some(ImportRunStatus::Running) => pal.accent,
        Some(ImportRunStatus::Cancelled) => pal.text_muted,
        _ => pal.text_faint,
    }
}

fn fallback_table_name(label: &str) -> String {
    let mut name = String::new();
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            name.push(ch.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    while name.ends_with('_') {
        name.pop();
    }
    if name.is_empty() {
        "import".into()
    } else {
        name
    }
}

fn card(ui: &mut egui::Ui, pal: Palette, body: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(pal.sidebar)
        .stroke(Stroke::new(1.0, pal.separator))
        .corner_radius(theme::RADIUS_LG)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, body);
}

fn section_title(ui: &mut egui::Ui, icon: Icon, title: &str, pal: Palette) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
        icons::paint(ui.painter(), rect, icon, pal.accent);
        ui.label(RichText::new(title).font(theme::semi(15.0)).color(pal.text));
    });
}

fn field_label(ui: &mut egui::Ui, text: &str, pal: Palette) {
    ui.label(RichText::new(text).color(pal.text_muted).size(12.0));
    ui.add_space(2.0);
}

fn paint_map_header(ui: &mut egui::Ui, width: f32, pal: Palette) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, pal.header);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, pal.grid_line),
    );
    let labels = ["", "Source", "Action", "Target", "Preview", "Status", "Columns"];
    let mut x = rect.left() + 8.0;
    let stops = [
        28.0,
        140.0,
        176.0,
        148.0,
        168.0,
        158.0,
        rect.right() - x - 28.0 - 140.0 - 176.0 - 148.0 - 168.0 - 158.0,
    ];
    for (label, width) in labels.iter().zip(stops) {
        if x >= rect.right() {
            break;
        }
        ui.painter().text(
            egui::pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            *label,
            theme::semi(11.5),
            pal.text_muted,
        );
        x += width;
    }
}

fn labeled_clip(ui: &mut egui::Ui, text: &str, width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width.max(40.0), 22.0), Sense::hover());
    let mut painter = ui.painter().clone();
    painter.shrink_clip_rect(rect);
    painter.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        text,
        theme::ui(12.0),
        color,
    );
}

fn paint_flow_arrow(painter: &egui::Painter, center: egui::Pos2, pal: Palette) {
    let radius = 16.0;
    painter.circle_filled(center, radius, pal.accent);
    let stroke = Stroke::new(2.0, Color32::WHITE);
    let left = center + egui::vec2(-6.0, 0.0);
    let right = center + egui::vec2(6.0, 0.0);
    painter.line_segment([left, right], stroke);
    painter.line_segment([center + egui::vec2(1.0, -5.0), right], stroke);
    painter.line_segment([center + egui::vec2(1.0, 5.0), right], stroke);
    let _ = StrokeKind::Inside;
}

fn accent_button(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::semi(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let width = galley.size().x + 46.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 30.0), Sense::click());
    let fill = if response.hovered() {
        pal.accent.linear_multiply(0.85)
    } else {
        pal.accent
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), fill);
    icons::paint(
        ui.painter(),
        Rect::from_min_size(rect.min + egui::vec2(10.0, 7.0), egui::vec2(16.0, 16.0)),
        icon,
        Color32::WHITE,
    );
    ui.painter().galley(
        rect.left_center() + egui::vec2(32.0, -galley.size().y * 0.5),
        galley,
        Color32::WHITE,
    );
    response
}

fn quiet_button(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::ui(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, pal.text);
    let width = galley.size().x + 40.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::click());
    let fill = if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_MD),
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        Rect::from_min_size(rect.min + egui::vec2(8.0, 6.0), egui::vec2(16.0, 16.0)),
        icon,
        pal.text,
    );
    ui.painter().galley(
        rect.left_center() + egui::vec2(28.0, -galley.size().y * 0.5),
        galley,
        pal.text,
    );
    response
}
