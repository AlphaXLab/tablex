//! Grid clipboard, row duplicate, SQL find, and the structure-change preview.

use std::collections::{HashMap, HashSet};

use eframe::egui;
use tablex_core::{CellValue, EngineKind};

use super::pending_history::{self, PendingHistory};
use super::scripts::{self, CsvOptions};
use super::table_sql::{self, PendingValue, SchemaChange};
use super::{Tab, TableMode, TableXApp};

#[derive(Clone, Debug)]
pub(super) struct HeldEdits {
    pub pending: HashMap<usize, HashMap<String, PendingValue>>,
    pub pending_deletes: HashSet<usize>,
    pub pending_inserts: Vec<HashMap<String, PendingValue>>,
    pub pending_history: PendingHistory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SchemaKind {
    AddColumn,
    RenameColumn,
    DropColumn,
    AddIndex,
    DropIndex,
}

impl SchemaKind {
    const ALL: [SchemaKind; 5] = [
        Self::AddColumn,
        Self::RenameColumn,
        Self::DropColumn,
        Self::AddIndex,
        Self::DropIndex,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::AddColumn => "Add column",
            Self::RenameColumn => "Rename column",
            Self::DropColumn => "Drop column",
            Self::AddIndex => "Add index",
            Self::DropIndex => "Drop index",
        }
    }
}

#[derive(Clone)]
pub(super) struct DesignerColumn {
    pub name: String,
    pub type_name: String,
    pub not_null: bool,
    pub is_pk: bool,
    pub default_val: String,
}

#[derive(Clone)]
pub(super) struct TableDesigner {
    pub connection_id: uuid::Uuid,
    pub schema: String,
    pub table_name: String,
    pub columns: Vec<DesignerColumn>,
}

#[derive(Clone)]
pub(super) struct SchemaEdit {
    pub kind: SchemaKind,
    pub name: String,
    pub type_name: String,
    pub extra: String,
    pub not_null: bool,
    pub default_val: String,
    pub is_pk: bool,
    pub is_unique: bool,
}

enum GridCopy {
    Tsv,
    Csv,
    Json,
    Sql,
}

impl TableXApp {
    pub(super) fn stash_data_edits(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if !super::tab_has_staged_edits(tab) {
            return;
        }
        tab.held_edits = Some(HeldEdits {
            pending: std::mem::take(&mut tab.pending),
            pending_deletes: std::mem::take(&mut tab.pending_deletes),
            pending_inserts: std::mem::take(&mut tab.pending_inserts),
            pending_history: std::mem::take(&mut tab.pending_history),
        });
    }

    pub(super) fn copy_selected_tsv(&mut self) {
        self.copy_grid(GridCopy::Tsv);
    }

    pub(super) fn copy_selected_cells(&mut self) {
        let Some(index) = self.active_grid_index() else {
            self.push_toast("Select cells in a table to copy.");
            return;
        };
        let tab = &self.tabs[index];
        let tab_id = tab.id;
        let Some((columns, rows)) = materialize_grid(tab) else {
            self.push_toast("Wait for the table to load.");
            return;
        };
        if let Some((f_tab, f_row, f_col)) = self.encoding_focus {
            if f_tab == tab_id && f_row < rows.len() && f_col < columns.len() {
                let cell_val = rows.get(f_row).and_then(|r| r.get(f_col));
                let text = match cell_val {
                    Some(CellValue::Text(s)) => s.clone(),
                    Some(CellValue::Null) | None => String::new(),
                };
                self.ctx.copy_text(text);
                self.push_toast("Copied cell value.");
                return;
            }
        }
        // Fallback to row copy if no specific cell was focused
        self.copy_selected_tsv();
    }

    pub(super) fn copy_cell_at(&mut self, row: usize, col: usize) {
        let Some(index) = self.active_grid_index() else {
            return;
        };
        let Some((columns, rows)) = materialize_grid(&self.tabs[index]) else {
            return;
        };
        if row >= rows.len() || col >= columns.len() {
            return;
        }
        let text = match rows.get(row).and_then(|r| r.get(col)) {
            Some(CellValue::Text(s)) => s.clone(),
            Some(CellValue::Null) | None => String::new(),
        };
        self.ctx.copy_text(text);
        self.push_toast("Copied cell value.");
    }

    pub(super) fn copy_selected_csv(&mut self) {
        self.copy_grid(GridCopy::Csv);
    }

    pub(super) fn copy_selected_json(&mut self) {
        self.copy_grid(GridCopy::Json);
    }

    pub(super) fn copy_selected_sql(&mut self) {
        self.copy_grid(GridCopy::Sql);
    }

