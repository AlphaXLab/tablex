//! Import wizard: source on the left, target on the right, mapping underneath.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind,
};
use tablex_core::{
    default_output_name, excel_sheet_names, import_jobs_dir, load_import_job, save_import_job,
    script_for, CellValue, ColumnInfo, CsvOptions, ImportAction, ImportJobDocument,
    ImportRunStatus, ImportSourceSpec, OutputFormat, ParsedSheet, RelationKind, ResultSet,
    SavedImportSource, SavedTarget, SourceKind, SourceRef, TableMapping,
};
use uuid::Uuid;

use crate::grid;
use crate::highlight;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::widgets;

use super::import_logic::{
    action_for_target_name, apply_source_select, column_map_entries, default_column_map,
    file_stem_label, included_column_count, kind_for_path, partition_dropped, validate_column_map,
    ColumnMapRow, ListedSource, SourceSelect,
};
use super::TableXApp;

const PREVIEW_GRID: u64 = u64::MAX - 7;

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

    fn from_byte(byte: Option<u8>) -> Self {
        match byte {
            None => Self::Auto,
            Some(b';') => Self::Semicolon,
            Some(b'\t') => Self::Tab,
            Some(b'|') => Self::Pipe,
            Some(b',') => Self::Comma,
            Some(_) => Self::Comma,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DbMode {
    Tables,
    Query,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Database,
    Files(OutputFormat),
}

#[derive(Clone)]
struct ListedFile {
    label: String,
    origin: SourceRef,
}

struct SourceTable {
    schema: String,
    name: String,
    kind: RelationKind,
    checked: bool,
}

struct UiMapping {
    source_label: String,
    action: ImportAction,
    target_table: String,
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    truncated: bool,
    included: bool,
    origin: SourceRef,
    run_status: Option<ImportRunStatus>,
    rows_written: u64,
    run_message: String,
    /// Confirmed map passed to the import job. `None` keeps the engine's own match.
    column_map: Option<Vec<tablex_core::ColumnMapEntry>>,
    /// Rows last saved from the column-map dialog, including unchecked ones.
    map_rows: Option<Vec<ColumnMapRow>>,
    /// Right-click Import creates this row. The first added file fills it.
    template: bool,
}

#[derive(Clone)]
struct ColumnMapDraft {
    index: usize,
    table: String,
    rows: Vec<ColumnMapRow>,
    error: Option<String>,
    dirty: bool,
    waiting: bool,
}

struct ImportLogLine {
    at: String,
    text: String,
    failed: bool,
}

pub(super) struct ImportState {
    source_kind: SourceKind,
    delimiter: DelimiterChoice,
    has_header: bool,
    empty_as_null: bool,
    trim_fields: bool,
    infer_types: bool,
    rollback_on_error: bool,
    json_root: String,
    excel_skip_rows: u32,
    xml_item: String,
    target_kind: TargetKind,
    output_dir: String,
    files: Vec<ListedFile>,
    source_connection: Option<Uuid>,
    /// Empty means every database on the source connection.
    source_database: String,
    db_mode: DbMode,
    query_sql: String,
    source_tables: Vec<SourceTable>,
    target_connection: Option<Uuid>,
    target_schema: String,
    target_tables: Vec<String>,
    target_columns: HashMap<String, Vec<ColumnInfo>>,
    loaded_target: Option<Uuid>,
    loaded_target_schema: String,
    mappings: Vec<UiMapping>,
    preview_index: usize,
    preview_selected: Vec<usize>,
    preview_anchor: usize,
    script: String,
    log: Vec<ImportLogLine>,
    show_log: bool,
    error: Option<String>,
    error_dialog: Option<String>,
    /// Swallow the click that closed the dialog so the status button under it
    /// cannot open the same dialog again on the next frame.
    error_dialog_block: bool,
    column_map: Option<ColumnMapDraft>,
    describe_request: u64,
    status: String,
    busy: bool,
    importing: bool,
    connecting: bool,
    awaiting_schemas: bool,
    request: u64,
    /// When set, Import opens with a template row aimed at this table.
    preferred_table: Option<String>,
    /// Origins for the preview that is in flight, in sheet order.
    pending_origins: Vec<SourceRef>,
    drop_hover: bool,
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
            json_root: String::new(),
            excel_skip_rows: 0,
            xml_item: "row".into(),
            target_kind: TargetKind::Database,
            output_dir: String::new(),
            files: Vec::new(),
            source_connection: None,
            source_database: String::new(),
            db_mode: DbMode::Tables,
            query_sql: "SELECT * FROM customers".into(),
            source_tables: Vec::new(),
            target_connection: None,
            target_schema: "main".into(),
            target_tables: Vec::new(),
            target_columns: HashMap::new(),
            loaded_target: None,
            loaded_target_schema: String::new(),
            mappings: Vec::new(),
            preview_index: 0,
            preview_selected: Vec::new(),
            preview_anchor: 0,
            script: String::new(),
            log: Vec::new(),
            show_log: true,
            error: None,
            error_dialog: None,
            error_dialog_block: false,
            column_map: None,
            describe_request: 0,
            status: "Choose a source, then preview it.".into(),
            busy: false,
            importing: false,
            connecting: false,
            awaiting_schemas: false,
            request: 0,
            preferred_table: None,
            pending_origins: Vec::new(),
            drop_hover: false,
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
        self.loaded_target = None;
        self.loaded_target_schema.clear();
        self.target_tables.clear();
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
    pub(super) fn import_preview_ready(&self) -> bool {
        self.import.mappings.iter().any(|row| !row.rows.is_empty())
    }

    pub(super) fn open_import_tsv(&mut self) {
        self.import.delimiter = DelimiterChoice::Tab;
        self.open_import_kind(SourceKind::Csv);
    }

    pub(super) fn open_import_kind(&mut self, kind: SourceKind) {
        self.import.preferred_table = None;
        self.import.mappings.retain(|row| !row.template);
        if kind != self.import.source_kind
            && (kind_is_file(self.import.source_kind) || kind_is_file(kind))
        {
            self.clear_import_files();
        }
        self.import.source_kind = kind;
        self.import.error = None;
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
        self.ensure_import_template();
    }

    /// Drag-and-drop of delimited files. On Import the files are appended.
    /// Anywhere else, Import opens with those files and the current connection.
    pub(super) fn handle_file_drops(&mut self, ctx: &egui::Context) {
        self.import.drop_hover = ctx.input(|input| !input.raw.hovered_files.is_empty());
        let dropped = ctx.input(|input| input.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let mut paths = Vec::new();
        let mut nameless = false;
        for file in dropped {
            let path = file.path();
            if path.as_os_str().is_empty() {
                nameless = true;
            } else {
                paths.push(path.to_path_buf());
            }
        }
        let (accepted, mut rejected) = partition_dropped(&paths);
        if nameless {
            rejected.push("dropped data had no file path".into());
        }
        let Some(kind) = accepted.first().and_then(|path| kind_for_path(path)) else {
            if !rejected.is_empty() {
                self.push_toast(format!(
                    "Skipped {} unsupported file(s). Use CSV, JSON, JSON lines, Excel, or XML.",
                    rejected.len()
                ));
            }
            return;
        };
        let (accepted, extra) = if self.screen == super::Screen::Import
            && self.import.source_kind.enabled()
            && matches!(
                self.import.source_kind,
                SourceKind::Csv
                    | SourceKind::JsonLines
                    | SourceKind::Json
                    | SourceKind::Excel
                    | SourceKind::Xml
            ) {
            let current = self.import.source_kind;
            let mut kept = Vec::new();
            for path in accepted {
                if kind_for_path(&path) == Some(current) {
                    kept.push(path);
                } else {
                    rejected.push(path.display().to_string());
                }
            }
            (kept, rejected)
        } else {
            let mut kept = Vec::new();
            for path in accepted {
                if kind_for_path(&path) == Some(kind) {
                    kept.push(path);
                } else {
                    rejected.push(path.display().to_string());
                }
            }
            (kept, rejected)
        };
        if !extra.is_empty() {
            self.push_toast(format!(
                "Skipped {} file(s) that are not {}.",
                extra.len(),
                if self.screen == super::Screen::Import {
                    self.import.source_kind.label()
                } else {
                    kind.label()
                }
            ));
        }
        if accepted.is_empty() {
            return;
        }
        if self.screen == super::Screen::Import
            && matches!(
                self.import.source_kind,
                SourceKind::Csv
                    | SourceKind::JsonLines
                    | SourceKind::Json
                    | SourceKind::Excel
                    | SourceKind::Xml
            )
        {
            self.add_import_paths(accepted);
            return;
        }
        if self
            .focus_id()
            .and_then(|id| self.store.get(id))
            .is_some_and(|config| config.engine.is_redis())
        {
            self.push_toast("Import is not available for Redis connections.");
            return;
        }
        self.import.preferred_table = None;
        self.import.mappings.clear();
        self.import.files.clear();
        self.import.column_map = None;
        self.import.script.clear();
        self.import.error = None;
        self.import.source_kind = kind;
        self.import.target_connection = None;
        self.import.target_schema = self.suggested_schema();
        self.import.loaded_target = None;
        self.import.loaded_target_schema.clear();
        self.import.target_tables.clear();
        self.import.target_columns.clear();
        self.open_import();
        self.add_import_paths(accepted);
    }

    pub(super) fn paint_drop_overlay(&self, ui: &egui::Ui) {
        if !self.import.drop_hover {
            return;
        }
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(170));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Drop files to import",
            theme::semi(28.0),
            Color32::WHITE,
        );
    }

    pub(super) fn show_import(&mut self, ui: &mut egui::Ui) {
        self.ensure_target_tables();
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

        egui::Panel::bottom("import-log")
            .resizable(self.import.show_log)
            .default_size(if self.import.show_log { 160.0 } else { 32.0 })
            // Keep a few log lines visible. A 32px strip hides every message.
            .min_size(if self.import.show_log { 96.0 } else { 28.0 })
            .max_size(if self.import.show_log { 280.0 } else { 36.0 })
            .frame(
                Frame::new()
                    .fill(pal.chrome)
                    .inner_margin(Margin::symmetric(12, 6)),
            )
            .show(ui, |ui| self.log_panel(ui));

        if !self.import.script.is_empty() {
            egui::Panel::bottom("import-script")
                .resizable(true)
                .default_size(160.0)
                .min_size(100.0)
                .max_size(320.0)
                .frame(
                    Frame::new()
                        .fill(pal.chrome)
                        .inner_margin(Margin::symmetric(12, 8)),
                )
                .show(ui, |ui| self.script_panel(ui));
        }

        egui::Panel::bottom("import-preview")
            .resizable(true)
            .default_size(220.0)
            .min_size(120.0)
            .max_size(420.0)
            .frame(
                Frame::new()
                    .fill(pal.canvas)
                    .inner_margin(Margin::symmetric(12, 8)),
            )
            .show(ui, |ui| self.preview_panel(ui));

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
                // Backgrounds are reserved first, then stretched to the taller
                // card after both have laid out. Nothing is fed back into the
                // next frame, so hovering cannot grow the row.
                let painter = ui.painter().clone();
                let source_bg = painter.add(egui::Shape::Noop);
                let target_bg = painter.add(egui::Shape::Noop);
                let mut source_rect = Rect::NOTHING;
                let mut target_rect = Rect::NOTHING;
                let mut arrow_x = 0.0;
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let gap = 44.0;
                    let card_w = ((ui.available_width() - gap) * 0.5).max(240.0);
                    source_rect = ui
                        .vertical(|ui| {
                            ui.set_width(card_w);
                            self.source_card(
                                ui,
                                &mut preview,
                                &mut connect_source,
                                &mut refresh_tables,
                            );
                        })
                        .response
                        .rect;
                    let (gap_rect, _) =
                        ui.allocate_exact_size(egui::vec2(gap, 1.0), Sense::hover());
                    arrow_x = gap_rect.center().x;
                    target_rect = ui
                        .vertical(|ui| {
                            ui.set_width(card_w);
                            self.target_card(ui, &mut connect_target);
                        })
                        .response
                        .rect;
                });
                let bottom = source_rect.bottom().max(target_rect.bottom());
                let stroke = Stroke::new(1.0, pal.separator);
                for (shape, rect) in [(source_bg, source_rect), (target_bg, target_rect)] {
                    let stretched = Rect::from_min_max(rect.min, egui::pos2(rect.max.x, bottom));
                    painter.set(
                        shape,
                        egui::epaint::RectShape::new(
                            stretched,
                            CornerRadius::same(theme::RADIUS_LG),
                            pal.sidebar,
                            stroke,
                            StrokeKind::Inside,
                        ),
                    );
                }
                paint_flow_arrow(
                    ui.painter(),
                    egui::pos2(arrow_x, (source_rect.top() + bottom) * 0.5),
                    pal,
                );
                ui.add_space(14.0);
                self.mapping_grid(ui);
            });

        let ctx = ui.ctx().clone();
        self.show_column_map(&ctx);
        self.show_error_dialog(&ctx);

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
                self.import.loaded_target = None;
                self.import.loaded_target_schema.clear();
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
        self.import_log(self.import.status.clone(), false);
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
        self.import_log(format!("Finished. {}", self.import.status), failed);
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
            .filter(|row| row.included && !row.template)
            .nth(source_index)
        else {
            return;
        };
        let previous = mapping.run_status;
        let label = mapping.source_label.clone();
        let target = mapping.target_table.clone();
        let action = mapping.action;
        let log_line =
            if status != previous.unwrap_or(ImportRunStatus::Queued) || previous.is_none() {
                Some(match status {
                    ImportRunStatus::Queued => format!("Queued {label}"),
                    ImportRunStatus::Running => match action {
                        ImportAction::TruncateImport => format!("Truncating {target}"),
                        ImportAction::DropCreate => format!("Dropping and creating {target}"),
                        ImportAction::CreateOrAppend => {
                            format!("Creating {target} if it is missing, then importing {label}")
                        }
                        ImportAction::Append => format!("Appending {label} into {target}"),
                    },
                    ImportRunStatus::Done => format!("{label}: {message}"),
                    ImportRunStatus::Error => format!("{label}: {message}"),
                    ImportRunStatus::Cancelled => format!("Cancelled {label}"),
                })
            } else if status == ImportRunStatus::Running
                && !message.is_empty()
                && message != mapping.run_message
            {
                Some(format!("{label}: {message}"))
            } else {
                None
            };
        let failed = status == ImportRunStatus::Error;
        mapping.run_status = Some(status);
        mapping.rows_written = rows_written;
        if !message.is_empty() {
            mapping.run_message = message.to_string();
        }
        self.import.status = match status {
            ImportRunStatus::Queued => format!("Queued {label}"),
            ImportRunStatus::Running => {
                format!("Running {label} · {rows_written} rows written")
            }
            ImportRunStatus::Done => format!("Done {label} · {rows_written} rows"),
            ImportRunStatus::Error => format!("Error in {label}"),
            ImportRunStatus::Cancelled => "Import cancelled".into(),
        };
        self.status = self.import.status.clone();
        if let Some(line) = log_line {
            if !line.ends_with(": ") && !line.ends_with(':') {
                self.import_log(line, failed);
            }
        }
    }

    pub(super) fn import_on_failed(&mut self, request_id: u64, message: String) {
        if self.import.request != 0 && request_id != self.import.request {
            return;
        }
        self.import.busy = false;
        self.import.importing = false;
        self.import.error = Some(message.clone());
        self.import.status = message.clone();
        self.import_log(message, true);
    }

    pub(super) fn import_on_described(
        &mut self,
        request_id: u64,
        connection_id: Uuid,
        schema: &str,
        table: &str,
        columns: Vec<ColumnInfo>,
    ) {
        if self.import.describe_request != 0 && request_id != self.import.describe_request {
            return;
        }
        if self.import_target_id() != Some(connection_id) {
            return;
        }
        if !self.import.target_schema.eq_ignore_ascii_case(schema) {
            return;
        }
        self.import
            .target_columns
            .insert(table.to_ascii_lowercase(), columns.clone());
        let Some(mut draft) = self.import.column_map.clone() else {
            return;
        };
        if !draft.table.eq_ignore_ascii_case(table) {
            return;
        }
        draft.waiting = false;
        if draft.dirty {
            for row in &mut draft.rows {
                if let Some(column) = columns
                    .iter()
                    .find(|column| column.name.eq_ignore_ascii_case(row.target.trim()))
                {
                    row.type_name = column.type_name.clone();
                }
            }
        } else if let Some(mapping) = self.import.mappings.get(draft.index) {
            let source_columns = mapping.columns.clone();
            let source_rows = mapping.rows.clone();
            let types = self.inferred_types_of(&source_columns, &source_rows);
            draft.rows = default_column_map(&source_columns, &types, Some(&columns));
            draft.error = None;
        }
        self.import.column_map = Some(draft);
    }

    pub(super) fn import_note_relations(
        &mut self,
        connection_id: Uuid,
        schema: &str,
        relations: &[tablex_core::RelationInfo],
    ) {
        if self.import_target_id() == Some(connection_id)
            && self.import.target_schema.eq_ignore_ascii_case(schema)
        {
            for relation in relations {
                if relation.kind != RelationKind::Table {
                    continue;
                }
                if !self
                    .import
                    .target_tables
                    .iter()
                    .any(|name| name == &relation.name)
                {
                    self.import.target_tables.push(relation.name.clone());
                }
            }
            self.import.target_tables.sort();
        }
        let Some(source) = self.import_source_id() else {
            return;
        };
        if source != connection_id || self.import.source_kind != SourceKind::Database {
            return;
        }
        for relation in relations {
            if relation.kind != RelationKind::Table && relation.kind != RelationKind::View {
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
                    kind: relation.kind,
                    checked: relation.kind == RelationKind::Table,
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
            .iter()
            .find(|mapping| !mapping.template)
            .or_else(|| self.import.mappings.first())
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
        card(ui, |ui| {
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
                        crate::widgets::combo_select(ui, &mut kind, option, label);
                    }
                });
            if kind != self.import.source_kind {
                if kind_is_file(self.import.source_kind) || kind_is_file(kind) {
                    self.clear_import_files();
                }
                self.import.source_kind = kind;
                self.import.error = None;
            }
            ui.add_space(10.0);
            if !self.import.source_kind.enabled() {
                ui.label(
                    RichText::new(format!(
                        "{} is not in this version yet.",
                        self.import.source_kind.label()
                    ))
                    .color(pal.text_muted)
                    .size(12.5),
                );
                return;
            }
            match self.import.source_kind {
                SourceKind::Csv
                | SourceKind::JsonLines
                | SourceKind::Json
                | SourceKind::Excel
                | SourceKind::Xml => self.file_fields(ui, preview),
                SourceKind::Database => {
                    self.database_fields(ui, preview, connect_source, refresh_tables)
                }
                _ => {}
            }
        });
    }

    fn file_fields(&mut self, ui: &mut egui::Ui, preview: &mut bool) {
        let pal = theme::palette(ui.visuals().dark_mode);
        field_label(ui, "Files", pal);
        if self.import.files.is_empty() {
            ui.label(widgets::faint(
                "No files yet. Add files or drop them on the window.",
                pal,
            ));
        } else {
            let mut remove = None;
            ScrollArea::vertical()
                .id_salt("import-file-list")
                .max_height(96.0)
                .show(ui, |ui| {
                    for (index, file) in self.import.files.iter().enumerate() {
                        let path = file.origin.path().unwrap_or("").to_string();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&file.label).color(pal.text).size(13.0));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("✕")
                                        .on_hover_text(format!("Remove {path}"))
                                        .clicked()
                                    {
                                        remove = Some(index);
                                    }
                                },
                            );
                        });
                    }
                });
            if let Some(index) = remove {
                self.remove_listed_file(index);
            }
        }
        ui.add_space(6.0);
        if quiet_button(ui, Icon::Plus, "Add files…").clicked() {
            self.prompt_for(super::path_prompt::PathPurpose::ImportAdd);
        }
        ui.add_space(8.0);
        match self.import.source_kind {
            SourceKind::Json => {
                field_label(ui, "Root field", pal);
                let mut root = self.import.json_root.clone();
                ui.add(
                    egui::TextEdit::singleline(&mut root)
                        .hint_text("empty for a top-level array")
                        .desired_width(f32::INFINITY),
                );
                self.import.json_root = root;
                ui.add_space(8.0);
            }
            SourceKind::Excel => {
                field_label(ui, "Skip header rows", pal);
                ui.add(egui::DragValue::new(&mut self.import.excel_skip_rows).range(0..=100));
                ui.add_space(8.0);
            }
            SourceKind::Xml => {
                field_label(ui, "Item element", pal);
                let mut item = self.import.xml_item.clone();
                ui.add(
                    egui::TextEdit::singleline(&mut item)
                        .hint_text("row")
                        .desired_width(f32::INFINITY),
                );
                if item.trim().is_empty() {
                    item = "row".into();
                }
                self.import.xml_item = item;
                ui.add_space(8.0);
            }
            _ => {}
        }
        if self.import.source_kind == SourceKind::Csv {
            field_label(ui, "Delimiter", pal);
            let mut delimiter = self.import.delimiter;
            egui::ComboBox::from_id_salt("import-delimiter")
                .selected_text(delimiter.label())
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for option in DelimiterChoice::all() {
                        crate::widgets::combo_select(ui, &mut delimiter, option, option.label());
                    }
                });
            self.import.delimiter = delimiter;
            ui.add_space(8.0);
            ui.checkbox(&mut self.import.has_header, "Has header row");
            ui.checkbox(&mut self.import.empty_as_null, "Empty values as NULL");
            ui.checkbox(&mut self.import.trim_fields, "Trim whitespace");
        }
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
        field_label(ui, "Database", pal);
        let schemas = source_id
            .and_then(|id| self.live.get(&id))
            .map(|live| {
                live.schemas
                    .iter()
                    .map(|schema| schema.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut database = self.import.source_database.clone();
        egui::ComboBox::from_id_salt("import-source-database")
            .selected_text(if database.is_empty() {
                "All databases".to_string()
            } else {
                database.clone()
            })
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                crate::widgets::combo_select(ui, &mut database, String::new(), "All databases");
                for name in &schemas {
                    crate::widgets::combo_select(ui, &mut database, name.clone(), name);
                }
            });
        self.import.source_database = database;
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
                    if quiet_button(ui, Icon::Refresh, "Load").clicked() {
                        *refresh_tables = true;
                    }
                    if quiet_button(ui, Icon::Search, "Preview selected").clicked() {
                        *preview = true;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if quiet_button(ui, Icon::Table, "All tables").clicked() {
                        self.apply_source_buttons(SourceSelect::AllTables);
                    }
                    if quiet_button(ui, Icon::View, "All views").clicked() {
                        self.apply_source_buttons(SourceSelect::AllViews);
                    }
                    if quiet_button(ui, Icon::Trash, "Remove all").clicked() {
                        self.apply_source_buttons(SourceSelect::RemoveAll);
                    }
                });
                ui.add_space(6.0);
                let database = self.import.source_database.clone();
                let visible = self
                    .import
                    .source_tables
                    .iter()
                    .enumerate()
                    .filter(|(_, table)| {
                        database.is_empty() || table.schema.eq_ignore_ascii_case(&database)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                if visible.is_empty() {
                    ui.label(widgets::faint(
                        "Load tables and views from the source connection.",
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
                    for index in visible {
                        let table = &self.import.source_tables[index];
                        let mut label = if table.schema.is_empty()
                            || table.schema.eq_ignore_ascii_case("main")
                        {
                            table.name.clone()
                        } else {
                            format!("{}.{}", table.schema, table.name)
                        };
                        if table.kind == RelationKind::View {
                            label.push_str("  ·  view");
                        }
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
        card(ui, |ui| {
            section_title(ui, Icon::Import, "Target", pal);
            ui.add_space(8.0);
            field_label(ui, "Destination", pal);
            let mut destination = self.import.target_kind;
            egui::ComboBox::from_id_salt("import-destination")
                .selected_text(target_kind_label(destination))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    crate::widgets::combo_select(
                        ui,
                        &mut destination,
                        TargetKind::Database,
                        "Database",
                    );
                    for format in OutputFormat::all() {
                        crate::widgets::combo_select(
                            ui,
                            &mut destination,
                            TargetKind::Files(format),
                            format.label(),
                        );
                    }
                });
            if destination != self.import.target_kind {
                let previous = self.import.target_kind;
                self.import.target_kind = destination;
                self.retarget_names(previous);
            }
            ui.add_space(8.0);
            if let TargetKind::Files(_) = self.import.target_kind {
                field_label(ui, "Output folder", pal);
                let mut folder = self.import.output_dir.clone();
                ui.add(
                    egui::TextEdit::singleline(&mut folder)
                        .hint_text("Choose a folder")
                        .desired_width(f32::INFINITY),
                );
                self.import.output_dir = folder;
                ui.add_space(6.0);
                if quiet_button(ui, Icon::Import, "Browse…").clicked() {
                    self.prompt_for(super::path_prompt::PathPurpose::ImportOutput);
                }
                return;
            }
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
                let mut schema = self.import.target_schema.clone();
                ui.add(
                    egui::TextEdit::singleline(&mut schema)
                        .hint_text("main")
                        .desired_width(f32::INFINITY),
                );
                if schema != self.import.target_schema {
                    self.import.target_schema = schema;
                    self.forget_target_catalog();
                }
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
                            crate::widgets::combo_select(ui, &mut schema, name.clone(), name);
                        }
                    });
                if schema != self.import.target_schema {
                    self.import.target_schema = schema;
                    self.forget_target_catalog();
                }
            }
            ui.add_space(10.0);
            ui.checkbox(
                &mut self.import.rollback_on_error,
                "Rollback table on error",
            )
            .on_hover_text(
                "Create or append keeps existing rows. Append errors if the table is missing. Truncate and import clears rows inside the transaction (DELETE on MySQL, where TRUNCATE would commit immediately) so a failed import restores them. Drop and create cannot be undone on MySQL.",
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
                    crate::widgets::combo_select(ui, &mut picked, id, name);
                }
            });
        if source {
            if picked != self.import.source_connection {
                self.import.source_tables.clear();
                self.import.source_database.clear();
            }
            self.import.source_connection = picked;
        } else if picked != self.import.target_connection {
            self.import.target_connection = picked;
            self.forget_target_catalog();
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
        map_header(ui, pal);
        if self.import.mappings.is_empty() {
            ui.add_space(12.0);
            ui.label(widgets::faint(
                "Add files or preview a source. Each row is one file, table, or query.",
                pal,
            ));
            return;
        }
        let count = self.import.mappings.len();
        let tables = self.import.target_tables.clone();
        let mut remove_index = None;
        let mut open_map = None;
        let mut show_error = None;
        let mut describe = None;
        ScrollArea::vertical()
            .id_salt("import-map")
            .auto_shrink([false, false])
            .max_height(ui.available_height().max(80.0))
            .show(ui, |ui| {
                for index in 0..count {
                    let mut included = self.import.mappings[index].included;
                    let mut action = self.import.mappings[index].action;
                    let mut target = self.import.mappings[index].target_table.clone();
                    let before = target.clone();
                    let source = self.import.mappings[index].source_label.clone();
                    let columns_label = columns_link_text(&self.import.mappings[index]);
                    let status = status_text(&self.import.mappings[index]);
                    let status_kind = self.import.mappings[index].run_status;
                    let message = self.import.mappings[index].run_message.clone();
                    let width = ui.available_width();
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 34.0), Sense::hover());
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
                    let mut picked = None;
                    child.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.checkbox(&mut included, "");
                        if ui
                            .small_button("✕")
                            .on_hover_text("Remove this source")
                            .clicked()
                        {
                            remove_index = Some(index);
                        }
                        labeled_clip(ui, &source, 120.0, pal.text);
                        if matches!(self.import.target_kind, TargetKind::Files(_)) {
                            ui.add_sized([148.0, 22.0], egui::Label::new("Create file"));
                        } else {
                            egui::ComboBox::from_id_salt(("import-action", index))
                                .selected_text(action.label())
                                .width(148.0)
                                .show_ui(ui, |ui| {
                                    for option in ImportAction::all() {
                                        crate::widgets::combo_select(
                                            ui,
                                            &mut action,
                                            option,
                                            option.label(),
                                        );
                                    }
                                });
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut target)
                                .desired_width(120.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text(
                                    if matches!(self.import.target_kind, TargetKind::Files(_)) {
                                        "file"
                                    } else {
                                        "table"
                                    },
                                ),
                        );
                        if matches!(self.import.target_kind, TargetKind::Database) {
                            let menu =
                                ui.add_sized([22.0, 22.0], egui::Button::new("▾").frame(true));
                            egui::Popup::menu(&menu).show(|ui| {
                                ui.set_min_width(180.0);
                                if tables.is_empty() {
                                    ui.label("No tables in this schema yet");
                                }
                                for name in &tables {
                                    if ui.button(name).clicked() {
                                        picked = Some(name.clone());
                                    }
                                }
                            });
                        }
                        let preview_on = self.import.preview_index == index;
                        if ui
                            .radio(preview_on, "")
                            .on_hover_text("Show in the preview")
                            .clicked()
                        {
                            self.import.preview_index = index;
                        }
                        let status_text =
                            RichText::new(status).color(status_color(status_kind, pal));
                        let status_response = ui.add(egui::Button::new(status_text).frame(false));
                        if status_kind == Some(ImportRunStatus::Error) {
                            status_response
                                .clone()
                                .on_hover_text("Click to read the full error");
                            let pointer_down = ui.input(|input| input.pointer.primary_down());
                            if accept_import_error_click(
                                self.import.error_dialog.is_some(),
                                &mut self.import.error_dialog_block,
                                pointer_down,
                                status_response.clicked(),
                            ) {
                                show_error = Some(if message.is_empty() {
                                    "The import failed.".to_string()
                                } else {
                                    message.clone()
                                });
                            }
                        }
                        if ui.link(columns_label).clicked() {
                            open_map = Some(index);
                        }
                    });
                    if let Some(name) = picked {
                        target = name;
                        action = ImportAction::Append;
                        describe = Some(target.clone());
                    } else if target != before {
                        action = action_for_target_name(&target, &tables);
                    }
                    self.import.mappings[index].included = included;
                    self.import.mappings[index].action = action;
                    self.import.mappings[index].target_table = target;
                }
            });
        if let Some(index) = remove_index {
            self.remove_mapping(index);
        }
        if let Some(index) = open_map {
            self.open_column_map(index);
        }
        if let Some(message) = show_error {
            self.import.error_dialog = Some(message);
        }
        if let Some(table) = describe {
            self.request_target_columns(&table);
        }
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let index = self
            .import
            .preview_index
            .min(self.import.mappings.len().saturating_sub(1));
        let heading = self
            .import
            .mappings
            .get(index)
            .map(|mapping| {
                if mapping.truncated {
                    format!("Preview · {} · first 100 rows", mapping.source_label)
                } else if mapping.columns.is_empty() {
                    format!("Preview · {}", mapping.source_label)
                } else {
                    format!(
                        "Preview · {} · {} rows",
                        mapping.source_label,
                        mapping.rows.len()
                    )
                }
            })
            .unwrap_or_else(|| "Preview".to_string());
        ui.label(
            RichText::new(heading)
                .font(theme::semi(13.0))
                .color(pal.text),
        );
        ui.add_space(4.0);
        let Some(mapping) = self.import.mappings.get(index) else {
            ui.label(widgets::faint(
                "Pick a source with the preview radio to see its first 100 rows.",
                pal,
            ));
            return;
        };
        if mapping.columns.is_empty() {
            ui.label(widgets::faint("This source has not been read yet.", pal));
            return;
        }
        let result = preview_result(mapping);
        let selected = self.import.preview_selected.clone();
        let anchor = self.import.preview_anchor;
        let output = grid::data_grid(
            ui,
            PREVIEW_GRID,
            &result,
            &selected,
            anchor,
            None,
            &std::collections::HashSet::new(),
            &std::collections::HashMap::new(),
            None,
            false,
            &[],
            false,
            &[],
            &std::collections::HashSet::new(),
            None,
        );
        self.import.preview_selected = output.selected;
        self.import.preview_anchor = output.anchor;
    }

    fn log_panel(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        ui.horizontal(|ui| {
            if ui.selectable_label(self.import.show_log, "Log").clicked() {
                self.import.show_log = !self.import.show_log;
            }
            ui.label(widgets::faint(
                format!("{} lines", self.import.log.len()),
                pal,
            ));
        });
        if !self.import.show_log {
            return;
        }
        if self.import.log.is_empty() {
            ui.label(widgets::faint(
                "Start, table created, truncated, row counts, errors, and finished.",
                pal,
            ));
            return;
        }
        ScrollArea::vertical()
            .id_salt("import-log-scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in &self.import.log {
                    let color = if line.failed { pal.danger } else { pal.text };
                    ui.label(
                        RichText::new(format!("{}  {}", line.at, line.text))
                            .font(theme::mono(12.0))
                            .color(color),
                    );
                }
            });
    }

    fn show_error_dialog(&mut self, ctx: &egui::Context) {
        let Some(message) = self.import.error_dialog.clone() else {
            return;
        };
        if super::menu::consume_escape(ctx) {
            self.dismiss_import_error();
            return;
        }
        let mut open = true;
        let mut close = false;
        egui::Window::new("Import failed")
            .id(egui::Id::unique("import-failed"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .fade_out(false)
            .title_frame(theme::sheet_title_frame(ctx))
            .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.label(message);
                ui.add_space(8.0);
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        if !open || close {
            self.dismiss_import_error();
        }
    }

    pub(super) fn import_error_is_open(&self) -> bool {
        self.import.error_dialog.is_some()
    }

    fn dismiss_import_error(&mut self) {
        self.import.error_dialog = None;
        self.import.error_dialog_block = true;
    }

    fn show_column_map(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.import.column_map.clone() else {
            return;
        };
        let Some(mapping) = self.import.mappings.get(draft.index) else {
            self.import.column_map = None;
            return;
        };
        let source_label = mapping.source_label.clone();
        let source_columns = mapping.columns.clone();
        let source_rows = mapping.rows.clone();
        let mut open = true;
        let mut close = false;
        let mut ok = false;
        let mut reset = false;
        let existing_names = self
            .existing_columns_for(&draft.table)
            .map(|columns| {
                columns
                    .into_iter()
                    .map(|column| column.name)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let suggestions = if existing_names.is_empty() {
            source_columns.clone()
        } else {
            existing_names
        };
        egui::Window::new(format!("Column map · {source_label}"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .title_frame(theme::sheet_title_frame(ctx))
            .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .default_width(640.0)
            .show(ctx, |ui| {
                ui.label(widgets::faint(
                    "Unchecked columns are not inserted. Type is the inferred type, or the existing target type.",
                    theme::palette(ui.visuals().dark_mode),
                ));
                if draft.waiting {
                    ui.label("Loading target columns…");
                }
                if let Some(error) = &draft.error {
                    ui.colored_label(theme::palette(ui.visuals().dark_mode).danger, error);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    header_cell(ui, "Use", 36.0);
                    header_cell(ui, "Source column", 150.0);
                    header_cell(ui, "Target column", 170.0);
                    header_cell(ui, "Type", 140.0);
                });
                let mut remove_row = None;
                ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    for index in 0..draft.rows.len() {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut draft.rows[index].include, "").changed() {
                                draft.dirty = true;
                            }
                            let mut source = draft.rows[index].source.clone();
                            egui::ComboBox::from_id_salt(("map-source", index))
                                .selected_text(if source.is_empty() {
                                    "source".to_string()
                                } else {
                                    source.clone()
                                })
                                .width(150.0)
                                .show_ui(ui, |ui| {
                                    for name in &source_columns {
                                        crate::widgets::combo_select(ui, &mut source, name.clone(), name);
                                    }
                                });
                            if source != draft.rows[index].source {
                                draft.rows[index].source = source;
                                draft.dirty = true;
                            }
                            let mut target = draft.rows[index].target.clone();
                            ui.add(
                                egui::TextEdit::singleline(&mut target)
                                    .desired_width(110.0)
                                    .hint_text("target"),
                            );
                            let choices = target_choices(&suggestions, &target);
                            egui::ComboBox::from_id_salt(("map-target", index))
                                .selected_text("▾")
                                .width(36.0)
                                .show_ui(ui, |ui| {
                                    for name in &choices {
                                        crate::widgets::combo_select(ui, &mut target, name.clone(), name);
                                    }
                                });
                            if target != draft.rows[index].target {
                                draft.rows[index].target = target;
                                draft.dirty = true;
                                if let Some(column) = self
                                    .existing_columns_for(&draft.table)
                                    .and_then(|columns| {
                                        columns.into_iter().find(|column| {
                                            column.name.eq_ignore_ascii_case(
                                                draft.rows[index].target.trim(),
                                            )
                                        })
                                    })
                                {
                                    draft.rows[index].type_name = column.type_name;
                                }
                            }
                            let type_name = if draft.rows[index].type_name.is_empty() {
                                "—".to_string()
                            } else {
                                draft.rows[index].type_name.clone()
                            };
                            labeled_clip(
                                ui,
                                &type_name,
                                120.0,
                                theme::palette(ui.visuals().dark_mode).text_muted,
                            );
                            if ui.small_button("✕").clicked() {
                                remove_row = Some(index);
                            }
                        });
                    }
                });
                if let Some(index) = remove_row {
                    draft.rows.remove(index);
                    draft.dirty = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Add column").clicked() {
                        draft.rows.push(ColumnMapRow {
                            include: true,
                            source: String::new(),
                            target: String::new(),
                            type_name: String::new(),
                        });
                        draft.dirty = true;
                    }
                    if ui.button("Reset").clicked() {
                        reset = true;
                    }
                    if ui.button("OK").clicked() {
                        ok = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        if reset {
            let types = self.inferred_types_of(&source_columns, &source_rows);
            let existing = self.existing_columns_for(&draft.table);
            draft.waiting = self.table_known(&draft.table) && existing.is_none();
            draft.rows = default_column_map(&source_columns, &types, existing.as_deref());
            draft.error = None;
            draft.dirty = false;
        }
        if ok {
            match validate_column_map(&draft.rows) {
                Ok(()) => {
                    let count = included_column_count(&draft.rows);
                    if let Some(mapping) = self.import.mappings.get_mut(draft.index) {
                        mapping.column_map = Some(column_map_entries(&draft.rows));
                        mapping.map_rows = Some(draft.rows.clone());
                    }
                    self.import.column_map = None;
                    self.import_log(format!("Column map saved ({count} columns)."), false);
                    return;
                }
                Err(message) => draft.error = Some(message),
            }
        }
        if !open || close {
            self.import.column_map = None;
            return;
        }
        self.import.column_map = Some(draft);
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
            SourceKind::Csv
            | SourceKind::JsonLines
            | SourceKind::Json
            | SourceKind::Excel
            | SourceKind::Xml => self.preview_files(),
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
                        let mut tables = self
                            .import
                            .source_tables
                            .iter()
                            .filter(|table| table.checked && self.source_visible(table))
                            .map(|table| (table.schema.clone(), table.name.clone()))
                            .collect::<Vec<_>>();
                        // Export advanced opens with the table already in the map,
                        // before the checkbox list has been loaded.
                        if tables.is_empty() {
                            tables = self
                                .import
                                .mappings
                                .iter()
                                .filter(|row| row.included && !row.template)
                                .filter_map(|row| match &row.origin {
                                    SourceRef::Table {
                                        connection_id,
                                        schema,
                                        name,
                                    } if *connection_id == id => {
                                        Some((schema.clone(), name.clone()))
                                    }
                                    _ => None,
                                })
                                .collect();
                        }
                        if tables.is_empty() {
                            self.import.busy = false;
                            self.import.error = Some(
                                "Select at least one table or view, or load them first.".into(),
                            );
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
        if let TargetKind::Files(format) = self.import.target_kind {
            if format != OutputFormat::SqlInsert {
                self.import.script = self.file_target_note();
                self.import.error = None;
                self.import.status = "File target. Run writes one file per source.".into();
                return true;
            }
        }
        let Some(engine) = self
            .import_target_engine()
            .or(match self.import.target_kind {
                TargetKind::Files(_) => Some(tablex_core::EngineKind::Postgres),
                TargetKind::Database => None,
            })
        else {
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
        let file_target = matches!(self.import.target_kind, TargetKind::Files(_));
        let Some(id) = self.import_target_id().or(if file_target {
            Some(uuid::Uuid::nil())
        } else {
            None
        }) else {
            self.import.error = Some("Choose a target connection.".into());
            return;
        };
        if !file_target && !self.is_connected(id) {
            self.import.error = Some("Connect the target before running the import.".into());
            return;
        }
        if file_target && self.import.output_dir.trim().is_empty() {
            self.import.error = Some("Choose an output folder.".into());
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
        self.import.error_dialog = None;
        self.import.error_dialog_block = false;
        self.import.status = format!("Importing {} source(s)…", sources.len());
        let into = match self.import.target_kind {
            TargetKind::Database => self.import.target_schema.clone(),
            TargetKind::Files(format) => {
                format!("{} ({})", self.import.output_dir, format.extension())
            }
        };
        self.import_log(
            format!("Import started, {} source(s) into {into}.", sources.len()),
            false,
        );
        self.push_log(
            format!("-- import into {into} ({} source(s))", sources.len()),
            false,
        );
        match self.import.target_kind {
            TargetKind::Database => {
                self.engine.run_import(
                    request,
                    id,
                    self.import.target_schema.trim(),
                    sources,
                    self.import.rollback_on_error,
                );
            }
            TargetKind::Files(format) => {
                let sql_engine = self
                    .import_target_engine()
                    .or_else(|| {
                        self.import_source_id()
                            .and_then(|id| self.store.get(id).map(|config| config.engine))
                    })
                    .unwrap_or(tablex_core::EngineKind::Postgres);
                self.engine.run_export_files(
                    request,
                    format,
                    self.import.output_dir.trim(),
                    sql_engine,
                    sources,
                );
            }
        }
        self.request_tick();
    }

    fn import_stop(&mut self) {
        if !self.import.importing {
            return;
        }
        self.engine.cancel_import(self.import.request);
        self.import.status = "Stopping…".into();
        self.import_log("Stop requested.", false);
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

    pub(super) fn save_current_import_job(&mut self) {
        let dir = import_jobs_dir();
        let _ = std::fs::create_dir_all(&dir);
        self.prompt_for(super::path_prompt::PathPurpose::ImportJobSave);
    }

    pub(super) fn write_import_job_at(&mut self, path: PathBuf) {
        let document = self.import_document();
        match save_import_job(&path, &document) {
            Ok(()) => {
                self.import_log(format!("Saved {}", path.display()), false);
                self.push_toast(format!("Saved {}", path.display()));
            }
            Err(err) => {
                self.import.error = Some(err.to_string());
                self.push_toast(err.to_string());
            }
        }
    }

    pub(super) fn open_saved_import_job(&mut self) {
        self.prompt_for(super::path_prompt::PathPurpose::ImportJobOpen);
    }

    pub(super) fn read_import_job_at(&mut self, path: PathBuf) {
        match load_import_job(&path) {
            Ok(document) => self.apply_import_document(document),
            Err(err) => self.push_toast(err.to_string()),
        }
    }

    pub(super) fn prompt_import_file(&mut self) {
        if self.screen == super::Screen::Import {
            self.prompt_for(super::path_prompt::PathPurpose::ImportAdd);
        }
    }

    pub(super) fn import_output_dir(&self) -> String {
        self.import.output_dir.clone()
    }

    pub(super) fn set_import_output_dir(&mut self, dir: String) {
        self.import.output_dir = dir;
    }

    pub(super) fn native_import_files(&self) -> Option<Vec<PathBuf>> {
        super::files::pick_import_files(self.import.source_kind)
    }

    pub(super) fn open_connection_import(&mut self, id: uuid::Uuid) {
        if self
            .store
            .get(id)
            .is_some_and(|config| config.engine.is_redis())
        {
            self.push_toast("Import is not available for Redis connections.");
            return;
        }
        self.selected = Some(id);
        self.import.target_connection = Some(id);
        self.import.target_kind = TargetKind::Database;
        self.import.target_schema = self.schema_for(id);
        self.import.preferred_table = None;
        self.import.loaded_target = None;
        self.open_import();
    }

    pub(super) fn open_connection_export(&mut self, id: uuid::Uuid) {
        if self
            .store
            .get(id)
            .is_some_and(|config| config.engine.is_redis())
        {
            self.push_toast("Export is not available for Redis connections.");
            return;
        }
        self.selected = Some(id);
        self.import.source_kind = SourceKind::Database;
        self.import.source_connection = Some(id);
        self.import.source_database.clear();
        self.import.db_mode = DbMode::Tables;
        self.import.preferred_table = None;
        self.open_import();
    }

    pub(super) fn open_table_export(
        &mut self,
        connection_id: uuid::Uuid,
        schema: &str,
        name: &str,
    ) {
        self.selected = Some(connection_id);
        self.import.source_kind = SourceKind::Database;
        self.import.source_connection = Some(connection_id);
        self.import.source_database = schema.to_string();
        self.import.db_mode = DbMode::Tables;
        self.import.preferred_table = None;
        self.import.files.clear();
        self.import.mappings.clear();
        self.import.column_map = None;
        let origin = SourceRef::Table {
            connection_id,
            schema: schema.to_string(),
            name: name.to_string(),
        };
        self.import.mappings.push(UiMapping {
            source_label: name.to_string(),
            action: ImportAction::CreateOrAppend,
            target_table: self.default_target_name(name),
            columns: Vec::new(),
            rows: Vec::new(),
            truncated: false,
            included: true,
            origin,
            run_status: None,
            rows_written: 0,
            run_message: String::new(),
            column_map: None,
            map_rows: None,
            template: false,
        });
        self.open_import();
        if self.is_connected(connection_id) {
            self.import_preview();
        }
    }

    fn import_document(&mut self) -> ImportJobDocument {
        self.sync_file_origins();
        let target = match self.import.target_kind {
            TargetKind::Database => SavedTarget::Database {
                connection_id: self.import.target_connection,
                schema: self.import.target_schema.clone(),
            },
            TargetKind::Files(format) => SavedTarget::Files {
                format,
                directory: self.import.output_dir.clone(),
            },
        };
        ImportJobDocument {
            version: 1,
            source_kind: self.import.source_kind,
            delimiter: self.import.delimiter.byte(),
            has_header: self.import.has_header,
            empty_as_null: self.import.empty_as_null,
            trim_fields: self.import.trim_fields,
            infer_types: self.import.infer_types,
            rollback_on_error: self.import.rollback_on_error,
            json_root: self.import.json_root.clone(),
            excel_skip_rows: self.import.excel_skip_rows,
            xml_item: self.import.xml_item.clone(),
            target,
            sources: self
                .import
                .mappings
                .iter()
                .filter(|row| !row.template)
                .map(|row| SavedImportSource {
                    label: row.source_label.clone(),
                    target_table: row.target_table.clone(),
                    action: row.action,
                    included: row.included,
                    origin: row.origin.clone(),
                    columns: row.columns.clone(),
                    column_map: row.column_map.clone(),
                })
                .collect(),
        }
    }

    fn apply_import_document(&mut self, document: ImportJobDocument) {
        self.import.source_kind = document.source_kind;
        self.import.delimiter = DelimiterChoice::from_byte(document.delimiter);
        self.import.has_header = document.has_header;
        self.import.empty_as_null = document.empty_as_null;
        self.import.trim_fields = document.trim_fields;
        self.import.infer_types = document.infer_types;
        self.import.rollback_on_error = document.rollback_on_error;
        self.import.json_root = document.json_root;
        self.import.excel_skip_rows = document.excel_skip_rows;
        self.import.xml_item = if document.xml_item.trim().is_empty() {
            "row".into()
        } else {
            document.xml_item
        };
        match document.target {
            SavedTarget::Database {
                connection_id,
                schema,
            } => {
                self.import.target_kind = TargetKind::Database;
                self.import.target_connection = connection_id;
                if !schema.trim().is_empty() {
                    self.import.target_schema = schema;
                }
            }
            SavedTarget::Files { format, directory } => {
                self.import.target_kind = TargetKind::Files(format);
                self.import.output_dir = directory;
            }
        }
        self.import.files.clear();
        self.import.mappings.clear();
        self.import.column_map = None;
        self.import.script.clear();
        self.import.error = None;
        self.import.preferred_table = None;
        for source in document.sources {
            if source.origin.path().is_some() {
                self.import.files.push(ListedFile {
                    label: source.label.clone(),
                    origin: source.origin.clone(),
                });
            }
            self.import.mappings.push(UiMapping {
                source_label: source.label,
                action: source.action,
                target_table: source.target_table,
                columns: source.columns,
                rows: Vec::new(),
                truncated: false,
                included: source.included,
                origin: source.origin,
                run_status: None,
                rows_written: 0,
                run_message: String::new(),
                column_map: source.column_map,
                map_rows: None,
                template: false,
            });
        }
        self.open_import();
        if kind_is_file(self.import.source_kind) && !self.import.files.is_empty() {
            self.preview_files();
        }
        self.import_log("Opened import job.", false);
    }

    fn schema_for(&self, id: uuid::Uuid) -> String {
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
            tablex_core::EngineKind::Redis => "db0".into(),
        }
    }

    fn import_sources(&self) -> Vec<ImportSourceSpec> {
        self.import
            .mappings
            .iter()
            .filter(|row| row.included && !row.template)
            .map(|row| ImportSourceSpec {
                label: row.source_label.clone(),
                source: self.live_origin(&row.origin),
                target_table: row.target_table.clone(),
                action: row.action,
                column_map: row.column_map.clone(),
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
        let mut schemas = self
            .live
            .get(&id)
            .map(|live| {
                live.schemas
                    .iter()
                    .map(|schema| schema.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !self.import.source_database.trim().is_empty() {
            schemas
                .retain(|schema| schema.eq_ignore_ascii_case(self.import.source_database.trim()));
        }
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
        self.import.status = "Loading tables and views…".into();
        self.request_tick();
    }

    fn apply_sheets(&mut self, sheets: Vec<ParsedSheet>) {
        let origins = std::mem::take(&mut self.import.pending_origins);
        for (index, sheet) in sheets.into_iter().enumerate() {
            let origin = origins.get(index).cloned().unwrap_or(SourceRef::Csv {
                path: String::new(),
            });
            if let Some(row) = self
                .import
                .mappings
                .iter_mut()
                .find(|row| row.origin == origin)
            {
                let columns_changed = row.columns != sheet.columns;
                row.source_label = sheet.source_label;
                row.columns = sheet.columns;
                row.rows = sheet.rows;
                row.truncated = sheet.truncated;
                row.template = false;
                if columns_changed {
                    row.column_map = None;
                    row.map_rows = None;
                }
                continue;
            }
            if let Some(row) = self.import.mappings.iter_mut().find(|row| row.template) {
                row.template = false;
                row.source_label = sheet.source_label;
                row.columns = sheet.columns;
                row.rows = sheet.rows;
                row.truncated = sheet.truncated;
                row.origin = origin;
                continue;
            }
            let forced = index == 0
                && self
                    .import
                    .preferred_table
                    .as_ref()
                    .is_some_and(|name| !name.trim().is_empty())
                && self.import.mappings.is_empty();
            let target_table = if forced {
                self.import.preferred_table.clone().unwrap_or_default()
            } else {
                self.default_target_name(&sheet.source_label)
            };
            self.import.mappings.push(UiMapping {
                source_label: sheet.source_label,
                action: if forced {
                    ImportAction::Append
                } else {
                    ImportAction::CreateOrAppend
                },
                target_table,
                columns: sheet.columns,
                rows: sheet.rows,
                truncated: sheet.truncated,
                included: true,
                origin,
                run_status: None,
                rows_written: 0,
                run_message: String::new(),
                column_map: None,
                map_rows: None,
                template: false,
            });
        }
        if self.import.preview_index >= self.import.mappings.len() {
            self.import.preview_index = 0;
        }
    }

    fn mappings_for_script(&self) -> Vec<TableMapping> {
        self.import
            .mappings
            .iter()
            .filter(|row| row.included && !row.template && !row.columns.is_empty())
            .map(|row| TableMapping {
                source_label: row.source_label.clone(),
                action: row.action,
                target_table: row.target_table.clone(),
                columns: row.columns.clone(),
                rows: row.rows.clone(),
                infer_types: self.import.infer_types,
                truncated: row.truncated,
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

    fn ensure_import_template(&mut self) {
        let Some(table) = self.import.preferred_table.clone() else {
            return;
        };
        if let Some(row) = self.import.mappings.iter_mut().find(|row| row.template) {
            row.target_table = table;
            row.action = ImportAction::Append;
            return;
        }
        self.import.mappings.insert(0, template_mapping(&table));
    }

    pub(super) fn add_import_paths(&mut self, paths: Vec<PathBuf>) {
        if self.import.delimiter == DelimiterChoice::Auto
            && paths.iter().any(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("tsv"))
            })
        {
            self.import.delimiter = DelimiterChoice::Tab;
        }
        let kind = self.import.source_kind;
        let mut added = false;
        for path in paths {
            if kind_for_path(&path) != Some(kind) {
                continue;
            }
            let sheets = if kind == SourceKind::Excel {
                match excel_sheet_names(&path) {
                    Ok(sheets) => sheets,
                    Err(err) => {
                        self.import.error = Some(err.to_string());
                        continue;
                    }
                }
            } else {
                vec![String::new()]
            };
            for sheet in sheets {
                let origin = self.origin_for(&path, &sheet);
                if self.import.files.iter().any(|file| file.origin == origin) {
                    continue;
                }
                let label = match &origin {
                    SourceRef::Excel { sheet, .. } => {
                        format!("{} · {sheet}", file_stem_label(&path))
                    }
                    _ => file_stem_label(&path),
                };
                self.import.files.push(ListedFile {
                    label: label.clone(),
                    origin: origin.clone(),
                });
                let target = self.default_target_name(&label);
                if let Some(row) = self.import.mappings.iter_mut().find(|row| row.template) {
                    row.template = false;
                    row.source_label = label;
                    row.origin = origin;
                    row.target_table = target;
                    row.included = true;
                } else {
                    self.import
                        .mappings
                        .push(new_file_mapping(label, target, origin));
                }
                added = true;
            }
        }
        if added {
            self.preview_files();
        }
    }

    fn origin_for(&self, path: &std::path::Path, sheet: &str) -> SourceRef {
        let text = path.display().to_string();
        match self.import.source_kind {
            SourceKind::JsonLines => SourceRef::JsonLines { path: text },
            SourceKind::Json => SourceRef::Json {
                path: text,
                root: self.import.json_root.clone(),
            },
            SourceKind::Excel => SourceRef::Excel {
                path: text,
                sheet: sheet.to_string(),
                skip_rows: self.import.excel_skip_rows,
            },
            SourceKind::Xml => SourceRef::Xml {
                path: text,
                item: self.import.xml_item.clone(),
            },
            _ => SourceRef::Csv { path: text },
        }
    }

    fn live_origin(&self, origin: &SourceRef) -> SourceRef {
        match origin.clone() {
            SourceRef::Json { path, .. } => SourceRef::Json {
                path,
                root: self.import.json_root.clone(),
            },
            SourceRef::Excel { path, sheet, .. } => SourceRef::Excel {
                path,
                sheet,
                skip_rows: self.import.excel_skip_rows,
            },
            SourceRef::Xml { path, .. } => SourceRef::Xml {
                path,
                item: self.import.xml_item.clone(),
            },
            other => other,
        }
    }

    fn preview_files(&mut self) {
        self.sync_file_origins();
        let sources = self
            .import
            .files
            .iter()
            .map(|file| file.origin.clone())
            .collect::<Vec<_>>();
        if sources.is_empty() {
            self.import.error = Some("Add at least one file.".into());
            return;
        }
        let request = self.alloc_request();
        self.import.request = request;
        self.import.busy = true;
        self.import.pending_origins = sources.clone();
        self.import.status = "Reading files…".into();
        self.engine
            .preview_sources(request, sources, self.csv_options());
        self.request_tick();
    }

    fn sync_file_origins(&mut self) {
        let root = self.import.json_root.clone();
        let skip = self.import.excel_skip_rows;
        let item = self.import.xml_item.clone();
        let refresh = |origin: &SourceRef| match origin.clone() {
            SourceRef::Json { path, .. } => SourceRef::Json {
                path,
                root: root.clone(),
            },
            SourceRef::Excel { path, sheet, .. } => SourceRef::Excel {
                path,
                sheet,
                skip_rows: skip,
            },
            SourceRef::Xml { path, .. } => SourceRef::Xml {
                path,
                item: item.clone(),
            },
            other => other,
        };
        for file in &mut self.import.files {
            file.origin = refresh(&file.origin);
        }
        for row in &mut self.import.mappings {
            row.origin = refresh(&row.origin);
        }
    }

    fn remove_listed_file(&mut self, index: usize) {
        let Some(file) = self.import.files.get(index).cloned() else {
            return;
        };
        self.import.files.remove(index);
        if let Some(pos) = self
            .import
            .mappings
            .iter()
            .position(|row| row.origin == file.origin)
        {
            self.remove_mapping(pos);
        }
    }

    fn clear_import_files(&mut self) {
        self.import.files.clear();
        self.import
            .mappings
            .retain(|row| row.template || row.origin.path().is_none());
    }

    fn default_target_name(&self, label: &str) -> String {
        match self.import.target_kind {
            TargetKind::Database => fallback_table_name(label),
            TargetKind::Files(format) => default_output_name(label, format),
        }
    }

    fn retarget_names(&mut self, previous: TargetKind) {
        let next = self.import.target_kind;
        for row in &mut self.import.mappings {
            if row.template {
                continue;
            }
            let old = match previous {
                TargetKind::Database => fallback_table_name(&row.source_label),
                TargetKind::Files(format) => default_output_name(&row.source_label, format),
            };
            if row.target_table == old || row.target_table.is_empty() {
                row.target_table = match next {
                    TargetKind::Database => fallback_table_name(&row.source_label),
                    TargetKind::Files(format) => default_output_name(&row.source_label, format),
                };
            }
        }
    }

    fn file_target_note(&self) -> String {
        let TargetKind::Files(format) = self.import.target_kind else {
            return String::new();
        };
        let mut lines = vec![format!(
            "-- File target ({}). Run writes one file per included source.",
            format.label()
        )];
        for row in self
            .import
            .mappings
            .iter()
            .filter(|row| row.included && !row.template)
        {
            if row.truncated {
                lines.push(format!(
                    "-- {} preview is truncated to the first 100 rows",
                    row.source_label
                ));
            }
            lines.push(format!(
                "-- {}",
                std::path::Path::new(self.import.output_dir.trim())
                    .join(&row.target_table)
                    .display()
            ));
        }
        lines.join("\n")
    }

    fn remove_mapping(&mut self, index: usize) {
        let Some(row) = self.import.mappings.get(index) else {
            return;
        };
        let origin = row.origin.clone();
        self.import.files.retain(|file| file.origin != origin);
        self.import.mappings.remove(index);
        if self.import.mappings.is_empty() {
            self.import.preview_index = 0;
        } else if self.import.preview_index >= self.import.mappings.len() {
            self.import.preview_index = self.import.mappings.len() - 1;
        }
        if self
            .import
            .column_map
            .as_ref()
            .is_some_and(|draft| draft.index == index)
        {
            self.import.column_map = None;
        } else if let Some(draft) = self.import.column_map.as_mut() {
            if draft.index > index {
                draft.index -= 1;
            }
        }
    }

    fn apply_source_buttons(&mut self, select: SourceSelect) {
        let database = self.import.source_database.clone();
        let mut listed = self
            .import
            .source_tables
            .iter()
            .map(|table| ListedSource {
                schema: table.schema.clone(),
                name: table.name.clone(),
                kind: table.kind,
                checked: table.checked,
            })
            .collect::<Vec<_>>();
        let filter = if database.trim().is_empty() {
            None
        } else {
            Some(database.as_str())
        };
        apply_source_select(&mut listed, select, filter);
        for (table, listed) in self.import.source_tables.iter_mut().zip(listed) {
            table.checked = listed.checked;
        }
    }

    fn source_visible(&self, table: &SourceTable) -> bool {
        self.import.source_database.trim().is_empty()
            || table
                .schema
                .eq_ignore_ascii_case(self.import.source_database.trim())
    }

    fn forget_target_catalog(&mut self) {
        self.import.target_tables.clear();
        self.import.target_columns.clear();
        self.import.loaded_target = None;
        self.import.loaded_target_schema.clear();
    }

    fn ensure_target_tables(&mut self) {
        let Some(id) = self.import_target_id() else {
            return;
        };
        if !self.is_connected(id) {
            return;
        }
        let schema = self.import.target_schema.trim().to_string();
        if schema.is_empty() {
            return;
        }
        if self.import.loaded_target == Some(id) && self.import.loaded_target_schema == schema {
            return;
        }
        if let Some(relations) = self.live.get(&id).and_then(|live| {
            live.schemas
                .iter()
                .find(|node| node.name == schema)
                .and_then(|node| node.relations.clone())
        }) {
            self.import_note_relations(id, &schema, &relations);
            self.import.loaded_target = Some(id);
            self.import.loaded_target_schema = schema;
            return;
        }
        self.load_schema(id, &schema);
        self.import.loaded_target = Some(id);
        self.import.loaded_target_schema = schema;
    }

    fn open_column_map(&mut self, index: usize) {
        let (table, columns, rows, saved, template) = {
            let Some(mapping) = self.import.mappings.get(index) else {
                return;
            };
            (
                mapping.target_table.clone(),
                mapping.columns.clone(),
                mapping.rows.clone(),
                mapping.map_rows.clone(),
                mapping.template,
            )
        };
        if template || columns.is_empty() {
            self.import.error = Some("Preview this source before mapping columns.".into());
            return;
        }
        let known = self.table_known(&table);
        let cached = self.existing_columns_for(&table);
        let types = self.inferred_types_of(&columns, &rows);
        let waiting = known && cached.is_none() && saved.is_none();
        let map_rows = if let Some(saved) = saved.clone() {
            saved
        } else {
            default_column_map(&columns, &types, cached.as_deref())
        };
        self.import.column_map = Some(ColumnMapDraft {
            index,
            table: table.clone(),
            rows: map_rows,
            error: None,
            dirty: saved.is_some(),
            waiting,
        });
        if known && cached.is_none() {
            self.request_target_columns(&table);
        }
    }

    fn request_target_columns(&mut self, table: &str) {
        let Some(id) = self.import_target_id() else {
            return;
        };
        if !self.is_connected(id) {
            return;
        }
        let Some(real) = self
            .import
            .target_tables
            .iter()
            .find(|name| name.eq_ignore_ascii_case(table.trim()))
            .cloned()
        else {
            return;
        };
        if self
            .import
            .target_columns
            .contains_key(&real.to_ascii_lowercase())
        {
            return;
        }
        let request = self.alloc_request();
        self.import.describe_request = request;
        let schema = self.import.target_schema.trim().to_string();
        self.engine.describe_table(request, id, schema, real);
        self.request_tick();
    }

    fn table_known(&self, table: &str) -> bool {
        self.import
            .target_tables
            .iter()
            .any(|name| name.eq_ignore_ascii_case(table.trim()))
    }

    fn existing_columns_for(&self, table: &str) -> Option<Vec<ColumnInfo>> {
        if !self.table_known(table) {
            return None;
        }
        self.import
            .target_columns
            .get(&table.trim().to_ascii_lowercase())
            .cloned()
    }

    fn inferred_types_of(&self, columns: &[String], rows: &[Vec<Option<String>>]) -> Vec<String> {
        let engine = self
            .import_target_engine()
            .unwrap_or(tablex_core::EngineKind::Sqlite);
        let infer = self.import.infer_types;
        columns
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let samples = rows
                    .iter()
                    .filter_map(|row| row.get(index))
                    .filter_map(|cell| cell.as_deref());
                tablex_core::infer_column_type(engine, infer, samples)
            })
            .collect()
    }

    fn import_log(&mut self, text: impl Into<String>, failed: bool) {
        let text = text.into();
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.import.log.push(ImportLogLine {
            at: clock_now(),
            text: text.to_string(),
            failed,
        });
        if self.import.log.len() > 400 {
            let extra = self.import.log.len() - 400;
            self.import.log.drain(0..extra);
        }
    }
}

fn kind_is_file(kind: SourceKind) -> bool {
    matches!(
        kind,
        SourceKind::Csv
            | SourceKind::JsonLines
            | SourceKind::Json
            | SourceKind::Excel
            | SourceKind::Xml
    )
}

fn target_kind_label(kind: TargetKind) -> String {
    match kind {
        TargetKind::Database => "Database".into(),
        TargetKind::Files(format) => format.label().into(),
    }
}

fn template_mapping(table: &str) -> UiMapping {
    UiMapping {
        source_label: "(add a file)".into(),
        action: ImportAction::Append,
        target_table: table.to_string(),
        columns: Vec::new(),
        rows: Vec::new(),
        truncated: false,
        included: true,
        origin: SourceRef::Csv {
            path: String::new(),
        },
        run_status: None,
        rows_written: 0,
        run_message: String::new(),
        column_map: None,
        map_rows: None,
        template: true,
    }
}

fn new_file_mapping(stem: String, target: String, origin: SourceRef) -> UiMapping {
    UiMapping {
        target_table: target,
        source_label: stem,
        action: ImportAction::CreateOrAppend,
        columns: Vec::new(),
        rows: Vec::new(),
        truncated: false,
        included: true,
        origin,
        run_status: None,
        rows_written: 0,
        run_message: String::new(),
        column_map: None,
        map_rows: None,
        template: false,
    }
}

fn preview_result(mapping: &UiMapping) -> ResultSet {
    ResultSet {
        columns: mapping
            .columns
            .iter()
            .map(|name| ColumnInfo {
                name: name.clone(),
                type_name: String::new(),
            })
            .collect(),
        rows: mapping
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| match cell {
                        Some(text) => CellValue::Text(text.clone()),
                        None => CellValue::Null,
                    })
                    .collect()
            })
            .collect(),
        truncated: mapping.truncated,
    }
}

fn columns_link_text(mapping: &UiMapping) -> String {
    match &mapping.map_rows {
        Some(rows) => format!("({} columns)", included_column_count(rows)),
        None => "(copy from source)".into(),
    }
}

fn target_choices(suggestions: &[String], current: &str) -> Vec<String> {
    let mut choices = suggestions.to_vec();
    let current = current.trim();
    if !current.is_empty()
        && !choices
            .iter()
            .any(|name| name.eq_ignore_ascii_case(current))
    {
        choices.insert(0, current.to_string());
    }
    choices
}

/// The status row sits under the dialog. A click that closes the dialog must
/// not open it again, including the release on the following frame.
pub(super) fn accept_import_error_click(
    dialog_open: bool,
    block: &mut bool,
    pointer_down: bool,
    clicked: bool,
) -> bool {
    if dialog_open || *block {
        *block = pointer_down;
        return false;
    }
    clicked
}

fn status_text(mapping: &UiMapping) -> String {
    match mapping.run_status {
        None => "—".into(),
        Some(ImportRunStatus::Queued) => "Queued".into(),
        Some(ImportRunStatus::Running) => format!("Running · {} written", mapping.rows_written),
        Some(ImportRunStatus::Done) => format!("Done · {} rows", mapping.rows_written),
        Some(ImportRunStatus::Error) => "Error".into(),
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

fn clock_now() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let tod = dur.as_secs() % 86_400;
    format!("{:02}:{:02}:{:02}", tod / 3600, (tod % 3600) / 60, tod % 60)
}

/// Inner padding for an import card. The fill and border are painted by the
/// row so both cards share one height.
fn card(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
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

fn map_header(ui: &mut egui::Ui, pal: Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, pal.header);
    let labels = [
        (8.0, ""),
        (150.0, "Source"),
        (156.0, "Action"),
        (150.0, "Target"),
        (70.0, "Preview"),
        (120.0, "Status"),
        (120.0, "Columns"),
    ];
    let mut x = rect.left() + 8.0;
    for (width, label) in labels {
        ui.painter().text(
            egui::pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::semi(11.5),
            pal.text_muted,
        );
        x += width;
    }
}

fn header_cell(ui: &mut egui::Ui, text: &str, width: f32) {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 18.0), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        text,
        theme::semi(11.5),
        pal.text_muted,
    );
}

fn labeled_clip(ui: &mut egui::Ui, text: &str, width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width.max(24.0), 22.0), Sense::hover());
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

#[cfg(test)]
mod tests {
    use super::accept_import_error_click;

    #[test]
    fn closing_the_failure_dialog_does_not_reopen_it() {
        let mut block = false;
        assert!(accept_import_error_click(false, &mut block, false, true));
        assert!(!block);

        assert!(!accept_import_error_click(true, &mut block, true, true));
        assert!(block);

        block = true;
        assert!(!accept_import_error_click(false, &mut block, false, true));
        assert!(!block);

        assert!(accept_import_error_click(false, &mut block, false, true));
    }
}
