//! Pure rules for the import mapping screen.
//!
//! File names, the column-map dialog, and the table/view checkboxes are decided
//! here so they can be tested without opening a window.

use std::path::Path;

use tablex_core::{ColumnInfo, ColumnMapEntry, ImportAction, RelationKind, SourceKind};

/// File format TableX can import, from the extension.
pub(super) fn kind_for_path(path: &Path) -> Option<SourceKind> {
    match file_extension(path)?.as_str() {
        "csv" | "tsv" | "txt" => Some(SourceKind::Csv),
        "jsonl" | "ndjson" => Some(SourceKind::JsonLines),
        "json" => Some(SourceKind::Json),
        "xlsx" | "xlsm" => Some(SourceKind::Excel),
        "xml" => Some(SourceKind::Xml),
        _ => None,
    }
}

/// Source name shown in the mapping grid. Splits on `/` and `\` so a Windows
/// path keeps its stem when the check runs on another operating system.
pub(super) fn file_stem_label(path: &Path) -> String {
    let text = path.to_string_lossy();
    let name = text.rsplit(['/', '\\']).next().unwrap_or(text.as_ref());
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && !ext.contains('/') => stem,
        _ => name,
    };
    if stem.is_empty() {
        "import".to_string()
    } else {
        stem.to_string()
    }
}

/// Split a drop or a multi-select into files to add and files to reject.
pub(super) fn partition_dropped(
    paths: &[std::path::PathBuf],
) -> (Vec<std::path::PathBuf>, Vec<String>) {
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for path in paths {
        if kind_for_path(path).is_some() {
            accepted.push(path.clone());
        } else {
            rejected.push(path.display().to_string());
        }
    }
    (accepted, rejected)
}

/// One row in the column-map dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ColumnMapRow {
    pub include: bool,
    pub source: String,
    pub target: String,
    pub type_name: String,
}

/// Defaults for the column map.
///
/// A new table keeps every source column. An existing table pre-matches
/// same-named columns case-insensitively and leaves the rest unchecked.
pub(super) fn default_column_map(
    source_columns: &[String],
    source_types: &[String],
    existing: Option<&[ColumnInfo]>,
) -> Vec<ColumnMapRow> {
    source_columns
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let inferred = source_types.get(index).cloned().unwrap_or_default();
            match existing.and_then(|columns| {
                columns
                    .iter()
                    .find(|column| column.name.eq_ignore_ascii_case(source.trim()))
            }) {
                Some(column) => ColumnMapRow {
                    include: true,
                    source: source.clone(),
                    target: column.name.clone(),
                    type_name: column.type_name.clone(),
                },
                None => ColumnMapRow {
                    include: existing.is_none(),
                    source: source.clone(),
                    target: if existing.is_none() {
                        source.clone()
                    } else {
                        String::new()
                    },
                    type_name: inferred,
                },
            }
        })
        .collect()
}

/// OK is blocked while an included row is empty or two included rows share a target.
pub(super) fn validate_column_map(rows: &[ColumnMapRow]) -> Result<(), String> {
    let included = rows.iter().filter(|row| row.include).collect::<Vec<_>>();
    if included.is_empty() {
        return Err("Include at least one column.".into());
    }
    if included
        .iter()
        .any(|row| row.source.trim().is_empty() || row.target.trim().is_empty())
    {
        return Err("Each included column needs a source and a target.".into());
    }
    for (index, row) in included.iter().enumerate() {
        let target = row.target.trim();
        if included
            .iter()
            .skip(index + 1)
            .any(|other| other.target.trim().eq_ignore_ascii_case(target))
        {
            return Err(format!(
                "Target column \"{target}\" is used more than once."
            ));
        }
    }
    Ok(())
}

pub(super) fn column_map_entries(rows: &[ColumnMapRow]) -> Vec<ColumnMapEntry> {
    rows.iter()
        .map(|row| ColumnMapEntry {
            source: row.source.clone(),
            target: row.target.clone(),
            include: row.include,
        })
        .collect()
}

pub(super) fn included_column_count(rows: &[ColumnMapRow]) -> usize {
    rows.iter().filter(|row| row.include).count()
}