    pub(super) fn apply_row_context_action(&mut self, action: crate::grid::RowContextAction) {
        match action {
            crate::grid::RowContextAction::QuickLookEditor(row, col) => {
                if let Some(index) = self.active_table_index() {
                    let tab_id = self.tabs[index].id;
                    if let Some((columns, rows)) = materialize_grid(&self.tabs[index]) {
                        if let (Some(col_name), Some(cell)) = (
                            columns.get(col),
                            rows.get(row).and_then(|r| r.get(col)),
                        ) {
                            let text = match cell {
                                CellValue::Null => String::new(),
                                CellValue::Text(s) => s.clone(),
                            };
                            let json_editor = self.tabs[index]
                                .result
                                .as_ref()
                                .and_then(|r| r.columns.get(col))
                                .is_some_and(|c| c.type_name.to_ascii_lowercase().contains("json"));
                            self.field_editor = Some(super::FieldEditor {
                                tab_id,
                                row,
                                column: col_name.clone(),
                                text,
                                json_editor,
                                hex_view: false,
                            });
                            return;
                        }
                    }
                }
                self.show_inspector = true;
                self.persist_chrome();
            }
            crate::grid::RowContextAction::Cut => self.cut_selection(),
            crate::grid::RowContextAction::CopyTsv => self.copy_selected_tsv(),
            crate::grid::RowContextAction::Paste => self.paste_rows(),
            crate::grid::RowContextAction::CopyCell(row, col) => self.copy_cell_at(row, col),
            crate::grid::RowContextAction::CopyColumnValues(col) => {
                self.copy_column_values_at(col);
            }
            crate::grid::RowContextAction::CopyCsv => self.copy_selected_csv(),
            crate::grid::RowContextAction::CopyJson => self.copy_selected_json(),
            crate::grid::RowContextAction::CopySql => self.copy_selected_sql(),
            crate::grid::RowContextAction::QuickFilter(row, col, op) => {
                self.apply_quick_filter(row, col, op);
            }
            crate::grid::RowContextAction::AutosizeColumns => {}
            crate::grid::RowContextAction::DeleteRows(row) => {
                self.ensure_row_selected(row);
                self.stage_delete_selected();
                if !self.read_only {
                    self.push_toast("Delete staged. Click Commit (⌘S) to apply.");
                }
            }
            crate::grid::RowContextAction::DuplicateRows(row) => {
                self.ensure_row_selected(row);
                self.duplicate_selected_rows();
            }
            crate::grid::RowContextAction::SetCellNull(row, col) => {
                let Some(index) = self.active_table_index() else {
                    return;
                };
                let tab_id = self.tabs[index].id;
                let col_name = self.tabs[index]
                    .result
                    .as_ref()
                    .and_then(|set| set.columns.get(col))
                    .map(|c| c.name.clone());
                if let Some(name) = col_name {
                    let mut rows = self
                        .selected_rows
                        .get(&tab_id)
                        .cloned()
                        .unwrap_or_default();
                    if !rows.contains(&row) {
                        rows = vec![row];
                    }
                    self.write_rows(index, &rows, &name, table_sql::PendingValue::Null);
                }
            }
            crate::grid::RowContextAction::ExportPage => {
                self.open_export_from_menu(false);
            }
            crate::grid::RowContextAction::RemoveSort => {
                self.remove_table_sort();
            }
        }
    }

    fn ensure_row_selected(&mut self, row: usize) {
        let Some(index) = self.active_grid_index() else {
            return;
        };
        let tab_id = self.tabs[index].id;
        let selected = self.selected_rows.entry(tab_id).or_default();
        if selected.is_empty() {
            selected.push(row);
            self.selection_anchor.insert(tab_id, row);
        }
    }

    fn copy_column_values_at(&mut self, col: usize) {
        let Some(index) = self.active_grid_index() else {
            return;
        };
        let Some((_, rows)) = materialize_grid(&self.tabs[index]) else {
            return;
        };
        let mut lines = Vec::with_capacity(rows.len());
        for row in &rows {
            if let Some(cell) = row.get(col) {
                lines.push(match cell {
                    CellValue::Null => "NULL".to_string(),
                    CellValue::Text(s) => s.clone(),
                });
            }
        }
        if lines.is_empty() {
            self.push_toast("No values to copy.");
            return;
        }
        let count = lines.len();
        self.ctx.copy_text(lines.join("\n"));
        self.push_toast(format!(
            "Copied {count} value{}.",
            if count == 1 { "" } else { "s" }
        ));
    }

    fn apply_quick_filter(&mut self, row: usize, col: usize, op: crate::grid::QuickFilterOp) {
        let Some(index) = self.active_table_index() else {
            self.push_toast("Quick Filter works in a table tab.");
            return;
        };
        let Some((columns, rows)) = materialize_grid(&self.tabs[index]) else {
            return;
        };
        let Some(col_name) = columns.get(col).cloned() else {
            return;
        };
        let cell = rows.get(row).and_then(|r| r.get(col));
        let (filter_op, value) = match op {
            crate::grid::QuickFilterOp::IsNull => (table_sql::FilterOp::IsNull, String::new()),
            crate::grid::QuickFilterOp::IsNotNull => {
                (table_sql::FilterOp::IsNotNull, String::new())
            }
            crate::grid::QuickFilterOp::Eq => match cell {
                Some(CellValue::Null) | None => (table_sql::FilterOp::IsNull, String::new()),
                Some(CellValue::Text(s)) => (table_sql::FilterOp::Eq, s.clone()),
            },
            crate::grid::QuickFilterOp::Ne => match cell {
                Some(CellValue::Null) | None => (table_sql::FilterOp::IsNotNull, String::new()),
                Some(CellValue::Text(s)) => (table_sql::FilterOp::Ne, s.clone()),
            },
            crate::grid::QuickFilterOp::Contains => match cell {
                Some(CellValue::Null) | None => (table_sql::FilterOp::IsNull, String::new()),
                Some(CellValue::Text(s)) => (table_sql::FilterOp::Contains, s.clone()),
            },
        };
        let filter = table_sql::RowFilter {
            on: true,
            column: col_name,
            op: filter_op,
            value,
        };
        let tab = &mut self.tabs[index];
        tab.filters_open = true;
        tab.filters.push(filter.clone());
        tab.applied_filters.push(filter);
        tab.offset = 0;
        self.reload_table(index);
    }

    fn remove_table_sort(&mut self) {
        let Some(index) = self.active_table_index() else {
            self.push_toast("Remove sort works in a table tab.");
            return;
        };
        if self.tabs[index].sort_column.is_none() {
            self.push_toast("No sort is active.");
            return;
        }
        self.tabs[index].sort_column = None;
        self.tabs[index].sort_desc = true;
        self.tabs[index].offset = 0;
        self.reload_table(index);
        self.push_toast("Sort removed.");
    }

