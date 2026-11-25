//! One cell-value menu for the grid and the record sidebar.
//!
//! Items, order, labels, enabled state, and shortcuts depend only on the
//! column's type, nullability, default, and whether the surface can edit.
//! SQL keywords stay uppercase (`NULL`, `DEFAULT`, `NOW()`, `TRUE`, `FALSE`).
//! Commands use title case (`Empty`, `Date Picker…`, `Open in Editor`).

use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, CornerRadius, Sense, Stroke};
use tablex_core::{CellValue, ResultSet};

use crate::theme;

/// Popup width shared by both call sites.
pub const MENU_WIDTH: f32 = 220.0;
/// Minimum row width so `Open in Editor` and the Copy shortcut fit.
pub const MENU_MIN_WIDTH: f32 = 208.0;

/// Facts the menu is allowed to see. Nothing here says which surface opened it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueMenuSpec<'a> {
    pub type_name: &'a str,
    pub nullable: bool,
    pub has_default: bool,
    pub editable: bool,
    pub foreign_key: Option<&'a str>,
}

/// Nullability and default presence parsed from a structure result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnMeta {
    pub nullable: bool,
    pub has_default: bool,
    /// Declared type is a boolean (including MySQL `tinyint(1)` / SQLite `BOOLEAN`).
    /// The result-set type name is sometimes only `TINYINT` or `INTEGER`.
    pub boolean: bool,
    /// Foreign key target info, e.g. "users(id)"
    pub foreign_key: Option<String>,
}

impl Default for ColumnMeta {
    fn default() -> Self {
        // Unknown metadata: NULL stays available, DEFAULT stays off.
        Self {
            nullable: true,
            has_default: false,
            boolean: false,
            foreign_key: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Text,
    Temporal,
    Bool,
    Uuid,
    Json,
    Array,
    Bytes,
    Numeric,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueMenuEntry {
    Separator,
    Null,
    Empty,
    Default,
    Now,
    True,
    False,
    GenerateUuid,
    DatePicker,
    JsonEditor,
    ManualInput,
    Copy,
    Paste,
    OpenEditor,
    FollowForeignKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueMenuItem {
    pub entry: ValueMenuEntry,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub enabled: bool,
}

/// Classify a driver / catalog type name. Arrays are arrays, not their element type.
pub fn value_kind(type_name: &str) -> ValueKind {
    let raw = type_name.trim();
    if raw.is_empty() {
        return ValueKind::Other;
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("[]")
        || lower == "array"
        || lower.starts_with("array(")
        || lower.ends_with(" array")
    {
        return ValueKind::Array;
    }
    let head = lower.split('(').next().unwrap_or(&lower).trim();
    // Full type string, so `tinyint(1)` is a bool and bare `tinyint` is not.
    if is_bool_column(&lower) {
        ValueKind::Bool
    } else if is_uuid(head) {
        ValueKind::Uuid
    } else if is_json(head) {
        ValueKind::Json
    } else if is_bytes(head) {
        ValueKind::Bytes
    } else if is_temporal_name(&lower) {
        ValueKind::Temporal
    } else if is_text(head) {
        ValueKind::Text
    } else if is_numeric(head) {
        ValueKind::Numeric
    } else {
        ValueKind::Other
    }
}

pub fn copy_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘C"
    } else {
        "Ctrl+C"
    }
}

pub fn paste_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘V"
    } else {
        "Ctrl+V"
    }
}

/// Menu model. Both the grid and the sidebar render this and nothing else.
pub fn items(spec: &ValueMenuSpec<'_>) -> Vec<ValueMenuItem> {
    let kind = value_kind(spec.type_name);
    let write = spec.editable;
    let mut rows = Vec::with_capacity(12);
    rows.push(row(
        ValueMenuEntry::Null,
        "NULL",
        "",
        write && spec.nullable,
    ));
    if kind == ValueKind::Text {
        rows.push(row(ValueMenuEntry::Empty, "Empty", "", write));
    }
    rows.push(row(
        ValueMenuEntry::Default,
        "DEFAULT",
        "",
        write && spec.has_default,
    ));
    if kind == ValueKind::Temporal {
        rows.push(row(ValueMenuEntry::Now, "NOW()", "", write));
    }
    if kind == ValueKind::Bool {
        rows.push(row(ValueMenuEntry::True, "TRUE", "", write));
        rows.push(row(ValueMenuEntry::False, "FALSE", "", write));
    }
    if kind == ValueKind::Uuid {
        rows.push(row(
            ValueMenuEntry::GenerateUuid,
            "Generate UUID",
            "",
            write,
        ));
    }
    rows.push(separator());
    if kind == ValueKind::Temporal {
        rows.push(row(ValueMenuEntry::DatePicker, "Date Picker…", "", write));
    }
    if kind == ValueKind::Json {
        rows.push(row(ValueMenuEntry::JsonEditor, "JSON Editor…", "", write));
    }
    rows.push(row(ValueMenuEntry::ManualInput, "Manual Input…", "", write));
    rows.push(separator());
    if spec.foreign_key.is_some() {
        rows.push(row(ValueMenuEntry::FollowForeignKey, "Go to Referenced Row ↗", "", true));
    }
    rows.push(row(ValueMenuEntry::Copy, "Copy", copy_shortcut(), true));
    rows.push(row(ValueMenuEntry::Paste, "Paste", paste_shortcut(), write));
    rows.push(row(ValueMenuEntry::OpenEditor, "Open in Editor", "", true));
    rows
}

/// Paint `items` and return the entry that was chosen, including Copy via its shortcut.
pub fn show_value_menu(ui: &mut egui::Ui, items: &[ValueMenuItem]) -> Option<ValueMenuEntry> {
    let mut picked = None;
    for item in items {
        if item.entry == ValueMenuEntry::Separator {
            separator_row(ui);
            continue;
        }
        if menu_row(ui, item) {
            picked = Some(item.entry);
        }
    }
    if picked.is_none() && !ui.is_sizing_pass() {
        let copy = ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::C));
        if copy
            && items
                .iter()
                .any(|item| item.entry == ValueMenuEntry::Copy && item.enabled)
        {
            picked = Some(ValueMenuEntry::Copy);
        }
        let paste = ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::V));
        if paste
            && items
                .iter()
                .any(|item| item.entry == ValueMenuEntry::Paste && item.enabled)
        {
            picked = Some(ValueMenuEntry::Paste);
        }
    }
    if picked.is_some() {
        ui.close();
    }
    note_menu_pointer_click(ui);
    picked
}

