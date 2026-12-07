//! Export dialog and SQL dump import for the sidebar and File menus.

use std::path::PathBuf;

use eframe::egui;
use tablex_core::{qualified_name, quote_ident, EngineKind, RelationKind, ResultSet, SqlPiece};

use super::scripts::{self, ColumnDef, CsvOptions};
use super::{ExportFileKind, SideKind, TableXApp};

pub(super) struct ExportPick {
    pub schema: String,
    pub name: String,
    pub selected: bool,
}

pub(super) struct ExportDialog {
    pub connection_id: uuid::Uuid,
    pub engine: EngineKind,
    pub tables: Vec<ExportPick>,
    pub column_mode: bool,
    pub columns: Vec<(String, bool)>,
    pub columns_ready: bool,
    pub format: ExportFileKind,
    pub header: bool,
    pub delimiter: String,
    pub null_as: String,
    pub include_structure: bool,
    pub include_data: bool,
    pub output: String,
    pub busy: bool,
    pub status: String,
}

pub(super) struct ExportTarget {
    pub schema: String,
    pub name: String,
    pub path: PathBuf,
    pub columns: Option<Vec<String>>,
    pub data: Option<ResultSet>,
    pub defs: Option<Vec<ColumnDef>>,
    pub need_data: bool,
    pub need_defs: bool,
    pub truncated: bool,
}

pub(super) struct ExportRun {
    pub connection_id: uuid::Uuid,
    pub engine: EngineKind,
    pub format: ExportFileKind,
    pub header: bool,
    pub delimiter: String,
    pub null_as: String,
    pub include_structure: bool,
    pub include_data: bool,
    pub pending: usize,
    pub total: usize,
    pub in_flight: usize,
    pub queue: std::collections::VecDeque<(String, SideKind, u64)>,
    pub failed: Option<String>,
    pub targets: Vec<ExportTarget>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DumpPhase {
    Begin,
    Body,
    Commit,
    Rollback,
    Failed,
    /// Held only while a headless run is capturing the finished window.
    Done,
}

pub(super) struct DumpImport {
    pub connection_id: uuid::Uuid,
    pub path: String,
    pub pieces: Vec<SqlPiece>,
    pub index: usize,
    pub phase: DumpPhase,
    /// True when TableX opened the transaction. Dumps that already BEGIN/COMMIT run as written.
    pub wrapped: bool,
    pub cancel: bool,
    pub error: Option<String>,
    pub in_flight: u64,
    /// The person closed the window. Late rollback must not paint it again.
    pub dismissed: bool,
}

impl TableXApp {
    pub(super) fn open_export_from_menu(&mut self, column_mode: bool) {
        let preset = self.active_table_index().map(|index| {
            (
                self.tabs[index].schema.clone(),
                self.tabs[index].table.clone(),
            )
        });
        self.open_export_dialog(preset, column_mode);
    }

    pub(super) fn open_export_dialog(
        &mut self,
        preset: Option<(String, String)>,
        column_mode: bool,
    ) {
        let Some(connection_id) = self.focus_id().filter(|id| self.is_connected(*id)) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        if column_mode && preset.is_none() {
            self.push_toast("Open a table first.");
            return;
        }
        let Some(engine) = self.engine_of(connection_id) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        let tables = self.export_picks(connection_id, preset.as_ref(), column_mode);
        let mut dialog = ExportDialog {
            connection_id,
            engine,
            tables,
            column_mode,
            columns: Vec::new(),
            columns_ready: !column_mode,
            format: ExportFileKind::Csv,
            header: true,
            delimiter: ",".into(),
            null_as: "NULL".into(),
            include_structure: true,
            include_data: true,
            output: String::new(),
            busy: false,
            status: String::new(),
        };
        if column_mode {
            if let Some((schema, table)) = preset {
                if let Ok(sql) = scripts::column_catalog_sql(engine, &schema, &table) {
                    self.run_side(connection_id, sql, SideKind::ExportColumns, 500);
                    dialog.status = "Reading columns…".into();
                }
            }
        }
        self.export_dialog = Some(dialog);
    }

    fn export_picks(
        &self,
        connection_id: uuid::Uuid,
        preset: Option<&(String, String)>,
        column_mode: bool,
    ) -> Vec<ExportPick> {
        let Some(live) = self.live.get(&connection_id) else {
            return Vec::new();
        };
        let mut picks = Vec::new();
        for schema in &live.schemas {
            let Some(relations) = &schema.relations else {
                continue;
            };
            for relation in relations {
                let is_target = preset.as_ref().is_some_and(|(schema_name, table)| {
                    schema_name == &schema.name && table == &relation.name
                });
                if relation.kind != RelationKind::Table && !is_target {
                    continue;
                }
                if column_mode
                    && preset.is_some_and(|(schema_name, table)| {
                        schema_name != &schema.name || table != &relation.name
                    })
                {
                    continue;
                }
                let selected = is_target;
                picks.push(ExportPick {
                    schema: schema.name.clone(),
                    name: relation.name.clone(),
                    selected,
                });
            }
        }
        picks
    }