    fn copy_grid(&mut self, kind: GridCopy) {
        let Some(index) = self.active_grid_index() else {
            self.push_toast("Select rows in a table to copy.");
            return;
        };
        let Some((columns, rows)) = materialize_grid(&self.tabs[index]) else {
            self.push_toast("Wait for the table to load.");
            return;
        };
        let tab = &self.tabs[index];
        let mut selected = self.selected_rows.get(&tab.id).cloned().unwrap_or_default();
        if selected.is_empty() {
            if let Some((f_tab, f_row, _)) = self.encoding_focus {
                if f_tab == tab.id && f_row < rows.len() {
                    selected.push(f_row);
                }
            }
        }
        if selected.is_empty() {
            self.push_toast("Select a row to copy.");
            return;
        }
        let picked: Vec<Vec<CellValue>> = selected
            .iter()
            .filter_map(|row| rows.get(*row).cloned())
            .collect();
        if picked.is_empty() {
            self.push_toast("Select a row to copy.");
            return;
        }
        let text = match kind {
            GridCopy::Tsv => tsv_rows(&picked),
            GridCopy::Csv => scripts::csv_export(
                &columns,
                &picked,
                &CsvOptions {
                    header: false,
                    delimiter: ",".into(),
                    null_as: "NULL".into(),
                },
            ),
            GridCopy::Json => json_rows(&columns, &picked),
            GridCopy::Sql => {
                let Some(connection_id) = tab.connection_id else {
                    self.push_toast("Connect to a database before copying SQL.");
                    return;
                };
                let engine = self
                    .store
                    .get(connection_id)
                    .map(|config| config.engine)
                    .unwrap_or(EngineKind::Sqlite);
                let table_name = if tab.table.is_empty() {
                    "query_result"
                } else {
                    tab.table.as_str()
                };
                match scripts::insert_script(engine, &tab.schema, table_name, &columns, &picked) {
                    Ok(sql) => sql,
                    Err(err) => {
                        self.push_toast(err.to_string());
                        return;
                    }
                }
            }
        };
        self.ctx.copy_text(text);
        let label = match kind {
            GridCopy::Tsv => "TSV",
            GridCopy::Csv => "CSV",
            GridCopy::Json => "JSON",
            GridCopy::Sql => "SQL INSERT",
        };
        self.push_toast(format!(
            "Copied {} row{} as {label}.",
            picked.len(),
            if picked.len() == 1 { "" } else { "s" }
        ));
    }

    pub(super) fn select_all_rows(&mut self) {
        let Some(index) = self.active_table_index() else {
            self.push_toast("Open a table to select its rows.");
            return;
        };
        let Some((_, rows)) = materialize_grid(&self.tabs[index]) else {
            self.push_toast("Wait for the table to load.");
            return;
        };
        if rows.is_empty() {
            self.push_toast("This table has no rows to select.");
            return;
        }
        let tab_id = self.tabs[index].id;
        self.selection_anchor.insert(tab_id, 0);
        self.selected_rows.insert(tab_id, (0..rows.len()).collect());
        self.status = format!("Selected {} rows.", rows.len());
    }