/// Structure-query rows → per-column nullability and whether a default expression exists.
pub fn parse_column_meta(result: &Option<ResultSet>) -> HashMap<String, ColumnMeta> {
    let mut map = HashMap::new();
    let Some(set) = result else {
        return map;
    };
    let name_at = set
        .columns
        .iter()
        .position(|column| column.name.eq_ignore_ascii_case("name"))
        .unwrap_or(0);
    let null_at = set.columns.iter().position(|column| {
        let name = column.name.to_ascii_lowercase();
        name == "nullable" || name == "is_nullable" || name == "notnull"
    });
    let Some(null_at) = null_at else {
        return map;
    };
    let default_at = set.columns.iter().position(|column| {
        let name = column.name.to_ascii_lowercase();
        name == "default" || name == "column_default" || name == "dflt_value"
    });
    let type_at = set.columns.iter().position(|column| {
        let name = column.name.to_ascii_lowercase();
        name == "type" || name == "column_type" || name == "data_type" || name == "type_name"
    });
    let fk_at = set.columns.iter().position(|column| {
        let name = column.name.to_ascii_lowercase();
        name == "foreign_key" || name == "fk"
    });
    for row in &set.rows {
        let name = match row.get(name_at) {
            Some(CellValue::Text(text)) if !text.is_empty() => text.clone(),
            _ => continue,
        };
        let nullable = match row.get(null_at) {
            Some(CellValue::Text(text)) => {
                let lower = text.trim().to_ascii_lowercase();
                lower == "yes" || lower == "true" || lower == "1" || lower.is_empty()
            }
            Some(CellValue::Null) | None => true,
        };
        let has_default = default_at.is_some_and(|index| match row.get(index) {
            Some(CellValue::Text(text)) => !text.trim().is_empty(),
            Some(CellValue::Null) | None => false,
        });
        let boolean = type_at.is_some_and(|index| match row.get(index) {
            Some(CellValue::Text(text)) => is_bool_column(text),
            Some(CellValue::Null) | None => false,
        });
        let foreign_key = fk_at.and_then(|index| match row.get(index) {
            Some(CellValue::Text(text)) if !text.trim().is_empty() => Some(text.trim().to_string()),
            _ => None,
        });
        map.insert(
            name,
            ColumnMeta {
                nullable,
                has_default,
                boolean,
                foreign_key,
            },
        );
    }
    map
}