/// An existing table name appends. A name that is not in the schema creates.
pub(super) fn action_for_target_name(name: &str, existing_tables: &[String]) -> ImportAction {
    let trimmed = name.trim();
    if !trimmed.is_empty()
        && existing_tables
            .iter()
            .any(|table| table.eq_ignore_ascii_case(trimmed))
    {
        ImportAction::Append
    } else {
        ImportAction::CreateOrAppend
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceSelect {
    AllTables,
    AllViews,
    RemoveAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ListedSource {
    pub schema: String,
    pub name: String,
    pub kind: RelationKind,
    pub checked: bool,
}

/// Apply All tables / All views / Remove all to the rows in one database.
pub(super) fn apply_source_select(
    rows: &mut [ListedSource],
    select: SourceSelect,
    database: Option<&str>,
) {
    let database = database.map(str::trim).filter(|name| !name.is_empty());
    for row in rows.iter_mut() {
        if let Some(database) = database {
            if !row.schema.eq_ignore_ascii_case(database) {
                continue;
            }
        }
        match select {
            SourceSelect::AllTables if row.kind == RelationKind::Table => row.checked = true,
            SourceSelect::AllViews if row.kind == RelationKind::View => row.checked = true,
            SourceSelect::RemoveAll => row.checked = false,
            _ => {}
        }
    }
}

fn file_extension(path: &Path) -> Option<String> {
    let text = path.to_string_lossy();
    let name = text.rsplit(['/', '\\']).next().unwrap_or(text.as_ref());
    let (_, ext) = name.rsplit_once('.')?;
    if ext.is_empty() || ext.contains('/') || ext.contains('\\') {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn path(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    #[test]
    fn three_paths_keep_their_stems() {
        let paths = [
            path("/tmp/orders.csv"),
            path(r"C:\Users\ada\Cities.TSV"),
            path("/home/ada/notes.txt"),
        ];
        let (accepted, rejected) = partition_dropped(&paths);
        assert_eq!(kind_for_path(&paths[0]), Some(SourceKind::Csv));
        assert!(rejected.is_empty());
        let stems: Vec<String> = accepted.iter().map(|path| file_stem_label(path)).collect();
        assert_eq!(stems, vec!["orders", "Cities", "notes"]);
    }

    #[test]
    fn unsupported_extension_is_rejected() {
        let (accepted, rejected) = partition_dropped(&[
            path("/tmp/photo.png"),
            path("data.CSV"),
            path("events.JSONL"),
            path(r"C:\book.xlsx"),
        ]);
        assert_eq!(accepted.len(), 3);
        assert_eq!(file_stem_label(&accepted[0]), "data");
        assert_eq!(kind_for_path(&accepted[1]), Some(SourceKind::JsonLines));
        assert_eq!(kind_for_path(&accepted[2]), Some(SourceKind::Excel));
        assert_eq!(rejected, vec!["/tmp/photo.png".to_string()]);
    }

    #[test]
    fn existing_table_prematches_case_insensitively() {
        let existing = vec![
            ColumnInfo {
                name: "id".into(),
                type_name: "BIGINT".into(),
            },
            ColumnInfo {
                name: "Name".into(),
                type_name: "text".into(),
            },
        ];
        let rows = default_column_map(
            &["Id".into(), "name".into(), "extra".into()],
            &["BIGINT".into(), "text".into(), "TEXT".into()],
            Some(&existing),
        );
        assert!(rows[0].include && rows[0].target == "id" && rows[0].type_name == "BIGINT");
        assert!(rows[1].include && rows[1].target == "Name" && rows[1].type_name == "text");
        assert!(!rows[2].include);
        assert!(rows[2].target.is_empty());
        assert_eq!(rows[2].type_name, "TEXT");
    }

    #[test]
    fn new_table_keeps_every_source_column() {
        let rows = default_column_map(
            &["Id".into(), "City".into()],
            &["BIGINT".into(), "TEXT".into()],
            None,
        );
        assert!(rows.iter().all(|row| row.include));
        assert_eq!(rows[0].target, "Id");
        assert_eq!(rows[1].type_name, "TEXT");
    }

    #[test]
    fn column_map_blocks_duplicates_and_empty_cells() {
        let mut rows = default_column_map(
            &["id".into(), "name".into()],
            &["BIGINT".into(), "TEXT".into()],
            None,
        );
        rows[1].target = "id".into();
        assert!(validate_column_map(&rows)
            .unwrap_err()
            .contains("more than once"));
        rows[1].target.clear();
        assert!(validate_column_map(&rows)
            .unwrap_err()
            .contains("source and a target"));
        rows[0].include = false;
        rows[1].include = false;
        assert!(validate_column_map(&rows)
            .unwrap_err()
            .contains("at least one"));
        rows[1].include = true;
        rows[1].target = "name".into();
        assert!(validate_column_map(&rows).is_ok());
        let entries = column_map_entries(&rows);
        assert!(!entries[0].include);
        assert!(entries[1].include);
        assert_eq!(included_column_count(&rows), 1);
    }

    #[test]
    fn reset_is_the_default_map() {
        let source = vec!["id".into(), "city".into()];
        let types = vec!["BIGINT".into(), "TEXT".into()];
        let edited = vec![ColumnMapRow {
            include: false,
            source: "id".into(),
            target: String::new(),
            type_name: String::new(),
        }];
        assert_ne!(edited, default_column_map(&source, &types, None));
        let reset = default_column_map(&source, &types, None);
        assert_eq!(reset.len(), 2);
        assert!(reset.iter().all(|row| row.include));
    }

    #[test]
    fn choosing_an_existing_table_appends() {
        let tables = vec!["Users".into(), "orders".into()];
        assert_eq!(
            action_for_target_name("users", &tables),
            ImportAction::Append
        );
        assert_eq!(
            action_for_target_name("fresh_import", &tables),
            ImportAction::CreateOrAppend
        );
    }

    #[test]
    fn source_buttons_check_tables_views_or_nothing() {
        let mut rows = vec![
            ListedSource {
                schema: "public".into(),
                name: "orders".into(),
                kind: RelationKind::Table,
                checked: false,
            },
            ListedSource {
                schema: "public".into(),
                name: "order_totals".into(),
                kind: RelationKind::View,
                checked: false,
            },
            ListedSource {
                schema: "other".into(),
                name: "kept".into(),
                kind: RelationKind::Table,
                checked: true,
            },
        ];
        apply_source_select(&mut rows, SourceSelect::AllTables, Some("public"));
        assert!(rows[0].checked);
        assert!(!rows[1].checked);
        assert!(rows[2].checked);
        apply_source_select(&mut rows, SourceSelect::AllViews, Some("public"));
        assert!(rows[1].checked);
        apply_source_select(&mut rows, SourceSelect::RemoveAll, Some("public"));
        assert!(!rows[0].checked);
        assert!(!rows[1].checked);
        assert!(rows[2].checked);
    }
}