    pub(super) fn duplicate_selected_rows(&mut self) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(index) = self.active_table_index() else {
            self.push_toast("Open a table before duplicating rows.");
            return;
        };
        if self.tabs[index].mode != TableMode::Data {
            self.push_toast("Duplicate rows applies to the Data view.");
            return;
        }
        if !self.tabs[index].pk_known {
            self.push_toast("Still reading the primary key for this table.");
            return;
        }
        let Some((columns, rows)) = materialize_grid(&self.tabs[index]) else {
            self.push_toast("Wait for the table to load.");
            return;
        };
        let tab_id = self.tabs[index].id;
        let selected = self.selected_rows.get(&tab_id).cloned().unwrap_or_default();
        if selected.is_empty() {
            self.push_toast("Select a row to duplicate.");
            return;
        }
        let base = self.tabs[index]
            .result
            .as_ref()
            .map(|set| set.rows.len())
            .unwrap_or(0);
        let pk = self.tabs[index].pk_columns.clone();
        let mut copies = Vec::new();
        for row in &selected {
            if *row >= base {
                continue;
            }
            let Some(line) = rows.get(*row) else {
                continue;
            };
            let mut map = HashMap::new();
            for (column, name) in columns.iter().enumerate() {
                if pk.iter().any(|key| key == name) {
                    continue;
                }
                match line.get(column) {
                    Some(CellValue::Text(text)) => {
                        map.insert(name.clone(), PendingValue::Text(text.clone()));
                    }
                    _ => {
                        map.insert(name.clone(), PendingValue::Null);
                    }
                }
            }
            copies.push(map);
        }
        if copies.is_empty() {
            self.push_toast("Select a loaded row to duplicate.");
            return;
        }
        let rows_before = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        self.tabs[index]
            .pending_inserts
            .extend(copies.iter().cloned());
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
        let count = copies.len();
        let start = base + self.tabs[index].pending_inserts.len() - count;
        let picked: Vec<usize> = (start..start + count).collect();
        self.selection_anchor.insert(tab_id, start);
        self.selected_rows.insert(tab_id, picked);
        self.status = format!(
            "Duplicated {count} row{}. Commit to insert.",
            if count == 1 { "" } else { "s" }
        );
    }

    /// Ctrl/Cmd+X is delivered as `Event::Cut` and never reaches the shortcut map.
    /// Text fields keep the cut. A table row selection is copied and staged for delete.
    pub(super) fn cut_from_platform(&mut self) {
        if self.screen != super::Screen::Workspace || self.is_modal_open() || self.is_text_focused() {
            return;
        }
        let cut = self.ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Cut))
        });
        if cut {
            self.cut_selection();
        }
    }

    /// Ctrl/Cmd+C is delivered as `Event::Copy` and never reaches the shortcut map.
    pub(super) fn copy_from_platform(&mut self) {
        if self.screen != super::Screen::Workspace || self.is_modal_open() || self.is_text_focused() {
            return;
        }
        let copy = self.ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Copy))
        });
        if copy && self.active_grid_index().is_some() {
            self.copy_selected_tsv();
        }
    }

    /// Ctrl/Cmd+V is delivered as `Event::Paste` and never reaches the shortcut map.
    pub(super) fn paste_from_platform(&mut self) {
        if self.screen != super::Screen::Workspace || self.is_modal_open() || self.is_text_focused() {
            return;
        }
        let mut text = None;
        self.ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Paste(pasted) = event {
                    if !pasted.is_empty() {
                        text = Some(pasted.clone());
                    }
                }
            }
        });
        let Some(text) = text else {
            return;
        };
        let on_table = self.active_table_index().is_some_and(|index| {
            self.tabs[index].mode == TableMode::Data
                && self.tabs[index].kind == super::TabKind::Table
        });
        if on_table {
            self.paste_table_text(&text);
        }
    }

    pub(super) fn paste_rows(&mut self) {
        if self.screen != super::Screen::Workspace || self.is_modal_open() || self.is_text_focused() {
            return;
        }
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(text) = read_clipboard(&self.ctx) else {
            self.push_toast("Clipboard is empty.");
            return;
        };
        self.paste_table_text(&text);
    }

    fn paste_table_text(&mut self, text: &str) {
        if self.screen != super::Screen::Workspace || self.is_modal_open() || self.is_text_focused() {
            return;
        }
        if self.pasted_this_frame {
            return;
        }
        self.pasted_this_frame = true;
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let parsed = parse_paste_table(text);
        if parsed.is_empty() {
            self.push_toast("Clipboard has no rows to paste.");
            return;
        }
        let Some(index) = self.active_table_index() else {
            self.push_toast("Open a table before pasting rows.");
            return;
        };
        if self.tabs[index].mode != TableMode::Data {
            self.push_toast("Paste rows applies to the Data view.");
            return;
        }
        let Some(result) = self.tabs[index].result.clone() else {
            self.push_toast("Wait for the table to load.");
            return;
        };
        let columns: Vec<String> = result
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect();
        if columns.is_empty() {
            self.push_toast("This result has no columns.");
            return;
        }
        let base = result.rows.len();
        let tab_id = self.tabs[index].id;
        let start_col = self
            .encoding_focus
            .and_then(|(id, _, col)| (id == tab_id).then_some(col))
            .unwrap_or(0);
        let start = self
            .encoding_focus
            .and_then(|(id, row, _)| (id == tab_id).then_some(row))
            .or_else(|| {
                self.selected_rows
                    .get(&tab_id)
                    .and_then(|rows| rows.iter().copied().min())
            })
            .unwrap_or(base);
        let mut updates: Vec<(usize, usize, PendingValue)> = Vec::new();
        let mut inserts: Vec<HashMap<String, PendingValue>> = Vec::new();
        for (offset, pasted) in parsed.iter().enumerate() {
            let row = start + offset;
            if row < base {
                for (column_offset, value) in pasted.iter().enumerate() {
                    let column = start_col + column_offset;
                    if column < columns.len() {
                        updates.push((row, column, value.clone()));
                    }
                }
            } else {
                let mut map = HashMap::new();
                for (column_offset, value) in pasted.iter().enumerate() {
                    let column = start_col + column_offset;
                    if column < columns.len() {
                        super::apply_insert_cell(&mut map, &columns[column], value);
                    }
                }
                inserts.push(map);
            }
        }
        let touched: Vec<usize> = {
            let mut rows: Vec<usize> = updates.iter().map(|(row, _, _)| *row).collect();
            rows.sort_unstable();
            rows.dedup();
            rows
        };
        let mut before = Vec::new();
        for name in &columns {
            before.extend(pending_history::snapshot_cells(
                &self.tabs[index].pending,
                &touched,
                name,
            ));
        }
        let rows_before = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        for (row, column, value) in &updates {
            let name = &columns[*column];
            let original = result
                .rows
                .get(*row)
                .and_then(|cells| cells.get(*column))
                .cloned()
                .unwrap_or(CellValue::Null);
            let same = match (&original, value) {
                (CellValue::Null, PendingValue::Null) => true,
                (CellValue::Text(text), PendingValue::Text(next)) => text == next,
                _ => false,
            };
            let pending = &mut self.tabs[index].pending;
            if same {
                if let Some(cells) = pending.get_mut(row) {
                    cells.remove(name);
                    if cells.is_empty() {
                        pending.remove(row);
                    }
                }
            } else {
                pending
                    .entry(*row)
                    .or_default()
                    .insert(name.clone(), value.clone());
            }
        }
        self.tabs[index]
            .pending_inserts
            .extend(inserts.iter().cloned());
        let mut after = Vec::new();
        for name in &columns {
            after.extend(pending_history::snapshot_cells(
                &self.tabs[index].pending,
                &touched,
                name,
            ));
        }
        let rows_after = pending_history::capture_rows(
            &self.tabs[index].pending_deletes,
            &self.tabs[index].pending_inserts,
        );
        self.tabs[index]
            .pending_history
            .push(pending_history::PendingEdit {
                before,
                after,
                rows_before,
                rows_after,
            });
        let count = parsed.len();
        self.status = format!(
            "Pasted {count} row{}. Commit to save.",
            if count == 1 { "" } else { "s" }
        );
        self.push_toast(self.status.clone());
    }

    pub(super) fn open_sql_find(&mut self) {
        if self.active_query_index().is_none() {
            self.push_toast("Find works in an SQL Query tab. On a table, Ctrl+F opens filters.");
            return;
        }
        self.find_open = true;
        self.focus_find = true;
        self.screen = super::Screen::Workspace;
    }

    pub(super) fn open_sql_replace(&mut self) {
        if self.active_query_index().is_none() {
            self.push_toast("Find and Replace works in an SQL Query tab.");
            return;
        }
        self.find_open = true;
        self.focus_find = false;
        self.focus_replace = true;
        self.screen = super::Screen::Workspace;
    }

    pub(super) fn find_in_sql(&mut self, forward: bool) {
        let Some(index) = self.active_query_index() else {
            self.push_toast("Find works in an SQL Query tab.");
            return;
        };
        if self.find_query.is_empty() {
            self.open_sql_find();
            return;
        }
        let sql = self.tabs[index].sql.clone();
        let cursor = self.tabs[index].cursor;
        let from = if forward {
            cursor.saturating_add(1)
        } else {
            cursor
        };
        let Some((start, end)) = find_ascii(&sql, &self.find_query, from, forward) else {
            self.push_toast(format!("No match for \"{}\".", self.find_query));
            return;
        };
        self.tabs[index].cursor = end;
        self.find_jump = Some((start, end));
        self.find_open = true;
    }

    pub(super) fn replace_in_sql(&mut self, all: bool) {
        let Some(index) = self.active_query_index() else {
            self.push_toast("Find and Replace works in an SQL Query tab.");
            return;
        };
        if self.find_query.is_empty() {
            self.open_sql_replace();
            return;
        }
        let sql = self.tabs[index].sql.clone();
        if all {
            let (next, count) = replace_all_ascii(&sql, &self.find_query, &self.find_replace);
            if count == 0 {
                self.push_toast(format!("No match for \"{}\".", self.find_query));
                return;
            }
            self.tabs[index].sql = next;
            self.tabs[index].cursor = 0;
            self.push_toast(format!(
                "Replaced {count} match{}.",
                if count == 1 { "" } else { "es" }
            ));
            return;
        }
        let cursor = self.tabs[index].cursor;
        let needle = self.find_query.chars().count();
        let at_current = cursor >= needle && {
            let start = cursor - needle;
            find_ascii(&sql, &self.find_query, start, true)
                .is_some_and(|(found, end)| found == start && end == cursor)
        };
        let span = if at_current {
            Some((cursor - needle, cursor))
        } else {
            find_ascii(&sql, &self.find_query, cursor, true)
        };
        let Some((start, end)) = span else {
            self.push_toast(format!("No match for \"{}\".", self.find_query));
            return;
        };
        let next = splice_chars(&sql, start, end, &self.find_replace);
        let cursor = start + self.find_replace.chars().count();
        self.tabs[index].sql = next;
        self.tabs[index].cursor = cursor;
        self.find_jump = Some((start, cursor));
        self.find_open = true;
        self.push_toast("Replaced 1 match.");
    }

    pub(super) fn beautify_active_query(&mut self) {
        let Some(index) = self.active_query_index() else {
            return;
        };
        self.tabs[index].sql = super::beautify_sql(&self.tabs[index].sql);
        self.push_toast("Beautified SQL.");
    }

    pub(super) fn open_schema_edit(&mut self, kind: SchemaKind) {
        let prefill = self.selected_structure_name();
        let name = match kind {
            SchemaKind::AddColumn | SchemaKind::AddIndex => String::new(),
            SchemaKind::RenameColumn | SchemaKind::DropColumn | SchemaKind::DropIndex => prefill,
        };
        self.schema_edit = Some(SchemaEdit {
            kind,
            name: if kind == SchemaKind::AddColumn { "new_col".into() } else { name },
            type_name: "TEXT".into(),
            extra: String::new(),
            not_null: false,
            default_val: String::new(),
            is_pk: false,
            is_unique: false,
        });
    }

    pub(super) fn selected_structure_name(&self) -> String {
        let Some(index) = self.active_table_index() else {
            return String::new();
        };
        let tab = &self.tabs[index];
        if tab.mode == TableMode::Data {
            return String::new();
        }
        let Some(result) = tab.result.as_ref() else {
            return String::new();
        };
        let Some(row) = self
            .selected_rows
            .get(&tab.id)
            .and_then(|rows| rows.first().copied())
        else {
            return String::new();
        };
        match result.rows.get(row).and_then(|cells| cells.first()) {
            Some(CellValue::Text(text)) => text.clone(),
            _ => String::new(),
        }
    }

    pub(super) fn show_schema_dialog(&mut self) {
        let Some(mut edit) = self.schema_edit.clone() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut run = false;
        let preview = self.schema_preview(&edit);
        let mut preview_text = match &preview {
            Ok(sql) => sql.clone(),
            Err(err) => err.clone(),
        };
        let ctx = self.ctx.clone();
        egui::Window::new("Change structure")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(crate::theme::sheet_title_frame(&ctx))
            .show(&ctx, |ui| {
                ui.set_min_width(480.0);
                ui.label("Preview the statement, then run it.");
                ui.add_space(6.0);
                egui::ComboBox::from_id_salt("schema-kind")
                    .selected_text(edit.kind.label())
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for kind in SchemaKind::ALL {
                            crate::widgets::combo_select(ui, &mut edit.kind, kind, kind.label());
                        }
                    });
                ui.add_space(6.0);
                match edit.kind {
                    SchemaKind::AddColumn => {
                        labeled(ui, "Name", &mut edit.name);
                        labeled(ui, "Type", &mut edit.type_name);
                        labeled(ui, "Default", &mut edit.default_val);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut edit.not_null, "NOT NULL");
                            ui.checkbox(&mut edit.is_pk, "PRIMARY KEY");
                            ui.checkbox(&mut edit.is_unique, "UNIQUE");
                        });
                    }
                    SchemaKind::RenameColumn => {
                        labeled(ui, "From", &mut edit.name);
                        labeled(ui, "To", &mut edit.extra);
                    }
                    SchemaKind::DropColumn | SchemaKind::DropIndex => {
                        labeled(ui, "Name", &mut edit.name);
                    }
                    SchemaKind::AddIndex => {
                        labeled(ui, "Index name", &mut edit.name);
                        labeled(ui, "Columns", &mut edit.extra);
                    }
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("SQL").size(12.0));
                ui.add(
                    egui::TextEdit::multiline(&mut preview_text)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .font(egui::FontId::monospace(12.0))
                        .interactive(false),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    let can_run = preview.is_ok() && !edit.name.trim().is_empty();
                    if ui.add_enabled(can_run, egui::Button::new("Run")).clicked() {
                        run = true;
                    }
                });
            });
        if !open || cancel {
            self.schema_edit = None;
            return;
        }
        self.schema_edit = Some(edit);
        if run {
            self.run_schema_edit();
        }
    }

    pub(super) fn open_table_designer(&mut self, connection_id: uuid::Uuid, schema: String) {
        let engine = self
            .store
            .get(connection_id)
            .map(|config| config.engine)
            .unwrap_or(EngineKind::Sqlite);
        let id_type = match engine {
            EngineKind::Postgres => "SERIAL",
            EngineKind::Mysql | EngineKind::SqlServer => "BIGINT",
            _ => "INTEGER",
        };
        let text_type = match engine {
            EngineKind::Postgres | EngineKind::Sqlite => "TEXT",
            EngineKind::Mysql => "VARCHAR(255)",
            EngineKind::SqlServer => "NVARCHAR(255)",
            _ => "TEXT",
        };
        self.table_designer = Some(TableDesigner {
            connection_id,
            schema,
            table_name: "new_table".into(),
            columns: vec![
                DesignerColumn {
                    name: "id".into(),
                    type_name: id_type.into(),
                    not_null: true,
                    is_pk: true,
                    default_val: String::new(),
                },
                DesignerColumn {
                    name: "name".into(),
                    type_name: text_type.into(),
                    not_null: false,
                    is_pk: false,
                    default_val: String::new(),
                },
            ],
        });
    }

    pub(super) fn show_table_designer_dialog(&mut self) {
        let Some(mut designer) = self.table_designer.clone() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut create = false;
        let mut add_col = false;
        let mut remove_col = None;
        let ctx = self.ctx.clone();

        egui::Window::new("Design Table")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .min_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(crate::theme::sheet_title_frame(&ctx))
            .show(&ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Table Name:");
                    ui.add(egui::TextEdit::singleline(&mut designer.table_name).desired_width(200.0));
                    if !designer.schema.is_empty() {
                        ui.label(format!("in schema '{}'", designer.schema));
                    }
                });
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Columns").strong());
                
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for (idx, col) in designer.columns.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut col.name).hint_text("column_name").desired_width(120.0));
                                ui.add(egui::TextEdit::singleline(&mut col.type_name).hint_text("data_type").desired_width(110.0));
                                ui.checkbox(&mut col.is_pk, "PK");
                                ui.checkbox(&mut col.not_null, "NOT NULL");
                                ui.add(egui::TextEdit::singleline(&mut col.default_val).hint_text("Default").desired_width(80.0));
                                if ui.button("✕").clicked() {
                                    remove_col = Some(idx);
                                }
                            });
                        }
                    });

                if ui.button("+ Add Column").clicked() {
                    add_col = true;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    let can_create = !designer.table_name.trim().is_empty() && !designer.columns.is_empty();
                    if ui.add_enabled(can_create, egui::Button::new("Create Table")).clicked() {
                        create = true;
                    }
                });
            });

        if add_col {
            designer.columns.push(DesignerColumn {
                name: format!("col_{}", designer.columns.len() + 1),
                type_name: "TEXT".into(),
                not_null: false,
                is_pk: false,
                default_val: String::new(),
            });
        }
        if let Some(idx) = remove_col {
            if designer.columns.len() > 1 {
                designer.columns.remove(idx);
            }
        }

        if !open || cancel {
            self.table_designer = None;
            return;
        }
        self.table_designer = Some(designer.clone());

        if create {
            self.execute_create_table(designer);
        }
    }

    fn execute_create_table(&mut self, designer: TableDesigner) {
        let Some(engine) = self.store.get(designer.connection_id).map(|config| config.engine) else {
            return;
        };
        let target = match tablex_core::qualified_name(engine, &designer.schema, &designer.table_name) {
            Ok(t) => t,
            Err(e) => {
                self.push_toast(e.to_string());
                return;
            }
        };
        let mut col_defs = Vec::new();
        for col in &designer.columns {
            let col_name = match tablex_core::quote_ident(engine, col.name.trim()) {
                Ok(q) => q,
                Err(_) => col.name.trim().to_string(),
            };
            let mut def = format!("{col_name} {}", col.type_name.trim());
            if col.is_pk {
                def.push_str(" PRIMARY KEY");
            } else if col.not_null {
                def.push_str(" NOT NULL");
            }
            if !col.default_val.trim().is_empty() {
                def.push_str(&format!(" DEFAULT {}", col.default_val.trim()));
            }
            col_defs.push(def);
        }
        let sql = format!("CREATE TABLE {target} (\n    {}\n);", col_defs.join(",\n    "));
        let req = self.alloc_request();
        let conn_id = designer.connection_id;
        let schema_name = designer.schema.clone();
        let table_name = designer.table_name.clone();
        let initial_cols: Vec<tablex_core::ColumnInfo> = designer
            .columns
            .iter()
            .map(|col| tablex_core::ColumnInfo {
                name: col.name.trim().to_string(),
                type_name: col.type_name.trim().to_string(),
            })
            .collect();
        self.log_on_connection(conn_id, &sql);
        self.engine.execute(req, conn_id, sql, 1);
        self.table_designer = None;
        self.push_toast(format!("Created table {table_name}"));
        self.load_schema(conn_id, &schema_name);
        self.open_table(conn_id, &schema_name, &table_name);
        if let Some(tab) = self.tabs.iter_mut().find(|t| {
            t.connection_id == Some(conn_id)
                && t.schema == schema_name
                && t.table == table_name
        }) {
            tab.structure_columns = initial_cols.clone();
            tab.known_columns = initial_cols.iter().map(|c| c.name.clone()).collect();
            if tab.result.is_none() {
                tab.result = Some(tablex_core::ResultSet {
                    columns: initial_cols,
                    rows: Vec::new(),
                    truncated: false,
                });
            }
        }
    }

    fn schema_preview(&self, edit: &SchemaEdit) -> Result<String, String> {
        let Some(index) = self.active_table_index() else {
            return Err("Open a table first.".into());
        };
        let tab = &self.tabs[index];
        let Some(connection_id) = tab.connection_id else {
            return Err("Connect to a database first.".into());
        };
        let engine = self
            .store
            .get(connection_id)
            .map(|config| config.engine)
            .unwrap_or(EngineKind::Sqlite);
        table_sql::schema_change_sql(engine, &tab.schema, &tab.table, &edit.change())
    }

    fn run_schema_edit(&mut self) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(edit) = self.schema_edit.clone() else {
            return;
        };
        let sql = match self.schema_preview(&edit) {
            Ok(sql) => sql,
            Err(err) => {
                self.push_toast(err);
                return;
            }
        };
        let Some(index) = self.active_table_index() else {
            return;
        };
        let Some(connection_id) = self.tabs[index].connection_id else {
            self.push_toast("Connect to a database first.");
            return;
        };
        let schema = self.tabs[index].schema.clone();
        self.schema_edit = None;
        self.commit_failed = false;
        let tab_id = self.tabs[index].id;
        let request = self.alloc_request();
        self.note_table_sql(index, &sql);
        self.commit_requests.insert(request, tab_id);
        self.engine.execute(request, connection_id, sql, 1);
        self.status = "Saving…".into();
        self.load_schema(connection_id, &schema);
        self.request_tick();
    }

    pub(super) fn paint_sql_find_bar(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let pal = crate::theme::palette(ui.visuals().dark_mode);
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, pal.chrome);
        let mut close = false;
        let mut next = false;
        let mut prev = false;
        let mut replace_one = false;
        let mut replace_all = false;
        let mut child =
            ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 3.0))));
        child.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Find").color(pal.text_muted).size(12.0));
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.find_query)
                        .desired_width(220.0)
                        .hint_text("Find in SQL")
                        .id(ui.make_persistent_id("sql-find")),
                );
                if self.focus_find {
                    response.request_focus();
                    self.focus_find = false;
                }
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    next = true;
                }
                if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                if ui.button("Next").clicked() {
                    next = true;
                }
                if ui.button("Previous").clicked() {
                    prev = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Replace")
                        .color(pal.text_muted)
                        .size(12.0),
                );
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.find_replace)
                        .desired_width(220.0)
                        .hint_text("Replace with")
                        .id(ui.make_persistent_id("sql-replace")),
                );
                if self.focus_replace {
                    response.request_focus();
                    self.focus_replace = false;
                }
                if ui.button("Replace").clicked() {
                    replace_one = true;
                }
                if ui.button("Replace All").clicked() {
                    replace_all = true;
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.find_open = false;
        } else if replace_all {
            self.replace_in_sql(true);
        } else if replace_one {
            self.replace_in_sql(false);
        } else if next {
            self.find_in_sql(true);
        } else if prev {
            self.find_in_sql(false);
        }
    }
}