pub fn parse_structure_columns(result: &Option<ResultSet>) -> Vec<tablex_core::ColumnInfo> {
    let mut columns = Vec::new();
    let Some(set) = result else {
        return columns;
    };
    let name_at = set
        .columns
        .iter()
        .position(|column| column.name.eq_ignore_ascii_case("name"))
        .unwrap_or(0);
    let type_at = set.columns.iter().position(|column| {
        let name = column.name.to_ascii_lowercase();
        name == "type" || name == "column_type" || name == "data_type" || name == "type_name"
    });
    for row in &set.rows {
        let name = match row.get(name_at) {
            Some(CellValue::Text(text)) if !text.is_empty() => text.clone(),
            _ => continue,
        };
        let type_name = type_at
            .and_then(|index| match row.get(index) {
                Some(CellValue::Text(text)) if !text.trim().is_empty() => Some(text.trim().to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "text".to_string());
        columns.push(tablex_core::ColumnInfo { name, type_name });
    }
    columns
}

fn row(
    entry: ValueMenuEntry,
    label: &'static str,
    shortcut: &'static str,
    enabled: bool,
) -> ValueMenuItem {
    ValueMenuItem {
        entry,
        label,
        shortcut,
        enabled,
    }
}

fn separator() -> ValueMenuItem {
    ValueMenuItem {
        entry: ValueMenuEntry::Separator,
        label: "",
        shortcut: "",
        enabled: false,
    }
}

/// Postgres `boolean` / `bool`, SQL Server `bit`, MySQL `BOOL` / `tinyint(1)`,
/// and SQLite declared types with bool affinity (`BOOLEAN`, `BOOL`).
///
/// `tinyint` and `tinyint(4)` stay integers. Arrays stay arrays.
pub fn is_bool_column(type_name: &str) -> bool {
    let raw = type_name.trim();
    if raw.is_empty() {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("[]")
        || lower == "array"
        || lower.starts_with("array(")
        || lower.ends_with(" array")
    {
        return false;
    }
    let compact: String = lower.split_whitespace().collect();
    if let Some(rest) = compact.strip_prefix("tinyint") {
        // MySQL BOOL/BOOLEAN are TINYINT(1). The display width is the signal.
        if rest == "(1)" || rest == "(1)unsigned" {
            return true;
        }
    }
    let head = lower.split('(').next().unwrap_or(&lower).trim();
    matches!(head, "bool" | "boolean" | "bit")
}

/// `TRUE` / `FALSE` / `1` / `0` / `t` / `f` / `yes` / `no`. Not `NULL` or `DEFAULT`.
pub fn parse_bool_token(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "t" | "true" | "y" | "yes" => Some(true),
        "0" | "f" | "false" | "n" | "no" => Some(false),
        _ => None,
    }
}

/// Which boolean-menu row matches a cell, including staged `DEFAULT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolToken {
    True,
    False,
    Null,
    Default,
}

pub fn bool_token_of_text(text: &str) -> Option<BoolToken> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("default") {
        return Some(BoolToken::Default);
    }
    if trimmed.eq_ignore_ascii_case("null") {
        return Some(BoolToken::Null);
    }
    parse_bool_token(trimmed).map(|flag| {
        if flag {
            BoolToken::True
        } else {
            BoolToken::False
        }
    })
}

pub fn bool_token_of_cell(cell: &CellValue) -> Option<BoolToken> {
    match cell {
        CellValue::Null => Some(BoolToken::Null),
        CellValue::Text(text) => bool_token_of_text(text),
    }
}

pub fn cell_matches_bool(cell: &CellValue, flag: bool) -> bool {
    match bool_token_of_cell(cell) {
        Some(BoolToken::True) => flag,
        Some(BoolToken::False) => !flag,
        _ => false,
    }
}

/// Cell text for a boolean column: `TRUE` / `FALSE` / `NULL` / `DEFAULT`.
pub fn bool_cell_label(cell: &CellValue) -> String {
    match bool_token_of_cell(cell) {
        Some(BoolToken::True) => "TRUE".into(),
        Some(BoolToken::False) => "FALSE".into(),
        Some(BoolToken::Null) => "NULL".into(),
        Some(BoolToken::Default) => "DEFAULT".into(),
        None => match cell {
            CellValue::Null => "NULL".into(),
            CellValue::Text(text) => text.clone(),
        },
    }
}

/// TablePlus boolean dropdown width.
pub const BOOL_MENU_WIDTH: f32 = 156.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoolMenuItem {
    pub entry: ValueMenuEntry,
    pub label: &'static str,
    pub enabled: bool,
    pub current: bool,
}

/// `TRUE`, `FALSE`, then a separator and `NULL` / `DEFAULT` only when they apply.
pub fn bool_menu(
    nullable: bool,
    has_default: bool,
    editable: bool,
    current: Option<BoolToken>,
) -> Vec<BoolMenuItem> {
    let mut rows = vec![
        bool_item(
            ValueMenuEntry::True,
            "TRUE",
            editable,
            current == Some(BoolToken::True),
        ),
        bool_item(
            ValueMenuEntry::False,
            "FALSE",
            editable,
            current == Some(BoolToken::False),
        ),
    ];
    let mut tail = Vec::new();
    if nullable {
        tail.push(bool_item(
            ValueMenuEntry::Null,
            "NULL",
            editable,
            current == Some(BoolToken::Null),
        ));
    }
    if has_default {
        tail.push(bool_item(
            ValueMenuEntry::Default,
            "DEFAULT",
            editable,
            current == Some(BoolToken::Default),
        ));
    }
    if !tail.is_empty() {
        rows.push(BoolMenuItem {
            entry: ValueMenuEntry::Separator,
            label: "",
            enabled: false,
            current: false,
        });
        rows.extend(tail);
    }
    rows
}

fn bool_item(
    entry: ValueMenuEntry,
    label: &'static str,
    enabled: bool,
    current: bool,
) -> BoolMenuItem {
    BoolMenuItem {
        entry,
        label,
        enabled,
        current,
    }
}

pub fn bool_menu_frame(style: &egui::Style) -> egui::Frame {
    let dark = style.visuals.dark_mode;
    let pal = theme::palette(dark);
    egui::Frame::popup(style)
        .corner_radius(CornerRadius::ZERO)
        .fill(if dark {
            Color32::from_rgb(44, 44, 46)
        } else {
            pal.elevated
        })
        .stroke(Stroke::new(
            1.0,
            if dark {
                Color32::from_rgb(72, 72, 76)
            } else {
                pal.separator
            },
        ))
        .inner_margin(egui::Margin::symmetric(4, 6))
        .shadow(style.visuals.window_shadow)
}