    pub(super) fn show_export_dialog(&mut self, ctx: &egui::Context) {
        if self.export_dialog.is_none() {
            return;
        }
        if super::menu::consume_escape(ctx) {
            self.export_dialog = None;
            return;
        }
        let mut open = true;
        let mut close = false;
        let mut browse = false;
        let mut go = false;
        let mut format_changed = false;
        egui::Window::new("Export")
            .id(egui::Id::unique("export-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(480.0)
            .min_width(440.0)
            .max_width(640.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(crate::theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let Some(dialog) = self.export_dialog.as_mut() else {
                    return;
                };
                let busy = dialog.busy;
                let pal = crate::theme::palette(ui.visuals().dark_mode);
                ui.set_min_width(460.0);
                ui.set_max_width(560.0);
                ui.spacing_mut().item_spacing.y = 6.0;

                let list_frame = || {
                    egui::Frame::new()
                        .fill(pal.canvas)
                        .stroke(egui::Stroke::new(1.0, pal.separator))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                };

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(if dialog.column_mode {
                            "Table"
                        } else {
                            "Choose tables"
                        })
                        .font(crate::theme::semi(12.5))
                        .color(pal.text_muted),
                    );
                    if !dialog.column_mode && !dialog.tables.is_empty() {
                        let selected_count = dialog.tables.iter().filter(|t| t.selected).count();
                        let total = dialog.tables.len();
                        let mut select_all = selected_count == total;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled_ui(!busy, |ui| {
                                if ui
                                    .checkbox(
                                        &mut select_all,
                                        format!("Select all ({selected_count}/{total})"),
                                    )
                                    .changed()
                                {
                                    for table in &mut dialog.tables {
                                        table.selected = select_all;
                                    }
                                }
                            });
                        });
                    }
                });
                list_frame().show(ui, |ui| {
                    if dialog.tables.is_empty() {
                        ui.label(
                            egui::RichText::new("No tables are loaded yet.")
                                .color(pal.text_faint)
                                .size(12.5),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("export-tables")
                            .max_height(168.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for table in &mut dialog.tables {
                                    let label = if table.schema.is_empty()
                                        || table.schema.eq_ignore_ascii_case("main")
                                    {
                                        table.name.clone()
                                    } else {
                                        format!("{}.{}", table.schema, table.name)
                                    };
                                    ui.add_enabled_ui(!busy, |ui| {
                                        ui.checkbox(&mut table.selected, label);
                                    });
                                }
                            });
                    }
                });