impl SchemaEdit {
    fn change(&self) -> SchemaChange {
        match self.kind {
            SchemaKind::AddColumn => SchemaChange::AddColumn {
                name: self.name.clone(),
                type_name: self.type_name.clone(),
                not_null: self.not_null,
                default_val: self.default_val.clone(),
                is_pk: self.is_pk,
                is_unique: self.is_unique,
            },
            SchemaKind::RenameColumn => SchemaChange::RenameColumn {
                from: self.name.clone(),
                to: self.extra.clone(),
            },
            SchemaKind::DropColumn => SchemaChange::DropColumn {
                name: self.name.clone(),
            },
            SchemaKind::AddIndex => SchemaChange::AddIndex {
                name: self.name.clone(),
                columns: self.extra.clone(),
            },
            SchemaKind::DropIndex => SchemaChange::DropIndex {
                name: self.name.clone(),
            },
        }
    }
}

fn labeled(ui: &mut egui::Ui, label: &str, text: &mut String) {
    ui.horizontal(|ui| {
        ui.add_sized([88.0, 20.0], egui::Label::new(label));
        ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(280.0)
                .id_salt(("schema-field", label)),
        );
    });
}

fn materialize_grid(tab: &Tab) -> Option<(Vec<String>, Vec<Vec<CellValue>>)> {
    let result = tab.result.as_ref()?;
    let columns: Vec<String> = result
        .columns
        .iter()
        .map(|column| column.name.clone())
        .collect();
    let mut rows = result.rows.clone();
    for (row, cells) in &tab.pending {
        let Some(line) = rows.get_mut(*row) else {
            continue;
        };
        for (name, value) in cells {
            let Some(column) = columns.iter().position(|item| item == name) else {
                continue;
            };
            if let Some(slot) = line.get_mut(column) {
                *slot = pending_cell(value);
            }
        }
    }
    for map in &tab.pending_inserts {
        let line = columns
            .iter()
            .map(|name| match map.get(name) {
                Some(value) => pending_cell(value),
                None => CellValue::Null,
            })
            .collect();
        rows.push(line);
    }
    Some((columns, rows))
}