/// Id set for one frame when a primary click lands inside an open value menu.
/// The grid uses it so that click cannot also select the row underneath.
pub fn value_menu_click_id() -> egui::Id {
    egui::Id::unique("tablex-value-menu-pointer-click")
}

pub fn value_menu_pointer_click(ctx: &egui::Context) -> bool {
    ctx.data(|data| {
        data.get_temp(value_menu_click_id())
            .unwrap_or(false)
    })
}

pub fn clear_value_menu_pointer_click(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(value_menu_click_id(), false));
}

fn suppress_menu_pick_id() -> egui::Id {
    egui::Id::unique("tablex-suppress-value-menu-pick")
}

/// The click that opened a menu must not also choose the row under the pointer.
/// egui only reports `button_double_clicked` inside 6px and 0.3s; a slightly
/// moved second click still opens the menu and would otherwise hit TRUE.
pub fn suppress_value_menu_pick(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(suppress_menu_pick_id(), true));
}

pub fn clear_suppressed_value_menu_pick(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(suppress_menu_pick_id(), false));
}

/// Clicks only. Menu rows must not take keyboard focus, or the first Escape
/// is spent blurring the row and the menu stays up.
fn menu_item_sense(enabled: bool) -> Sense {
    if enabled {
        Sense::CLICK
    } else {
        Sense::hover()
    }
}

/// True when this frame's primary click is inside `rect`.
///
/// Widget `clicked()` uses the previous frame's hit test. A menu that just
/// opened (egui's first pass is not interactable) misses that test and the
/// click falls through to the grid. The pointer position is already on the row.
fn pointer_chose_row(ui: &egui::Ui, rect: egui::Rect) -> bool {
    if ui
        .data(|data| data.get_temp::<bool>(suppress_menu_pick_id()))
        .unwrap_or(false)
    {
        return false;
    }
    ui.input(|input| {
        if input
            .pointer
            .button_double_clicked(egui::PointerButton::Primary)
        {
            return false;
        }
        if !input.pointer.button_clicked(egui::PointerButton::Primary) {
            return false;
        }
        input
            .pointer
            .interact_pos()
            .is_some_and(|pos| rect.contains(pos))
    })
}

fn note_menu_pointer_click(ui: &egui::Ui) {
    let rect = ui.min_rect();
    if pointer_chose_row(ui, rect) {
        ui.ctx()
            .data_mut(|data| data.insert_temp(value_menu_click_id(), true));
    }
}

/// Paint the boolean dropdown. The current value is filled; hover moves the fill.
pub fn show_bool_menu(ui: &mut egui::Ui, items: &[BoolMenuItem]) -> Option<ValueMenuEntry> {
    // Consume Escape here and ask the popup to close so this press does not
    // fall through to "clear focus" only.
    if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        ui.close();
    }
    let pal = theme::palette(ui.visuals().dark_mode);
    let mut picked = None;
    let mut rows = Vec::new();
    for item in items {
        if item.entry == ValueMenuEntry::Separator {
            ui.add_space(4.0);
            let width = ui.available_width();
            let (line, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
            ui.painter().hline(
                line.x_range().shrink(8.0),
                line.center().y,
                Stroke::new(1.0, pal.separator),
            );
            ui.add_space(4.0);
            continue;
        }
        let width = ui.available_width().max(BOOL_MENU_WIDTH - 16.0);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, 30.0), menu_item_sense(item.enabled));
        rows.push((rect, response, item));
    }
    // Resting state (pointer still on the cell chevron) highlights the current
    // value. Once a row is hovered, the highlight follows that row.
    let any_hover = rows
        .iter()
        .any(|(_, response, item)| item.enabled && response.hovered());
    for (rect, response, item) in rows {
        let hot = (item.enabled && response.hovered()) || (item.current && !any_hover);
        if hot {
            let pill = rect.shrink2(egui::vec2(4.0, 1.0));
            ui.painter()
                .rect_filled(pill, CornerRadius::ZERO, pal.accent);
        }
        let color = if !item.enabled {
            pal.text_faint
        } else if hot {
            Color32::WHITE
        } else {
            pal.text
        };
        ui.painter().text(
            rect.left_center() + egui::vec2(14.0, 0.0),
            Align2::LEFT_CENTER,
            item.label,
            theme::ui(13.0),
            color,
        );
        if item.enabled && (response.clicked() || pointer_chose_row(ui, rect)) {
            picked = Some(item.entry);
        }
    }
    if picked.is_some() {
        ui.close();
    }
    note_menu_pointer_click(ui);
    picked
}

fn is_uuid(head: &str) -> bool {
    matches!(head, "uuid" | "uniqueidentifier")
}

fn is_json(head: &str) -> bool {
    matches!(head, "json" | "jsonb")
}