                if dialog.column_mode {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Columns")
                                .font(crate::theme::semi(12.5))
                                .color(pal.text_muted),
                        );
                        if !dialog.columns.is_empty() {
                            let selected_count =
                                dialog.columns.iter().filter(|(_, on)| *on).count();
                            let total = dialog.columns.len();
                            let mut select_all = selected_count == total;
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_enabled_ui(!busy, |ui| {
                                        if ui
                                            .checkbox(
                                                &mut select_all,
                                                format!("Select all ({selected_count}/{total})"),
                                            )
                                            .changed()
                                        {
                                            for (_, on) in &mut dialog.columns {
                                                *on = select_all;
                                            }
                                        }
                                    });
                                },
                            );
                        }
                    });
                    list_frame().show(ui, |ui| {
                        if !dialog.columns_ready {
                            ui.label(
                                egui::RichText::new("Reading columns…")
                                    .color(pal.text_faint)
                                    .size(12.5),
                            );
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("export-columns")
                                .max_height(136.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for (name, on) in &mut dialog.columns {
                                        ui.add_enabled_ui(!busy, |ui| {
                                            ui.checkbox(on, name.as_str());
                                        });
                                    }
                                });
                        }
                    });
                }

                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Format")
                        .font(crate::theme::semi(12.5))
                        .color(pal.text_muted),
                );
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        if ui
                            .radio_value(&mut dialog.format, ExportFileKind::Csv, "CSV")
                            .changed()
                        {
                            format_changed = true;
                        }
                        if ui
                            .radio_value(&mut dialog.format, ExportFileKind::Json, "JSON")
                            .changed()
                        {
                            format_changed = true;
                        }
                        if ui
                            .radio_value(&mut dialog.format, ExportFileKind::Excel, "Excel (.xlsx)")
                            .changed()
                        {
                            format_changed = true;
                        }
                        if ui
                            .radio_value(&mut dialog.format, ExportFileKind::Sql, "SQL")
                            .changed()
                        {
                            format_changed = true;
                        }
                    });
                });

                ui.add_space(2.0);
                ui.add_enabled_ui(!busy, |ui| {
                    match dialog.format {
                        ExportFileKind::Csv => {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut dialog.header, "Header row");
                                ui.add_space(12.0);
                                ui.label("Delimiter");
                                ui.add(
                                    egui::TextEdit::singleline(&mut dialog.delimiter)
                                        .desired_width(44.0),
                                );
                                ui.add_space(8.0);
                                ui.label("NULL as");
                                ui.add(
                                    egui::TextEdit::singleline(&mut dialog.null_as)
                                        .desired_width(76.0),
                                );
                            });
                        }
                        ExportFileKind::Json => {
                            ui.horizontal(|ui| {
                                ui.label("NULL as");
                                ui.add(
                                    egui::TextEdit::singleline(&mut dialog.null_as)
                                        .desired_width(80.0),
                                );
                            });
                        }
                        ExportFileKind::Sql => {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 16.0;
                                ui.checkbox(&mut dialog.include_structure, "Include structure");
                                ui.checkbox(&mut dialog.include_data, "Include data");
                            });
                        }
                        ExportFileKind::Excel => {}
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Output file")
                        .font(crate::theme::semi(12.5))
                        .color(pal.text_muted),
                );
                ui.horizontal(|ui| {
                    let field_w = (ui.available_width() - 88.0).max(220.0);
                    ui.add_enabled_ui(!busy, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut dialog.output)
                                .desired_width(field_w)
                                .hint_text("Enter file path or click Browse…")
                                .font(crate::theme::mono(12.0)),
                        );
                    });
                    if ui
                        .add_enabled(!busy, egui::Button::new("Browse…"))
                        .clicked()
                    {
                        browse = true;
                    }
                });
                if !dialog.status.is_empty() {
                    ui.add_space(4.0);
                    let in_progress = busy || dialog.status == "Reading columns…";
                    if in_progress {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(dialog.status.as_str())
                                    .size(12.5)
                                    .color(pal.text_muted),
                            );
                        });
                    } else {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(dialog.status.as_str())
                                    .size(12.0)
                                    .color(pal.danger),
                            )
                            .wrap(),
                        );
                    }
                }
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_label = if busy { "Exporting…" } else { "Export…" };
                    let export_btn = egui::Button::new(
                        egui::RichText::new(btn_label)
                            .color(egui::Color32::WHITE)
                            .font(crate::theme::semi(12.5)),
                    )
                    .fill(pal.accent);
                    if ui.add_enabled(!busy, export_btn).clicked() {
                        go = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            open = false;
        }
        if format_changed {
            if let Some(dialog) = &mut self.export_dialog {
                dialog.output = swap_ext(&dialog.output, ext_of(dialog.format));
            }
        }
        if browse {
            self.browse_export_output();
        }
        if !open {
            if self.export_run.is_none() {
                self.export_dialog = None;
            }
        } else if go {
            self.begin_export();
        }
    }

    fn browse_export_output(&mut self) {
        if self.export_dialog.is_none() {
            return;
        }
        self.prompt_for(super::path_prompt::PathPurpose::ExportBrowse { folder: false });
    }

    pub(super) fn begin_export(&mut self) {
        let Some(dialog) = self.export_dialog.as_ref().map(ExportDialog::snapshot) else {
            return;
        };
        if dialog.busy {
            return;
        }
        let selected: Vec<ExportPick> = dialog
            .tables
            .iter()
            .filter(|table| table.selected)
            .cloned()
            .collect();
        if selected.is_empty() {
            self.push_toast("Choose at least one table.");
            return;
        }
        if dialog.format == ExportFileKind::Sql && !dialog.include_structure && !dialog.include_data
        {
            self.push_toast("Choose structure, data, or both.");
            return;
        }
        let columns = if dialog.column_mode {
            let picked: Vec<String> = dialog
                .columns
                .iter()
                .filter(|(_, on)| *on)
                .map(|(name, _)| name.clone())
                .collect();
            if picked.is_empty() {
                self.push_toast("Choose at least one column.");
                return;
            }
            Some(picked)
        } else {
            None
        };
        let output = dialog.output.trim().to_string();
        if output.is_empty() {
            self.prompt_for(super::path_prompt::PathPurpose::ExportThenGo { folder: false });
            return;
        }
        let base = PathBuf::from(&output);
        let ext = ext_of(dialog.format);
        let single_path = resolve_export_path(&output, &base, ext);
        let mut targets = Vec::new();
        for table in &selected {
            let need_data = dialog.include_data;
            let need_defs = dialog.format == ExportFileKind::Sql && dialog.include_structure;
            targets.push(ExportTarget {
                schema: table.schema.clone(),
                name: table.name.clone(),
                path: single_path.clone(),
                columns: columns.clone(),
                data: None,
                defs: None,
                need_data,
                need_defs,
                truncated: false,
            });
        }
        let connection_id = dialog.connection_id;
        let engine = dialog.engine;
        let mut pending = 0usize;
        let mut queued = std::collections::VecDeque::new();
        for (index, target) in targets.iter().enumerate() {
            if target.need_data {
                let sql = match select_export_sql(
                    engine,
                    &target.schema,
                    &target.name,
                    target.columns.as_deref(),
                ) {
                    Ok(sql) => sql,
                    Err(_) => {
                        self.push_toast("Could not build the export query.");
                        return;
                    }
                };
                queued.push_back((sql, SideKind::ExportData { index }, 100_000));
                pending += 1;
            }
            if target.need_defs {
                let sql = match scripts::column_catalog_sql(engine, &target.schema, &target.name) {
                    Ok(sql) => sql,
                    Err(_) => {
                        self.push_toast("Could not read the column catalog.");
                        return;
                    }
                };
                queued.push_back((sql, SideKind::ExportCatalog { index }, 500));
                pending += 1;
            }
        }
        self.export_run = Some(ExportRun {
            connection_id,
            engine,
            format: dialog.format,
            header: dialog.header,
            delimiter: dialog.delimiter.clone(),
            null_as: dialog.null_as.clone(),
            include_structure: dialog.include_structure,
            include_data: dialog.include_data,
            pending,
            total: pending,
            in_flight: 0,
            queue: queued,
            failed: None,
            targets,
        });
        if let Some(dialog) = &mut self.export_dialog {
            dialog.busy = true;
            dialog.output = output;
            dialog.status = if pending == 0 {
                "Writing…".into()
            } else {
                format!("Exporting… (0/{pending})")
            };
        }
        self.pump_export_queue();
        self.finish_export_if_ready();
    }

    fn pump_export_queue(&mut self) {
        const MAX_CONCURRENT_EXPORT: usize = 2;
        let mut to_run = Vec::new();
        let connection_id = {
            let Some(run) = &mut self.export_run else {
                return;
            };
            if run.failed.is_some() {
                run.queue.clear();
                return;
            }
            while run.in_flight < MAX_CONCURRENT_EXPORT {
                let Some(item) = run.queue.pop_front() else {
                    break;
                };
                run.in_flight += 1;
                to_run.push(item);
            }
            run.connection_id
        };
        for (sql, kind, max_rows) in to_run {
            self.run_side(connection_id, sql, kind, max_rows);
        }
    }

    pub(super) fn note_export_columns(&mut self, result: Option<ResultSet>) {
        let Some(dialog) = &mut self.export_dialog else {
            return;
        };
        if !dialog.column_mode {
            return;
        }
        let columns = result
            .as_ref()
            .map(scripts::parse_columns)
            .unwrap_or_default();
        dialog.columns = columns
            .into_iter()
            .map(|column| (column.name, true))
            .collect();
        dialog.columns_ready = true;
        if dialog.status == "Reading columns…" {
            dialog.status.clear();
        }
    }

    pub(super) fn note_export_data(&mut self, index: usize, result: Option<ResultSet>) {
        if let Some(run) = &mut self.export_run {
            if let Some(target) = run.targets.get_mut(index) {
                if let Some(set) = &result {
                    target.truncated = set.truncated;
                }
                target.data = result;
                target.need_data = false;
            }
            run.in_flight = run.in_flight.saturating_sub(1);
            run.pending = run.pending.saturating_sub(1);
            let done = run.total.saturating_sub(run.pending);
            let total = run.total;
            if let Some(dialog) = &mut self.export_dialog {
                dialog.status = format!("Exporting… ({done}/{total})");
            }
        }
        self.pump_export_queue();
        self.finish_export_if_ready();
    }

    pub(super) fn note_export_catalog(&mut self, index: usize, result: Option<ResultSet>) {
        if let Some(run) = &mut self.export_run {
            let defs = result
                .as_ref()
                .map(scripts::parse_columns)
                .unwrap_or_default();
            if defs.is_empty() {
                let name = run
                    .targets
                    .get(index)
                    .map(|target| target.name.clone())
                    .unwrap_or_else(|| "that table".into());
                run.failed = Some(format!("No columns came back for {name}."));
            } else if let Some(target) = run.targets.get_mut(index) {
                target.defs = Some(defs);
                target.need_defs = false;
            }
            run.in_flight = run.in_flight.saturating_sub(1);
            run.pending = run.pending.saturating_sub(1);
            let done = run.total.saturating_sub(run.pending);
            let total = run.total;
            if let Some(dialog) = &mut self.export_dialog {
                dialog.status = format!("Exporting… ({done}/{total})");
            }
        }
        self.pump_export_queue();
        self.finish_export_if_ready();
    }

    pub(super) fn fail_export(&mut self, message: &str) {
        if let Some(run) = &mut self.export_run {
            if run.failed.is_none() {
                run.failed = Some(message.to_string());
            }
            run.in_flight = run.in_flight.saturating_sub(1);
            run.pending = run.pending.saturating_sub(1);
            run.queue.clear();
        }
        self.finish_export_if_ready();
    }

    fn finish_export_if_ready(&mut self) {
        let ready = self.export_run.as_ref().is_some_and(|run| run.pending == 0);
        if !ready {
            return;
        }
        let Some(run) = self.export_run.take() else {
            return;
        };
        if let Some(message) = run.failed {
            self.stop_export_with_error(message);
            return;
        }
        let truncated = run.targets.iter().any(|t| t.truncated);
        let out_path = match run.targets.first() {
            Some(first) => first.path.clone(),
            None => return,
        };
        let body = if run.targets.len() == 1 {
            render_export(&run, &run.targets[0])
        } else {
            render_combined_export(&run)
        };
        let body = match body {
            Ok(body) => body,
            Err(message) => {
                self.stop_export_with_error(message);
                return;
            }
        };
        if let Some(parent) = out_path.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                self.stop_export_with_error(format!("Export failed: {err}"));
                return;
            }
        }
        if let Err(err) = std::fs::write(&out_path, body) {
            self.stop_export_with_error(format!("Export failed: {err}"));
            return;
        }
        self.export_dialog = None;
        let count = run.targets.len();
        let tables_note = if count > 1 {
            format!(" ({count} tables)")
        } else {
            String::new()
        };
        let truncated = if truncated { " (truncated)" } else { "" };
        self.push_toast(format!(
            "Exported to {}{tables_note}{truncated}",
            out_path.display()
        ));
    }

    fn stop_export_with_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        if let Some(dialog) = &mut self.export_dialog {
            release_export_dialog(dialog, &message);
        }
        self.push_toast(message);
    }

    pub(super) fn open_sql_dump(&mut self) {
        self.prompt_for(super::path_prompt::PathPurpose::SqlDump);
    }

    pub(super) fn start_sql_dump(&mut self, path: std::path::PathBuf, text: String) {
        let Some(connection_id) = self.focus_id().filter(|id| self.is_connected(*id)) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let pieces = tablex_core::split_sql_dump(&text);
        if pieces.is_empty() {
            self.push_toast("That file has no SQL statements.");
            return;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("dump.sql")
            .to_string();
        self.log_on_connection(
            connection_id,
            &format!("-- import {name} — {} statements", pieces.len()),
        );
        let wrapped = !dump_manages_transaction(&pieces);
        let first = pieces[0].sql.clone();
        self.request_menu_dismiss();
        self.dump_import = Some(DumpImport {
            connection_id,
            path: name,
            pieces,
            index: 0,
            phase: if wrapped {
                DumpPhase::Begin
            } else {
                DumpPhase::Body
            },
            wrapped,
            cancel: false,
            error: None,
            in_flight: 0,
            dismissed: false,
        });
        if wrapped {
            self.dump_send("BEGIN");
        } else {
            self.dump_send(&first);
        }
    }

    pub(super) fn show_dump_import(&mut self, ctx: &egui::Context) {
        self.bury_dismissed_dump();
        if self.dump_import.as_ref().is_none_or(|dump| dump.dismissed) {
            return;
        }
        if super::menu::consume_escape(ctx) {
            self.dismiss_dump_dialog();
            return;
        }
        let mut open = true;
        let mut close = false;
        let mut cancel = false;
        let (title, file_name) = self
            .dump_import
            .as_ref()
            .map(|dump| {
                (
                    dump_dialog_title(dump.phase, dump.error.is_some(), dump.cancel).to_string(),
                    dump.path.clone(),
                )
            })
            .unwrap_or_else(|| ("Import SQL dump".into(), "SQL dump".into()));
        egui::Window::new(title)
            .id(egui::Id::unique("sql-dump"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .min_width(420.0)
            .max_width(640.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .fade_out(false)
            .title_frame(crate::theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let Some(dump) = self.dump_import.as_ref() else {
                    return;
                };
                ui.set_max_width(620.0);
                ui.add(egui::Label::new(file_name.as_str()).wrap());
                let total = dump.pieces.len().max(1) as f32;
                let done = match dump.phase {
                    DumpPhase::Commit | DumpPhase::Failed | DumpPhase::Done => dump.pieces.len(),
                    DumpPhase::Begin => 0,
                    _ => dump.index,
                };
                ui.label(format!("{done} of {} statements", dump.pieces.len()));
                ui.add(
                    egui::ProgressBar::new(done as f32 / total)
                        .desired_width(420.0)
                        .show_percentage(),
                );
                if let Some(error) = &dump.error {
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(error).font(crate::theme::mono(12.0)),
                                )
                                .wrap(),
                            );
                        });
                }
                ui.add_space(8.0);
                let running = !matches!(dump.phase, DumpPhase::Failed | DumpPhase::Done)
                    && dump.error.is_none();
                if running && ui.button("Cancel").clicked() {
                    cancel = true;
                }
                if !running && ui.button("Close").clicked() {
                    close = true;
                }
            });
        if close {
            open = false;
        }
        if cancel {
            if let Some(dump) = &mut self.dump_import {
                dump.cancel = true;
            }
        }
        if !open {
            self.dismiss_dump_dialog();
        }
    }

    fn dismiss_dump_dialog(&mut self) {
        self.request_menu_dismiss();
        let clear = {
            let Some(dump) = &mut self.dump_import else {
                return;
            };
            dump.dismissed = true;
            let terminal = matches!(dump.phase, DumpPhase::Failed | DumpPhase::Done);
            if dump.error.is_none() && !terminal {
                dump.cancel = true;
            }
            terminal
        };
        if clear {
            self.dump_import = None;
        }
    }

    /// A dismissed import that has finished its rollback must not come back.
    fn bury_dismissed_dump(&mut self) {
        let bury = self.dump_import.as_ref().is_some_and(|dump| {
            dump.dismissed && matches!(dump.phase, DumpPhase::Failed | DumpPhase::Done)
        });
        if bury {
            self.dump_import = None;
        }
    }

    pub(super) fn dump_matches(&self, request_id: u64) -> bool {
        self.dump_import
            .as_ref()
            .is_some_and(|dump| request_id != 0 && dump.in_flight == request_id)
    }

    pub(super) fn dump_finished(&mut self, ok: bool, message: Option<String>) {
        let Some((connection_id, phase)) = self
            .dump_import
            .as_ref()
            .map(|dump| (dump.connection_id, dump.phase))
        else {
            return;
        };
        if !ok {
            let err = message.unwrap_or_else(|| "The statement failed.".into());
            let fallback = err.clone();
            let detail = self
                .dump_import
                .as_ref()
                .filter(|_| phase == DumpPhase::Body)
                .and_then(|dump| dump.pieces.get(dump.index))
                .map(|piece| {
                    format!(
                        "Stopped at line {}:\n{}\n\n{err}",
                        piece.line,
                        clip(&piece.sql)
                    )
                })
                .unwrap_or(fallback);
            self.log_on_connection(connection_id, &format!("-- {detail}"));
            if phase == DumpPhase::Rollback {
                let already = self
                    .dump_import
                    .as_ref()
                    .is_some_and(|dump| dump.error.is_some());
                if let Some(dump) = &mut self.dump_import {
                    dump.phase = DumpPhase::Failed;
                    if dump.error.is_none() {
                        dump.error = Some(detail);
                    }
                }
                if !already {
                    self.push_toast("Import stopped.");
                }
                self.request_menu_dismiss();
                return;
            }
            if let Some(dump) = &mut self.dump_import {
                dump.error = Some(detail);
                dump.phase = DumpPhase::Rollback;
            }
            self.dump_send("ROLLBACK");
            self.push_toast("Import stopped.");
            self.request_menu_dismiss();
            return;
        }
        match phase {
            DumpPhase::Begin => {
                let cancel = self.dump_import.as_ref().is_some_and(|dump| dump.cancel);
                if cancel {
                    if let Some(dump) = &mut self.dump_import {
                        dump.phase = DumpPhase::Rollback;
                    }
                    self.dump_send("ROLLBACK");
                    return;
                }
                let empty = self
                    .dump_import
                    .as_ref()
                    .is_some_and(|dump| dump.pieces.is_empty());
                if empty {
                    if let Some(dump) = &mut self.dump_import {
                        dump.phase = DumpPhase::Commit;
                    }
                    self.dump_send("COMMIT");
                } else {
                    let sql = self
                        .dump_import
                        .as_ref()
                        .and_then(|dump| dump.pieces.first().map(|piece| piece.sql.clone()))
                        .unwrap_or_default();
                    if let Some(dump) = &mut self.dump_import {
                        dump.phase = DumpPhase::Body;
                        dump.index = 0;
                    }
                    self.dump_send(&sql);
                }
            }
            DumpPhase::Body => {
                let (cancel, done, next, wrapped, progress) = {
                    let Some(dump) = &mut self.dump_import else {
                        return;
                    };
                    dump.index += 1;
                    let cancel = dump.cancel;
                    let done = dump.index >= dump.pieces.len();
                    let next = dump.pieces.get(dump.index).map(|piece| piece.sql.clone());
                    let progress =
                        (!done && dump.index % 50 == 0).then_some((dump.index, dump.pieces.len()));
                    (cancel, done, next, dump.wrapped, progress)
                };
                if let Some((done_count, total)) = progress {
                    self.log_on_connection(
                        connection_id,
                        &format!("-- import {done_count}/{total}"),
                    );
                }
                if cancel {
                    if wrapped {
                        if let Some(dump) = &mut self.dump_import {
                            dump.phase = DumpPhase::Rollback;
                        }
                        self.dump_send("ROLLBACK");
                    } else {
                        self.finish_dump_cancelled(connection_id);
                    }
                } else if done {
                    if wrapped {
                        if let Some(dump) = &mut self.dump_import {
                            dump.phase = DumpPhase::Commit;
                        }
                        self.dump_send("COMMIT");
                    } else {
                        self.finish_dump_ok(connection_id);
                    }
                } else if let Some(sql) = next {
                    self.dump_send(&sql);
                }
            }
            DumpPhase::Commit => self.finish_dump_ok(connection_id),
            DumpPhase::Rollback => {
                let cancelled = self
                    .dump_import
                    .as_ref()
                    .is_some_and(|dump| dump.cancel && dump.error.is_none());
                if cancelled {
                    self.finish_dump_cancelled(connection_id);
                } else if self.dump_import.is_some() {
                    if let Some(dump) = &mut self.dump_import {
                        dump.phase = DumpPhase::Failed;
                    }
                    self.request_menu_dismiss();
                }
            }
            DumpPhase::Failed | DumpPhase::Done => {}
        }
    }

    fn finish_dump_ok(&mut self, connection_id: uuid::Uuid) {
        let (name, count) = self
            .dump_import
            .as_ref()
            .map(|dump| (dump.path.clone(), dump.pieces.len()))
            .unwrap_or_else(|| ("dump.sql".into(), 0));
        self.log_on_connection(
            connection_id,
            &format!("-- imported {count} statements from {name}"),
        );
        self.refresh_connection_schemas(connection_id);
        self.request_menu_dismiss();
        if self.e2e_mode.is_some() {
            if let Some(dump) = self.dump_import.as_mut() {
                dump.phase = DumpPhase::Done;
                dump.index = dump.pieces.len();
                dump.error = None;
            }
        } else {
            self.dump_import = None;
        }
        self.push_toast(format!("Imported {count} statements."));
    }

    fn finish_dump_cancelled(&mut self, connection_id: uuid::Uuid) {
        self.log_on_connection(connection_id, "-- import cancelled");
        self.request_menu_dismiss();
        self.dump_import = None;
        self.push_toast("Import cancelled.");
    }

    fn dump_send(&mut self, sql: &str) {
        let Some(connection_id) = self.dump_import.as_ref().map(|dump| dump.connection_id) else {
            return;
        };
        let request = self.alloc_request();
        if let Some(dump) = &mut self.dump_import {
            dump.in_flight = request;
        }
        self.engine
            .execute(request, connection_id, sql.to_string(), 1);
        self.request_tick();
    }

    fn refresh_connection_schemas(&mut self, connection_id: uuid::Uuid) {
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
        for name in names {
            self.load_schema(connection_id, &name);
        }
    }
}