fn pending_cell(value: &PendingValue) -> CellValue {
    match value {
        PendingValue::Null => CellValue::Null,
        PendingValue::Text(text) => CellValue::Text(text.clone()),
        other => CellValue::Text(table_sql::pending_display(other)),
    }
}

fn tsv_rows(rows: &[Vec<CellValue>]) -> String {
    let mut lines = Vec::new();
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .map(|cell| match cell {
                CellValue::Null => "NULL".to_string(),
                CellValue::Text(text) => text.replace(['\t', '\n', '\r'], " "),
            })
            .collect();
        lines.push(cells.join("\t"));
    }
    lines.join("\n")
}

fn json_rows(columns: &[String], rows: &[Vec<CellValue>]) -> String {
    let mut objects = Vec::with_capacity(rows.len());
    for row in rows {
        let mut map = serde_json::Map::with_capacity(columns.len());
        for (idx, col) in columns.iter().enumerate() {
            let val = match row.get(idx) {
                Some(CellValue::Text(s)) => serde_json::Value::String(s.clone()),
                Some(CellValue::Null) | None => serde_json::Value::Null,
            };
            map.insert(col.clone(), val);
        }
        objects.push(serde_json::Value::Object(map));
    }
    if objects.len() == 1 {
        serde_json::to_string_pretty(&objects[0]).unwrap_or_default()
    } else {
        serde_json::to_string_pretty(&objects).unwrap_or_default()
    }
}