fn is_bytes(head: &str) -> bool {
    matches!(
        head,
        "bytea"
            | "blob"
            | "tinyblob"
            | "mediumblob"
            | "longblob"
            | "binary"
            | "varbinary"
            | "image"
            | "raw"
            | "byte"
    )
}

fn is_temporal_name(lower: &str) -> bool {
    if lower.contains("interval") {
        return false;
    }
    lower.contains("date") || lower.contains("time")
}

fn is_text(head: &str) -> bool {
    matches!(
        head,
        "text"
            | "varchar"
            | "char"
            | "character"
            | "character varying"
            | "nvarchar"
            | "nchar"
            | "ntext"
            | "national character"
            | "national character varying"
            | "citext"
            | "name"
            | "bpchar"
            | "clob"
            | "tinytext"
            | "mediumtext"
            | "longtext"
            | "string"
            | "nvarchar2"
            | "varchar2"
            | "xml"
    )
}

fn is_numeric(head: &str) -> bool {
    matches!(
        head,
        "int"
            | "integer"
            | "smallint"
            | "bigint"
            | "tinyint"
            | "mediumint"
            | "serial"
            | "bigserial"
            | "smallserial"
            | "float"
            | "real"
            | "double"
            | "double precision"
            | "numeric"
            | "decimal"
            | "number"
            | "money"
            | "smallmoney"
            | "int2"
            | "int4"
            | "int8"
            | "float4"
            | "float8"
            | "oid"
            | "year"
            | "dec"
            | "fixed"
    ) || head.starts_with("numeric")
        || head.starts_with("decimal")
        || (head.contains("int") && !head.contains("interval") && !head.contains("point"))
}

fn menu_row(ui: &mut egui::Ui, item: &ValueMenuItem) -> bool {
    let pal = theme::palette(ui.visuals().dark_mode);
    let width = ui.available_width().max(MENU_MIN_WIDTH - 24.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, 26.0), menu_item_sense(item.enabled));
    let hot = item.enabled && response.hovered();
    if hot {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.accent);
    }
    let color = if !item.enabled {
        pal.text_faint
    } else if hot {
        Color32::WHITE
    } else {
        pal.text
    };
    ui.painter().text(
        rect.left_center() + egui::vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        item.label,
        theme::ui(12.5),
        color,
    );
    if !item.shortcut.is_empty() {
        let hint = if hot { Color32::WHITE } else { pal.text_muted };
        ui.painter().text(
            rect.right_center() - egui::vec2(10.0, 0.0),
            Align2::RIGHT_CENTER,
            item.shortcut,
            theme::ui(11.5),
            hint,
        );
    }
    item.enabled && (response.clicked() || pointer_chose_row(ui, rect))
}