impl ExportDialog {
    fn snapshot(&self) -> ExportDialog {
        ExportDialog {
            connection_id: self.connection_id,
            engine: self.engine,
            tables: self
                .tables
                .iter()
                .map(|table| ExportPick {
                    schema: table.schema.clone(),
                    name: table.name.clone(),
                    selected: table.selected,
                })
                .collect(),
            column_mode: self.column_mode,
            columns: self.columns.clone(),
            columns_ready: self.columns_ready,
            format: self.format,
            header: self.header,
            delimiter: self.delimiter.clone(),
            null_as: self.null_as.clone(),
            include_structure: self.include_structure,
            include_data: self.include_data,
            output: self.output.clone(),
            busy: self.busy,
            status: self.status.clone(),
        }
    }
}

impl Clone for ExportPick {
    fn clone(&self) -> Self {
        Self {
            schema: self.schema.clone(),
            name: self.name.clone(),
            selected: self.selected,
        }
    }
}

fn target_columns_and_rows(target: &ExportTarget) -> (Vec<String>, Vec<Vec<tablex_core::CellValue>>) {
    let columns: Vec<String> = if let Some(set) = &target.data {
        set.columns
            .iter()
            .map(|column| column.name.clone())
            .collect()
    } else if let Some(columns) = &target.columns {
        columns.clone()
    } else if let Some(defs) = &target.defs {
        defs.iter().map(|column| column.name.clone()).collect()
    } else {
        Vec::new()
    };
    let rows = target
        .data
        .as_ref()
        .map(|set| set.rows.clone())
        .unwrap_or_default();
    (columns, rows)
}

