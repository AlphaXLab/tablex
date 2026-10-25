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
}

/// Nullability and default presence parsed from a structure result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnMeta {
    pub nullable: bool,
    pub has_default: bool,
}

impl Default for ColumnMeta {
    fn default() -> Self {
        // Unknown metadata: NULL stays available, DEFAULT stays off.
        Self {
            nullable: true,
            has_default: false,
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
    OpenEditor,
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
    if is_bool(head) {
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
    rows.push(row(ValueMenuEntry::Copy, "Copy", copy_shortcut(), true));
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
    }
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
        map.insert(
            name,
            ColumnMeta {
                nullable,
                has_default,
            },
        );
    }
    map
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

fn is_bool(head: &str) -> bool {
    matches!(head, "bool" | "boolean" | "bit")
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
    let sense = if item.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.0), sense);
    let hot = item.enabled && response.hovered();
    if hot {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), pal.accent);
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
    item.enabled && response.clicked()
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
        assert!(read_only.iter().any(|line| line == "Open in Editor|on|"));
    }

    #[test]
    fn text_bool_uuid_array_json_numeric_and_bytea_menus() {
        let shortcut = copy_shortcut();
        let tail = [
            "---".to_string(),
            format!("Copy|on|{shortcut}"),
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
            })
        );
        assert_eq!(
            map.get("notes"),
            Some(&ColumnMeta {
                nullable: true,
                has_default: false,
            })
        );
        assert_eq!(
            map.get("blank"),
            Some(&ColumnMeta {
                nullable: true,
                has_default: false,
            })
        );
        assert!(parse_column_meta(&None).is_empty());
    }
}