fn separator_row(ui: &mut egui::Ui) {
    let pal = theme::palette(ui.visuals().dark_mode);
    ui.add_space(4.0);
    let rect = ui.available_rect_before_wrap();
    let (line, _) = ui.allocate_exact_size(egui::vec2(rect.width(), 1.0), Sense::hover());
    ui.painter().hline(
        line.x_range().shrink(8.0),
        line.center().y,
        Stroke::new(1.0, pal.separator),
    );
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tablex_core::ColumnInfo;

    fn spec<'a>(
        type_name: &'a str,
        nullable: bool,
        has_default: bool,
        editable: bool,
    ) -> ValueMenuSpec<'a> {
        ValueMenuSpec {
            type_name,
            nullable,
            has_default,
            editable,
            foreign_key: None,
        }
    }

    fn describe(items: &[ValueMenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| {
                if item.entry == ValueMenuEntry::Separator {
                    "---".to_string()
                } else {
                    format!(
                        "{}|{}|{}",
                        item.label,
                        if item.enabled { "on" } else { "off" },
                        item.shortcut
                    )
                }
            })
            .collect()
    }

    fn expect(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).to_string()).collect()
    }

    #[test]
    fn grid_and_sidebar_build_the_same_menu_for_each_type() {
        let cases = [
            spec("timestamp without time zone", false, true, true),
            spec("timestamptz", true, false, true),
            spec("DATE", true, true, false),
            spec("text", true, false, true),
            spec("character varying(255)", false, true, true),
            spec("VARCHAR", true, false, false),
            spec("citext", true, false, true),
            spec("boolean", true, true, true),
            spec("bool", false, false, true),
            spec("bit", true, false, false),
            spec("uuid", true, false, true),
            spec("uniqueidentifier", false, true, true),
            spec("text[]", true, false, true),
            spec("integer[]", false, true, true),
            spec("ARRAY", true, false, true),
            spec("jsonb", true, true, true),
            spec("json", false, false, true),
            spec("JSON", true, false, false),
            spec("integer", false, false, true),
            spec("numeric(12,2)", true, true, true),
            spec("bigint", true, false, false),
            spec("bytea", true, false, true),
            spec("varbinary(max)", false, true, true),
            spec("blob", true, false, false),
        ];
        for case in cases {
            let grid = crate::grid::cell_value_menu(&case);
            let sidebar = crate::app::sidebar_value_menu(&case);
            assert_eq!(grid, sidebar, "menus diverged for type {}", case.type_name);
            assert_eq!(grid, items(&case), "call site left the shared model");
        }
    }

    #[test]
    fn timestamp_menu_matches_tableplus_keywords_and_editors() {
        let shortcut = copy_shortcut();
        let p_shortcut = paste_shortcut();
        let nullable_default = describe(&items(&spec(
            "timestamp without time zone",
            true,
            true,
            true,
        )));
        assert_eq!(
            nullable_default,
            expect(&[
                "NULL|on|",
                "DEFAULT|on|",
                "NOW()|on|",
                "---",
                "Date Picker…|on|",
                "Manual Input…|on|",
                "---",
                &format!("Copy|on|{shortcut}"),
                &format!("Paste|on|{p_shortcut}"),
                "Open in Editor|on|",
            ])
        );

        // NOT NULL and no default: the items stay, the writes grey out.
        let locked = describe(&items(&spec("timestamptz", false, false, true)));
        assert_eq!(
            locked,
            expect(&[
                "NULL|off|",
                "DEFAULT|off|",
                "NOW()|on|",
                "---",
                "Date Picker…|on|",
                "Manual Input…|on|",
                "---",
                &format!("Copy|on|{shortcut}"),
                &format!("Paste|on|{p_shortcut}"),
                "Open in Editor|on|",
            ])
        );

        let read_only = describe(&items(&spec("DATE", true, true, false)));
        assert!(read_only.iter().any(|line| line == "NULL|off|"));
        assert!(read_only.iter().any(|line| line == "DEFAULT|off|"));
        assert!(read_only.iter().any(|line| line == "NOW()|off|"));
        assert!(read_only.iter().any(|line| line == "Date Picker…|off|"));
        assert!(read_only
            .iter()
            .any(|line| line == &format!("Copy|on|{shortcut}")));
        assert!(read_only
            .iter()
            .any(|line| line == &format!("Paste|off|{p_shortcut}")));
        assert!(read_only.iter().any(|line| line == "Open in Editor|on|"));
    }

    #[test]
    fn text_bool_uuid_array_json_numeric_and_bytea_menus() {
        let shortcut = copy_shortcut();
        let p_shortcut = paste_shortcut();
        let tail = [
            "---".to_string(),
            format!("Copy|on|{shortcut}"),
            format!("Paste|on|{p_shortcut}"),
            "Open in Editor|on|".to_string(),
        ];

        let text = describe(&items(&spec("text", true, false, true)));
        assert_eq!(
            text,
            expect(&[
                "NULL|on|",
                "Empty|on|",
                "DEFAULT|off|",
                "---",
                "Manual Input…|on|",
                "---",
                &format!("Copy|on|{shortcut}"),
                &format!("Paste|on|{p_shortcut}"),
                "Open in Editor|on|",
            ])
        );
        let varchar = describe(&items(&spec("character varying(32)", false, true, true)));
        assert!(varchar.iter().any(|line| line == "NULL|off|"));
        assert!(varchar.iter().any(|line| line == "Empty|on|"));
        assert!(varchar.iter().any(|line| line == "DEFAULT|on|"));
        assert!(!varchar.iter().any(|line| line.starts_with("NOW()")));
        assert!(!varchar.iter().any(|line| line.starts_with("Date Picker")));

        let boolean = describe(&items(&spec("boolean", true, true, true)));
        assert_eq!(
            boolean,
            [
                "NULL|on|".to_string(),
                "DEFAULT|on|".to_string(),
                "TRUE|on|".to_string(),
                "FALSE|on|".to_string(),
                "---".to_string(),
                "Manual Input…|on|".to_string(),
            ]
            .into_iter()
            .chain(tail.clone())
            .collect::<Vec<_>>()
        );

        let uuid = describe(&items(&spec("uuid", false, false, true)));
        assert_eq!(
            uuid,
            [
                "NULL|off|".to_string(),
                "DEFAULT|off|".to_string(),
                "Generate UUID|on|".to_string(),
                "---".to_string(),
                "Manual Input…|on|".to_string(),
            ]
            .into_iter()
            .chain(tail.clone())
            .collect::<Vec<_>>()
        );
        assert!(!uuid.iter().any(|line| line.starts_with("Empty")));

        let array = describe(&items(&spec("text[]", true, false, true)));
        assert_eq!(
            array,
            [
                "NULL|on|".to_string(),
                "DEFAULT|off|".to_string(),
                "---".to_string(),
                "Manual Input…|on|".to_string(),
            ]
            .into_iter()
            .chain(tail.clone())
            .collect::<Vec<_>>()
        );

        let json = describe(&items(&spec("jsonb", true, false, true)));
        assert_eq!(
            json,
            [
                "NULL|on|".to_string(),
                "DEFAULT|off|".to_string(),
                "---".to_string(),
                "JSON Editor…|on|".to_string(),
                "Manual Input…|on|".to_string(),
            ]
            .into_iter()
            .chain(tail.clone())
            .collect::<Vec<_>>()
        );

        let integer = describe(&items(&spec("integer", false, false, true)));
        assert_eq!(
            integer,
            [
                "NULL|off|".to_string(),
                "DEFAULT|off|".to_string(),
                "---".to_string(),
                "Manual Input…|on|".to_string(),
            ]
            .into_iter()
            .chain(tail.clone())
            .collect::<Vec<_>>()
        );
        let numeric = describe(&items(&spec("numeric(10,2)", true, true, true)));
        assert!(numeric.iter().any(|line| line == "NULL|on|"));
        assert!(numeric.iter().any(|line| line == "DEFAULT|on|"));
        assert!(!numeric.iter().any(|line| line.starts_with("Empty")));

        let bytea = describe(&items(&spec("bytea", true, false, true)));
        assert_eq!(
            bytea,
            [
                "NULL|on|".to_string(),
                "DEFAULT|off|".to_string(),
                "---".to_string(),
                "Manual Input…|on|".to_string(),
            ]
            .into_iter()
            .chain(tail)
            .collect::<Vec<_>>()
        );
    }

    #[test]
    fn kind_does_not_leak_across_lookalike_names() {
        assert_eq!(
            value_kind("timestamp without time zone"),
            ValueKind::Temporal
        );
        assert_eq!(
            value_kind("timestamp(6) with time zone"),
            ValueKind::Temporal
        );
        assert_eq!(value_kind("interval"), ValueKind::Other);
        assert_eq!(value_kind("text[]"), ValueKind::Array);
        assert_eq!(
            value_kind("timestamp without time zone[]"),
            ValueKind::Array
        );
        assert_eq!(value_kind("ARRAY"), ValueKind::Array);
        assert_eq!(value_kind("character varying(255)"), ValueKind::Text);
        assert_eq!(value_kind("citext"), ValueKind::Text);
        assert_eq!(value_kind("name"), ValueKind::Text);
        assert_eq!(value_kind("boolean"), ValueKind::Bool);
        assert_eq!(value_kind("bit varying"), ValueKind::Other);
        assert_eq!(value_kind("uuid"), ValueKind::Uuid);
        assert_eq!(value_kind("uniqueidentifier"), ValueKind::Uuid);
        assert_eq!(value_kind("jsonb"), ValueKind::Json);
        assert_eq!(value_kind("numeric(12,2)"), ValueKind::Numeric);
        assert_eq!(value_kind("double precision"), ValueKind::Numeric);
        assert_eq!(value_kind("bytea"), ValueKind::Bytes);
        assert_eq!(value_kind("varbinary(max)"), ValueKind::Bytes);
    }

    #[test]
    fn structure_rows_record_nullability_and_defaults() {
        let set = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "name".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "nullable".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "default".into(),
                    type_name: "text".into(),
                },
            ],
            rows: vec![
                vec![
                    CellValue::Text("createdAt".into()),
                    CellValue::Text("NO".into()),
                    CellValue::Text("now()".into()),
                ],
                vec![
                    CellValue::Text("notes".into()),
                    CellValue::Text("YES".into()),
                    CellValue::Null,
                ],
                vec![
                    CellValue::Text("blank".into()),
                    CellValue::Text("YES".into()),
                    CellValue::Text("   ".into()),
                ],
            ],
            truncated: false,
        };
        let map = parse_column_meta(&Some(set));
        assert_eq!(
            map.get("createdAt"),
            Some(&ColumnMeta {
                nullable: false,
                has_default: true,
                boolean: false,
                foreign_key: None,
            })
        );
        assert_eq!(
            map.get("notes"),
            Some(&ColumnMeta {
                nullable: true,
                has_default: false,
                boolean: false,
                foreign_key: None,
            })
        );
        assert_eq!(
            map.get("blank"),
            Some(&ColumnMeta {
                nullable: true,
                has_default: false,
                boolean: false,
                foreign_key: None,
            })
        );
        assert!(parse_column_meta(&None).is_empty());
    }

    #[test]
    fn parse_structure_columns_extracts_ordered_column_info() {
        let set = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "name".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "type".into(),
                    type_name: "text".into(),
                },
            ],
            rows: vec![
                vec![
                    CellValue::Text("id".into()),
                    CellValue::Text("integer".into()),
                ],
                vec![
                    CellValue::Text("username".into()),
                    CellValue::Text("varchar(255)".into()),
                ],
            ],
            truncated: false,
        };
        let cols = parse_structure_columns(&Some(set));
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].name, "id");
        assert_eq!(cols[0].type_name, "integer");
        assert_eq!(cols[1].name, "username");
        assert_eq!(cols[1].type_name, "varchar(255)");
        assert!(parse_structure_columns(&None).is_empty());
    }

    #[test]
    fn bool_columns_cover_postgres_mysql_and_sqlite_declared_types() {
        assert!(is_bool_column("boolean"));
        assert!(is_bool_column("BOOL"));
        assert!(is_bool_column("Boolean"));
        assert!(is_bool_column("bit"));
        assert!(is_bool_column("tinyint(1)"));
        assert!(is_bool_column("TINYINT(1)"));
        assert!(is_bool_column("tinyint(1) unsigned"));
        assert!(is_bool_column("BOOLEAN"));
        assert!(!is_bool_column("tinyint"));
        assert!(!is_bool_column("tinyint(4)"));
        assert!(!is_bool_column("TINYINT(4)"));
        assert!(!is_bool_column("integer"));
        assert!(!is_bool_column("boolean[]"));
        assert!(!is_bool_column("bit varying"));
        assert_eq!(value_kind("tinyint(1)"), ValueKind::Bool);
        assert_eq!(value_kind("tinyint(1) unsigned"), ValueKind::Bool);
        assert_eq!(value_kind("BOOLEAN"), ValueKind::Bool);
        assert_eq!(value_kind("tinyint"), ValueKind::Numeric);
        assert_eq!(value_kind("tinyint(4)"), ValueKind::Numeric);
    }

    #[test]
    fn bool_tokens_normalize_driver_spellings() {
        assert_eq!(parse_bool_token("true"), Some(true));
        assert_eq!(parse_bool_token("FALSE"), Some(false));
        assert_eq!(parse_bool_token("1"), Some(true));
        assert_eq!(parse_bool_token("0"), Some(false));
        assert_eq!(parse_bool_token("t"), Some(true));
        assert_eq!(parse_bool_token("f"), Some(false));
        assert_eq!(parse_bool_token("yes"), Some(true));
        assert_eq!(parse_bool_token("no"), Some(false));
        assert_eq!(parse_bool_token("DEFAULT"), None);
        assert_eq!(parse_bool_token("NULL"), None);
        assert_eq!(
            bool_token_of_cell(&CellValue::Text("1".into())),
            Some(BoolToken::True)
        );
        assert_eq!(
            bool_token_of_cell(&CellValue::Null),
            Some(BoolToken::Null)
        );
        assert_eq!(
            bool_token_of_cell(&CellValue::Text("DEFAULT".into())),
            Some(BoolToken::Default)
        );
        assert!(cell_matches_bool(&CellValue::Text("true".into()), true));
        assert!(!cell_matches_bool(&CellValue::Text("0".into()), true));
        assert!(!cell_matches_bool(&CellValue::Null, false));
        assert_eq!(bool_cell_label(&CellValue::Text("1".into())), "TRUE");
        assert_eq!(bool_cell_label(&CellValue::Text("f".into())), "FALSE");
        assert_eq!(bool_cell_label(&CellValue::Null), "NULL");
    }

    fn bool_labels(items: &[BoolMenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| {
                if item.entry == ValueMenuEntry::Separator {
                    "---".to_string()
                } else {
                    format!(
                        "{}|{}|{}",
                        item.label,
                        if item.enabled { "on" } else { "off" },
                        if item.current { "current" } else { "" }
                    )
                }
            })
            .collect()
    }

    #[test]
    fn bool_menu_matches_tableplus_and_omits_null_or_default_when_absent() {
        assert_eq!(
            bool_labels(&bool_menu(true, true, true, Some(BoolToken::True))),
            expect(&["TRUE|on|current", "FALSE|on|", "---", "NULL|on|", "DEFAULT|on|"])
        );
        assert_eq!(
            bool_labels(&bool_menu(true, false, true, Some(BoolToken::Null))),
            expect(&["TRUE|on|", "FALSE|on|", "---", "NULL|on|current"])
        );
        assert_eq!(
            bool_labels(&bool_menu(false, true, true, Some(BoolToken::False))),
            expect(&["TRUE|on|", "FALSE|on|current", "---", "DEFAULT|on|"])
        );
        assert_eq!(
            bool_labels(&bool_menu(false, false, true, Some(BoolToken::True))),
            expect(&["TRUE|on|current", "FALSE|on|"])
        );
        assert_eq!(
            bool_labels(&bool_menu(true, true, false, Some(BoolToken::True))),
            expect(&[
                "TRUE|off|current",
                "FALSE|off|",
                "---",
                "NULL|off|",
                "DEFAULT|off|",
            ])
        );
    }

    #[test]
    fn structure_type_marks_mysql_tinyint1_and_sqlite_boolean() {
        let set = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "name".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "type".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "nullable".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "default".into(),
                    type_name: "text".into(),
                },
            ],
            rows: vec![
                vec![
                    CellValue::Text("is_active".into()),
                    CellValue::Text("tinyint(1)".into()),
                    CellValue::Text("YES".into()),
                    CellValue::Text("1".into()),
                ],
                vec![
                    CellValue::Text("flag".into()),
                    CellValue::Text("BOOLEAN".into()),
                    CellValue::Text("NO".into()),
                    CellValue::Null,
                ],
                vec![
                    CellValue::Text("qty".into()),
                    CellValue::Text("tinyint(4)".into()),
                    CellValue::Text("YES".into()),
                    CellValue::Null,
                ],
            ],
            truncated: false,
        };
        let map = parse_column_meta(&Some(set));
        assert!(map.get("is_active").unwrap().boolean);
        assert!(map.get("is_active").unwrap().nullable);
        assert!(map.get("is_active").unwrap().has_default);
        assert!(map.get("flag").unwrap().boolean);
        assert!(!map.get("flag").unwrap().nullable);
        assert!(!map.get("flag").unwrap().has_default);
        assert!(!map.get("qty").unwrap().boolean);
    }
}