fn render_export(run: &ExportRun, target: &ExportTarget) -> Result<Vec<u8>, String> {
    let (columns, rows) = target_columns_and_rows(target);
    match run.format {
        ExportFileKind::Csv => Ok(scripts::csv_export(
            &columns,
            &rows,
            &CsvOptions {
                header: run.header,
                delimiter: run.delimiter.clone(),
                null_as: run.null_as.clone(),
            },
        ).into_bytes()),
        ExportFileKind::Json => Ok(scripts::json_export(&columns, &rows, &run.null_as).into_bytes()),
        ExportFileKind::Excel => tablex_core::excel_export(&columns, &rows).map_err(|e| e.to_string()),
        ExportFileKind::Sql => {
            let structure = if run.include_structure {
                target.defs.as_deref()
            } else {
                None
            };
            scripts::export_sql(
                run.engine,
                &target.schema,
                &target.name,
                structure,
                &columns,
                &rows,
                run.include_structure,
                run.include_data,
            )
            .map(|s| s.into_bytes())
            .map_err(|_| "Could not build the SQL export.".to_string())
        }
    }
}

fn render_combined_export(run: &ExportRun) -> Result<Vec<u8>, String> {
    match run.format {
        ExportFileKind::Csv => {
            let mut out = String::new();
            for (idx, target) in run.targets.iter().enumerate() {
                if idx > 0 {
                    out.push('\n');
                }
                out.push_str(&format!("# Table: {}\n", target.name));
                let bytes = render_export(run, target)?;
                out.push_str(&String::from_utf8_lossy(&bytes));
            }
            Ok(out.into_bytes())
        }
        ExportFileKind::Json => {
            let mut out = String::from("{\n");
            for (idx, target) in run.targets.iter().enumerate() {
                let bytes = render_export(run, target)?;
                let array = String::from_utf8_lossy(&bytes);
                let escaped = target.name.replace('\\', "\\\\").replace('"', "\\\"");
                if idx > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&format!("  \"{escaped}\": {}", array.trim()));
            }
            out.push_str("\n}\n");
            Ok(out.into_bytes())
        }
        ExportFileKind::Excel => {
            let data: Vec<(String, Vec<String>, Vec<Vec<tablex_core::CellValue>>)> = run
                .targets
                .iter()
                .map(|target| {
                    let (cols, rows) = target_columns_and_rows(target);
                    (target.name.clone(), cols, rows)
                })
                .collect();
            let refs: Vec<(&str, &[String], &[Vec<tablex_core::CellValue>])> = data
                .iter()
                .map(|(name, cols, rows)| (name.as_str(), cols.as_slice(), rows.as_slice()))
                .collect();
            tablex_core::excel_export_sheets(&refs).map_err(|e| e.to_string())
        }
        ExportFileKind::Sql => {
            let mut out = String::new();
            for (idx, target) in run.targets.iter().enumerate() {
                let bytes = render_export(run, target)?;
                let chunk = String::from_utf8_lossy(&bytes);
                if !chunk.trim().is_empty() {
                    if idx > 0 && !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(chunk.trim_end());
                }
            }
            out.push('\n');
            Ok(out.into_bytes())
        }
    }
}