/// `NULL` is a null cell. An empty field is an empty string. Other text stays text.
pub(super) fn parse_paste_table(text: &str) -> Vec<Vec<PendingValue>> {
    let mut rows = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let cells = line
            .split('\t')
            .map(|cell| {
                if cell == "NULL" {
                    PendingValue::Null
                } else {
                    PendingValue::Text(cell.to_string())
                }
            })
            .collect();
        rows.push(cells);
    }
    rows
}

pub(super) fn read_clipboard(ctx: &egui::Context) -> Option<String> {
    crate::edit_keys::read_clipboard(ctx)
}

/// Replace every case-insensitive ASCII match. The search does not wrap inside itself.
pub(super) fn replace_all_ascii(
    haystack: &str,
    needle: &str,
    replacement: &str,
) -> (String, usize) {
    if needle.is_empty() {
        return (haystack.to_string(), 0);
    }
    let chars: Vec<char> = haystack.chars().collect();
    let needle_chars: Vec<char> = needle.chars().map(|ch| ch.to_ascii_lowercase()).collect();
    let width = needle_chars.len();
    if width == 0 || width > chars.len() {
        return (haystack.to_string(), 0);
    }
    let mut out = String::new();
    let mut index = 0;
    let mut count = 0;
    while index + width <= chars.len() {
        let matched = chars[index..index + width]
            .iter()
            .zip(needle_chars.iter())
            .all(|(hay, pin)| hay.to_ascii_lowercase() == *pin);
        if matched {
            out.push_str(replacement);
            index += width;
            count += 1;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out.extend(chars[index..].iter());
    (out, count)
}

fn splice_chars(haystack: &str, start: usize, end: usize, replacement: &str) -> String {
    let chars: Vec<char> = haystack.chars().collect();
    let start = start.min(chars.len());
    let end = end.min(chars.len()).max(start);
    let mut out = String::new();
    out.extend(chars[..start].iter());
    out.push_str(replacement);
    out.extend(chars[end..].iter());
    out
}

/// Case-insensitive ASCII search. Returns char indexes `[start, end)`.
pub(super) fn find_ascii(
    haystack: &str,
    needle: &str,
    from: usize,
    forward: bool,
) -> Option<(usize, usize)> {
    let chars: Vec<char> = haystack.chars().collect();
    let needle: Vec<char> = needle.chars().flat_map(|ch| ch.to_lowercase()).collect();
    let n = needle.len();
    if n == 0 || n > chars.len() {
        return None;
    }
    let last = chars.len() - n;
    let start = from.min(chars.len());
    let matches = |at: usize| {
        chars[at..at + n]
            .iter()
            .zip(needle.iter())
            .all(|(hay, pin)| hay.to_ascii_lowercase() == *pin)
    };
    if forward {
        let begin = start.min(last + 1);
        for at in begin..=last {
            if matches(at) {
                return Some((at, at + n));
            }
        }
        for at in 0..begin.min(last + 1) {
            if matches(at) {
                return Some((at, at + n));
            }
        }
    } else {
        let begin = start.min(chars.len()).saturating_sub(1).min(last);
        for at in (0..=begin).rev() {
            if matches(at) {
                return Some((at, at + n));
            }
        }
        for at in (begin + 1..=last).rev() {
            if matches(at) {
                return Some((at, at + n));
            }
        }
    }
    None
}

pub(super) fn grid_cell_text(tab: &Tab, row: usize, column: usize) -> String {
    let Some(result) = tab.result.as_ref() else {
        return String::new();
    };
    let name = result
        .columns
        .get(column)
        .map(|column| column.name.as_str())
        .unwrap_or("");
    let base = result.rows.len();
    if row >= base {
        return match tab
            .pending_inserts
            .get(row - base)
            .and_then(|map| map.get(name))
        {
            Some(PendingValue::Text(text)) => text.clone(),
            Some(PendingValue::Null) | None => String::new(),
            Some(other) => table_sql::pending_display(other),
        };
    }
    if let Some(value) = tab.pending.get(&row).and_then(|cells| cells.get(name)) {
        return match value {
            PendingValue::Text(text) => text.clone(),
            PendingValue::Null => String::new(),
            other => table_sql::pending_display(other),
        };
    }
    match result.rows.get(row).and_then(|cells| cells.get(column)) {
        Some(CellValue::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_distinguishes_null_and_empty() {
        let rows = parse_paste_table("Ada\tNULL\t\nGrace\t\tNew York\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0], PendingValue::Text("Ada".into()));
        assert_eq!(rows[0][1], PendingValue::Null);
        assert_eq!(rows[0][2], PendingValue::Text(String::new()));
        assert_eq!(rows[1][1], PendingValue::Text(String::new()));
        assert_eq!(rows[1][2], PendingValue::Text("New York".into()));
    }

    #[test]
    fn find_wraps_and_ignores_ascii_case() {
        let sql = "select Name from customers";
        let (start, end) = find_ascii(sql, "name", 0, true).unwrap();
        assert_eq!(&sql[start..end], "Name");
        let again = find_ascii(sql, "name", end, true).unwrap();
        assert_eq!(again, (start, end));
        let prev = find_ascii(sql, "FROM", end, false).unwrap();
        assert_eq!(&sql[prev.0..prev.1], "from");
    }

    #[test]
    fn replace_all_keeps_unmatched_text() {
        let (next, count) = replace_all_ascii("Name name NAME", "name", "city");
        assert_eq!(count, 3);
        assert_eq!(next, "city city city");
    }

    #[test]
    fn json_rows_formats_single_object_and_array() {
        let cols = vec!["id".to_string(), "name".to_string()];
        let one = vec![vec![CellValue::Text("1".into()), CellValue::Null]];
        let one_json: serde_json::Value = serde_json::from_str(&json_rows(&cols, &one)).unwrap();
        assert_eq!(one_json, serde_json::json!({"id": "1", "name": null}));

        let two = vec![
            vec![CellValue::Text("1".into()), CellValue::Text("Ada".into())],
            vec![CellValue::Text("2".into()), CellValue::Null],
        ];
        let two_json: serde_json::Value = serde_json::from_str(&json_rows(&cols, &two)).unwrap();
        assert_eq!(
            two_json,
            serde_json::json!([
                {"id": "1", "name": "Ada"},
                {"id": "2", "name": null}
            ])
        );
    }
}