fn select_export_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: Option<&[String]>,
) -> tablex_core::Result<String> {
    let qualified = qualified_name(engine, schema, table)?;
    let Some(columns) = columns.filter(|columns| !columns.is_empty()) else {
        return scripts::select_all_sql(engine, schema, table);
    };
    let mut list = Vec::new();
    for column in columns {
        list.push(quote_ident(engine, column)?);
    }
    Ok(format!("SELECT {} FROM {qualified}", list.join(", ")))
}

fn ext_of(format: ExportFileKind) -> &'static str {
    match format {
        ExportFileKind::Csv => "csv",
        ExportFileKind::Json => "json",
        ExportFileKind::Excel => "xlsx",
        ExportFileKind::Sql => "sql",
    }
}

fn resolve_export_path(raw: &str, base: &std::path::Path, ext: &str) -> PathBuf {
    let trailing_sep = raw.ends_with('/') || raw.ends_with('\\');
    if trailing_sep || base.is_dir() {
        let stem = base
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("export");
        base.join(format!("{stem}.{ext}"))
    } else if base.extension().is_none() {
        base.with_extension(ext)
    } else {
        base.to_path_buf()
    }
}

fn swap_ext(path: &str, ext: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return trimmed.to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    for old in [".csv", ".json", ".xlsx", ".sql"] {
        if lower.ends_with(old) {
            let prefix = &trimmed[..trimmed.len() - old.len()];
            return format!("{prefix}.{ext}");
        }
    }
    trimmed.to_string()
}

fn dump_manages_transaction(pieces: &[SqlPiece]) -> bool {
    pieces.iter().any(|piece| {
        let word = piece
            .sql
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_start_matches('(')
            .to_ascii_uppercase();
        matches!(
            word.as_str(),
            "BEGIN" | "START" | "COMMIT" | "ROLLBACK" | "END"
        )
    })
}

fn release_export_dialog(dialog: &mut ExportDialog, message: &str) {
    dialog.busy = false;
    dialog.status = message.to_string();
}

pub(super) fn dump_dialog_title(phase: DumpPhase, error: bool, cancel: bool) -> &'static str {
    if error || phase == DumpPhase::Failed {
        "Import failed"
    } else if cancel {
        "Import stopped"
    } else {
        "Import SQL dump"
    }
}

/// Closing a finished import drops it. Closing a running one hides the window
/// and asks the driver to roll back, without letting a later failure paint it.
#[cfg(test)]
pub(super) fn dismiss_keeps_hidden(dismissed: bool, phase: DumpPhase) -> bool {
    dismissed && !matches!(phase, DumpPhase::Failed | DumpPhase::Done)
}

fn clip(sql: &str) -> String {
    let mut text = sql.trim().to_string();
    if text.chars().count() > 800 {
        text = text.chars().take(800).collect();
        text.push_str("\n…");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_export_returns_to_an_editable_dialog() {
        let mut dialog = ExportDialog {
            connection_id: uuid::Uuid::nil(),
            engine: EngineKind::Sqlite,
            tables: Vec::new(),
            column_mode: false,
            columns: Vec::new(),
            columns_ready: true,
            format: super::super::ExportFileKind::Csv,
            header: true,
            delimiter: ",".into(),
            null_as: "NULL".into(),
            include_structure: true,
            include_data: true,
            output: "/missing/export.csv".into(),
            busy: true,
            status: "Exporting…".into(),
        };
        release_export_dialog(&mut dialog, "Export failed: No such file or directory");
        assert!(!dialog.busy);
        assert_eq!(dialog.status, "Export failed: No such file or directory");
        assert_eq!(dialog.output, "/missing/export.csv");
    }

    #[test]
    fn dump_result_titles_and_a_dismiss_stays_hidden() {
        assert_eq!(
            dump_dialog_title(DumpPhase::Body, false, false),
            "Import SQL dump"
        );
        assert_eq!(
            dump_dialog_title(DumpPhase::Rollback, false, true),
            "Import stopped"
        );
        assert_eq!(
            dump_dialog_title(DumpPhase::Rollback, true, false),
            "Import failed"
        );
        assert_eq!(
            dump_dialog_title(DumpPhase::Failed, false, false),
            "Import failed"
        );
        assert!(dismiss_keeps_hidden(true, DumpPhase::Rollback));
        assert!(!dismiss_keeps_hidden(true, DumpPhase::Failed));
        assert!(!dismiss_keeps_hidden(false, DumpPhase::Body));
    }

    #[test]
    fn test_render_export_json_and_excel() {
        let run = ExportRun {
            engine: EngineKind::Sqlite,
            format: ExportFileKind::Json,
            header: true,
            delimiter: ",".into(),
            null_as: "null".into(),
            include_structure: false,
            include_data: true,
            pending: 0,
            failed: None,
            targets: Vec::new(),
        };
        let target = ExportTarget {
            schema: "main".into(),
            name: "users".into(),
            path: std::path::PathBuf::from("/tmp/users.json"),
            columns: Some(vec!["id".into(), "name".into()]),
            data: Some(ResultSet {
                columns: vec![
                    tablex_core::ColumnInfo { name: "id".into(), type_name: "int".into() },
                    tablex_core::ColumnInfo { name: "name".into(), type_name: "text".into() },
                ],
                rows: vec![
                    vec![tablex_core::CellValue::Text("1".into()), tablex_core::CellValue::Text("Alice".into())],
                ],
                truncated: false,
            }),
            defs: None,
            need_data: true,
            need_defs: false,
            truncated: false,
        };
        let json_bytes = render_export(&run, &target).unwrap();
        let json_str = String::from_utf8(json_bytes).unwrap();
        assert!(json_str.contains("\"Alice\""));

        let mut run_excel = run;
        run_excel.format = ExportFileKind::Excel;
        let excel_bytes = render_export(&run_excel, &target).unwrap();
        assert!(excel_bytes.starts_with(b"PK\x03\x04"));
        assert_eq!(ext_of(ExportFileKind::Excel), "xlsx");
    }
}
