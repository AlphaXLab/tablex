//! Import planning: CSV parsing and SQL generation.
//!
//! The UI and the engine both call this module. It does not open a database.
//! Generated statements quote identifiers and literals so a cell cannot break
//! out of the script.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::EngineKind;
use crate::import_csv::{parse_csv_text, CsvReader};
use crate::import_plan::CsvOptions;
use crate::import_plan::{
    create_table_if_not_exists_sql, drop_table_sql, infer_column_type, insert_sql,
    name_for_new_table, sanitize_ident, truncate_table_sql, IMPORT_PREVIEW_ROWS,
};
use crate::{Error, Result};

pub use crate::import_plan::ImportAction;

/// Sources shown in the import wizard.
///
/// CSV, JSON, Excel, XML, and another database can run. Query and Archive stay
/// in the menu so the wizard matches the full flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    Database,
    JsonLines,
    Json,
    Csv,
    Excel,
    Xml,
    Query,
    Archive,
}

impl SourceKind {
    pub fn all() -> [Self; 8] {
        [
            Self::Database,
            Self::JsonLines,
            Self::Json,
            Self::Csv,
            Self::Excel,
            Self::Xml,
            Self::Query,
            Self::Archive,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Database => "Database",
            Self::JsonLines => "JSON lines / NDJSON",
            Self::Json => "JSON files",
            Self::Csv => "CSV files",
            Self::Excel => "MS Excel files",
            Self::Xml => "XML files",
            Self::Query => "Query",
            Self::Archive => "Archive",
        }
    }

    /// Kinds that can preview and run in this version.
    pub fn enabled(self) -> bool {
        matches!(
            self,
            Self::Database
                | Self::Csv
                | Self::JsonLines
                | Self::Json
                | Self::Excel
                | Self::Xml
        )
    }

    /// Extensions the file picker offers for this kind.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Csv => &["csv", "tsv", "txt"],
            Self::JsonLines => &["jsonl", "ndjson"],
            Self::Json => &["json"],
            Self::Excel => &["xlsx", "xlsm"],
            Self::Xml => &["xml"],
            Self::Database | Self::Query | Self::Archive => &[],
        }
    }
}

/// One delimited file or one database result, ready to map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSheet {
    pub source_label: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub truncated: bool,
}

impl ParsedSheet {
    pub fn preview_text(&self) -> String {
        let sample = self
            .rows
            .first()
            .map(|row| {
                row.iter()
                    .take(4)
                    .map(|cell| cell.as_deref().unwrap_or("NULL"))
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
            .unwrap_or_default();
        let suffix = if self.truncated { "+" } else { "" };
        if sample.is_empty() {
            format!("{} row{suffix}", self.rows.len())
        } else {
            let sample: String = sample.chars().take(72).collect();
            format!("{} row{suffix} · {sample}", self.rows.len())
        }
    }
}

/// Read a preview of a delimited file. Stops at [`IMPORT_PREVIEW_ROWS`].
///
/// The streaming import uses [`CsvReader`] and does not apply this cap.
pub fn read_delimited_file(
    path: &Path,
    delimiter: Option<u8>,
    has_header: bool,
) -> Result<ParsedSheet> {
    read_delimited_file_with(
        path,
        &CsvOptions {
            delimiter,
            has_header,
            ..CsvOptions::default()
        },
    )
}

/// Preview a delimited file with the CSV options from the wizard.
pub fn read_delimited_file_with(path: &Path, options: &CsvOptions) -> Result<ParsedSheet> {
    let label = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "import".to_string());
    let mut reader = CsvReader::open(path, options)?;
    let mut rows = Vec::new();
    let mut truncated = false;
    while rows.len() < IMPORT_PREVIEW_ROWS {
        let batch = reader.next_batch(IMPORT_PREVIEW_ROWS - rows.len())?;
        if batch.is_empty() {
            break;
        }
        rows.extend(batch);
    }
    if rows.len() >= IMPORT_PREVIEW_ROWS {
        let extra = reader.next_batch(1)?;
        if !extra.is_empty() {
            truncated = true;
        }
    }
    if reader.raw_columns().is_empty() {
        return Err(Error::msg(format!("{label} has no columns")));
    }
    Ok(ParsedSheet {
        source_label: label,
        columns: reader.raw_columns().to_vec(),
        rows,
        truncated,
    })
}

/// Pick a delimiter by how consistently it splits the first lines.
pub fn detect_delimiter(text: &str) -> u8 {
    let candidates = [b',', b';', b'\t', b'|'];
    let mut best = b',';
    let mut best_score = 0i32;
    for delimiter in candidates {
        let mut counts = Vec::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()).take(12) {
            counts.push(split_rough(line, delimiter));
        }
        if counts.len() < 1 {
            continue;
        }
        let width = counts[0];
        if width < 2 {
            continue;
        }
        let stable = counts.iter().filter(|count| **count == width).count();
        let score = stable as i32 * 10 + width as i32;
        if score > best_score {
            best_score = score;
            best = delimiter;
        }
    }
    best
}

fn split_rough(line: &str, delimiter: u8) -> usize {
    let mut fields = 1usize;
    let mut quoted = false;
    for byte in line.bytes() {
        if byte == b'"' {
            quoted = !quoted;
        } else if byte == delimiter && !quoted {
            fields += 1;
        }
    }
    fields
}

/// Parse an in-memory delimited document, capped at the preview size.
pub fn parse_delimited(
    source_label: &str,
    text: &str,
    delimiter: u8,
    has_header: bool,
) -> Result<ParsedSheet> {
    parse_csv_text(
        source_label,
        text,
        &CsvOptions {
            delimiter: Some(delimiter),
            has_header,
            empty_as_null: false,
            trim: false,
            infer_types: true,
        },
        Some(IMPORT_PREVIEW_ROWS),
    )
}

/// Build a sheet from a query result. `None` cells become SQL NULL.
pub fn sheet_from_cells(
    source_label: impl Into<String>,
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    truncated: bool,
) -> ParsedSheet {
    let mut used = Vec::new();
    let columns = if columns.is_empty() {
        vec!["col_1".to_string()]
    } else {
        columns
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let name = sanitize_ident(&name, index + 1, &used);
                used.push(name.clone());
                name
            })
            .collect()
    };
    let mut limited = rows;
    let mut truncated = truncated;
    if limited.len() > IMPORT_PREVIEW_ROWS {
        limited.truncate(IMPORT_PREVIEW_ROWS);
        truncated = true;
    }
    ParsedSheet {
        source_label: source_label.into(),
        columns,
        rows: limited,
        truncated,
    }
}

/// One mapped source in the wizard grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableMapping {
    pub source_label: String,
    pub action: ImportAction,
    pub target_table: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    /// When false, generated CREATE uses the dialect text type for every column.
    pub infer_types: bool,
    /// True when `rows` stopped at the preview cap and the source has more.
    pub truncated: bool,
}

/// CREATE TABLE / INSERT statements, plus the script text shown in the wizard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportScript {
    pub statements: Vec<String>,
    pub text: String,
}

pub fn script_for(
    engine: EngineKind,
    schema: &str,
    mappings: &[TableMapping],
) -> Result<ImportScript> {
    if mappings.is_empty() {
        return Err(Error::msg("Nothing is mapped. Preview a source first."));
    }
    let mut statements = Vec::new();
    statements.push(
        "-- Preview script (at most 100 rows per source). Run streams the full source and does not execute this text."
            .to_string(),
    );
    for mapping in mappings {
        if mapping.columns.is_empty() {
            return Err(Error::msg(format!(
                "{} has no columns",
                mapping.source_label
            )));
        }
        if mapping.truncated {
            statements.push(format!(
                "-- {} preview is truncated to the first {IMPORT_PREVIEW_ROWS} rows",
                mapping.source_label
            ));
        }
        // Created tables are sanitized. Append and truncate keep the typed name
        // so a mixed-case table such as "Users" is not rewritten to "users".
        let table = match mapping.action {
            ImportAction::Append | ImportAction::TruncateImport => {
                let name = mapping.target_table.trim();
                if name.is_empty() {
                    return Err(Error::msg("Target table name is empty"));
                }
                name.to_string()
            }
            ImportAction::CreateOrAppend | ImportAction::DropCreate => {
                name_for_new_table(&mapping.target_table)
            }
        };
        let types = column_types(engine, mapping);
        let pairs: Vec<(String, String)> = mapping
            .columns
            .iter()
            .cloned()
            .zip(types.iter().cloned())
            .collect();
        match mapping.action {
            ImportAction::CreateOrAppend => {
                statements.push(create_table_if_not_exists_sql(
                    engine, schema, &table, &pairs,
                )?);
            }
            ImportAction::DropCreate => {
                statements.push(drop_table_sql(engine, schema, &table)?);
                statements.push(create_table_if_not_exists_sql(
                    engine, schema, &table, &pairs,
                )?);
            }
            ImportAction::TruncateImport => {
                statements.push(truncate_table_sql(engine, schema, &table)?);
            }
            ImportAction::Append => {}
        }
        if mapping.rows.is_empty() {
            continue;
        }
        for chunk in mapping.rows.chunks(40) {
            statements.push(insert_sql(
                engine,
                schema,
                &table,
                &mapping.columns,
                &types,
                chunk,
            )?);
        }
    }
    let executable: Vec<String> = statements
        .iter()
        .filter(|statement| !statement.starts_with("--"))
        .cloned()
        .collect();
    if executable.is_empty() {
        return Err(Error::msg("The mapping produced no SQL."));
    }
    let text = statements
        .iter()
        .map(|statement| {
            if statement.starts_with("--") {
                statement.clone()
            } else {
                format!("{statement};")
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(ImportScript {
        statements: executable,
        text,
    })
}

fn column_types(engine: EngineKind, mapping: &TableMapping) -> Vec<String> {
    mapping
        .columns
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let samples = mapping
                .rows
                .iter()
                .filter_map(|row| row.get(index))
                .filter_map(|cell| cell.as_deref());
            infer_column_type(engine, mapping.infer_types, samples)
        })
        .collect()
}

/// One statement from a dump, with the 1-based line where it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlPiece {
    pub sql: String,
    pub line: usize,
}

/// Split a SQL dump on semicolons that are outside quotes, comments, and dollar bodies.
///
/// Handles doubled quotes, MySQL backslash escapes, `--` and `#` line comments,
/// `/* */` block comments (including nested ones), and PostgreSQL `$tag$` bodies.
pub fn split_sql_dump(script: &str) -> Vec<SqlPiece> {
    split_sql_dump_for(script, None)
}

/// Dialect-aware SQL splitter.
///
/// Only applies MySQL `#` comments and `\'` escapes for MySQL (or generic dumps),
/// and only opens PostgreSQL `$tag$` quotes outside identifiers.
pub fn split_sql_dump_for(script: &str, engine: Option<EngineKind>) -> Vec<SqlPiece> {
    let allow_hash_comment = matches!(engine, None | Some(EngineKind::Mysql));
    let allow_backslash_escape = matches!(engine, None | Some(EngineKind::Mysql));
    let allow_dollar_quote = matches!(engine, None | Some(EngineKind::Postgres));

    let chars: Vec<char> = script.chars().collect();
    let mut index = 0;
    let mut line = 1usize;
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut start_line = 1usize;
    let mut saw_code = false;
    let mut mode = DumpMode::Code;
    while index < chars.len() {
        let ch = chars[index];
        match mode {
            DumpMode::Code => {
                if ch == '\n' {
                    line += 1;
                    buf.push(ch);
                    index += 1;
                } else if starts_with(&chars, index, "--") {
                    mode = DumpMode::LineComment;
                    buf.push_str("--");
                    index += 2;
                } else if starts_with(&chars, index, "/*") {
                    mode = DumpMode::Block(1);
                    buf.push_str("/*");
                    index += 2;
                } else if ch == '#' && allow_hash_comment {
                    mode = DumpMode::LineComment;
                    buf.push(ch);
                    index += 1;
                } else if ch == '\'' {
                    note_code(&mut saw_code, &mut start_line, line);
                    let is_pg_escape_str = matches!(engine, Some(EngineKind::Postgres))
                        && index > 0
                        && matches!(chars[index - 1], 'e' | 'E')
                        && (index == 1
                            || !(chars[index - 2].is_ascii_alphanumeric()
                                || chars[index - 2] == '_'));
                    mode = DumpMode::Single {
                        backslash_escape: allow_backslash_escape || is_pg_escape_str,
                    };
                    buf.push(ch);
                    index += 1;
                } else if ch == '"' {
                    note_code(&mut saw_code, &mut start_line, line);
                    mode = DumpMode::Double;
                    buf.push(ch);
                    index += 1;
                } else if ch == '`' {
                    note_code(&mut saw_code, &mut start_line, line);
                    mode = DumpMode::Tick;
                    buf.push(ch);
                    index += 1;
                } else if allow_dollar_quote
                    && dollar_open(&chars, index).is_some()
                {
                    let (tag, len) = dollar_open(&chars, index).unwrap();
                    note_code(&mut saw_code, &mut start_line, line);
                    buf.push_str(&tag);
                    index += len;
                    mode = DumpMode::Dollar(tag);
                } else if ch == ';' {
                    push_piece(&mut out, &mut buf, &mut saw_code, start_line);
                    index += 1;
                } else {
                    if !ch.is_whitespace() {
                        note_code(&mut saw_code, &mut start_line, line);
                    }
                    buf.push(ch);
                    index += 1;
                }
            }
            DumpMode::LineComment => {
                buf.push(ch);
                index += 1;
                if ch == '\n' {
                    line += 1;
                    mode = DumpMode::Code;
                }
            }
            DumpMode::Block(depth) => {
                if ch == '\n' {
                    line += 1;
                    buf.push(ch);
                    index += 1;
                } else if starts_with(&chars, index, "/*") {
                    buf.push_str("/*");
                    index += 2;
                    mode = DumpMode::Block(depth + 1);
                } else if starts_with(&chars, index, "*/") {
                    buf.push_str("*/");
                    index += 2;
                    mode = if depth <= 1 {
                        DumpMode::Code
                    } else {
                        DumpMode::Block(depth - 1)
                    };
                } else {
                    buf.push(ch);
                    index += 1;
                }
            }
            DumpMode::Single { backslash_escape } => {
                if ch == '\n' {
                    line += 1;
                }
                if backslash_escape && ch == '\\' && index + 1 < chars.len() {
                    buf.push(ch);
                    buf.push(chars[index + 1]);
                    if chars[index + 1] == '\n' {
                        line += 1;
                    }
                    index += 2;
                    continue;
                }
                buf.push(ch);
                index += 1;
                if ch == '\'' {
                    if chars.get(index) == Some(&'\'') {
                        buf.push('\'');
                        index += 1;
                    } else {
                        mode = DumpMode::Code;
                    }
                }
            }
            DumpMode::Double => {
                if ch == '\n' {
                    line += 1;
                }
                buf.push(ch);
                index += 1;
                if ch == '"' {
                    if chars.get(index) == Some(&'"') {
                        buf.push('"');
                        index += 1;
                    } else {
                        mode = DumpMode::Code;
                    }
                }
            }
            DumpMode::Tick => {
                if ch == '\n' {
                    line += 1;
                }
                buf.push(ch);
                index += 1;
                if ch == '`' {
                    if chars.get(index) == Some(&'`') {
                        buf.push('`');
                        index += 1;
                    } else {
                        mode = DumpMode::Code;
                    }
                }
            }
            DumpMode::Dollar(ref tag) => {
                if ch == '\n' {
                    line += 1;
                }
                if starts_with(&chars, index, tag) {
                    buf.push_str(tag);
                    index += tag.chars().count();
                    mode = DumpMode::Code;
                } else {
                    buf.push(ch);
                    index += 1;
                }
            }
        }
    }
    push_piece(&mut out, &mut buf, &mut saw_code, start_line);
    out
}

enum DumpMode {
    Code,
    LineComment,
    Block(u32),
    Single { backslash_escape: bool },
    Double,
    Tick,
    Dollar(String),
}

fn note_code(saw_code: &mut bool, start_line: &mut usize, line: usize) {
    if !*saw_code {
        *start_line = line;
    }
    *saw_code = true;
}

fn push_piece(out: &mut Vec<SqlPiece>, buf: &mut String, saw_code: &mut bool, start_line: usize) {
    let sql = buf.trim().to_string();
    if *saw_code && !sql.is_empty() {
        out.push(SqlPiece {
            sql,
            line: start_line,
        });
    }
    buf.clear();
    *saw_code = false;
}

fn starts_with(chars: &[char], index: usize, needle: &str) -> bool {
    let needle: Vec<char> = needle.chars().collect();
    if index + needle.len() > chars.len() {
        return false;
    }
    chars[index..index + needle.len()] == needle
}

fn dollar_open(chars: &[char], index: usize) -> Option<(String, usize)> {
    if chars.get(index) != Some(&'$') {
        return None;
    }
    // A dollar-quoted string cannot start in the middle of an identifier (e.g. `x$q$`).
    if index > 0 {
        let prev = chars[index - 1];
        if prev.is_ascii_alphanumeric() || prev == '_' || prev == '$' {
            return None;
        }
    }
    let mut end = index + 1;
    // Tag identifier (if non-empty) cannot start with a digit (e.g. `$1`).
    if let Some(&first) = chars.get(end) {
        if first != '$' && !(first.is_ascii_alphabetic() || first == '_') {
            return None;
        }
    }
    while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    if chars.get(end) != Some(&'$') {
        return None;
    }
    let tag: String = chars[index..=end].iter().collect();
    Some((tag, end - index + 1))
}

/// Split a script on semicolons that are outside quotes, comments, and dollar bodies.
pub fn split_statements(script: &str) -> Vec<String> {
    split_sql_dump(script)
        .into_iter()
        .map(|piece| piece.sql)
        .filter(|part| !part.is_empty())
        .collect()
}

/// Dialect-aware statement splitter for a specific database engine.
pub fn split_statements_for(script: &str, engine: EngineKind) -> Vec<String> {
    split_sql_dump_for(script, Some(engine))
        .into_iter()
        .map(|piece| piece.sql)
        .filter(|part| !part.is_empty())
        .collect()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_tabs_and_parses_tsv() {
        let text = "id\tname\n1\tAda\n2\tGrace\n";
        assert_eq!(detect_delimiter(text), b'\t');
        let sheet = parse_delimited("people", text, b'\t', true).unwrap();
        assert_eq!(sheet.columns, vec!["id", "name"]);
        assert_eq!(sheet.rows.len(), 2);
        assert_eq!(sheet.rows[1][1].as_deref(), Some("Grace"));
    }

    #[test]
    fn detects_semicolon_and_keeps_quoted_commas() {
        let text = "name;city;note\nAda;London;\"hello; world\"\n\"Grace Hopper\";New York;ok\n";
        assert_eq!(detect_delimiter(text), b';');
        let sheet = parse_delimited("people", text, b';', true).unwrap();
        assert_eq!(sheet.columns, vec!["name", "city", "note"]);
        assert_eq!(sheet.rows.len(), 2);
        assert_eq!(sheet.rows[0][2].as_deref(), Some("hello; world"));
        assert_eq!(sheet.rows[1][0].as_deref(), Some("Grace Hopper"));
    }

    #[test]
    fn headerless_csv_names_columns() {
        let sheet = parse_delimited("raw", "1,London\n2,Paris\n", b',', false).unwrap();
        assert_eq!(sheet.columns, vec!["col_1", "col_2"]);
        assert_eq!(sheet.rows.len(), 2);
    }

    #[test]
    fn script_creates_and_inserts_for_sqlite() {
        let sheet = parse_delimited(
            "people",
            "name,city\nAda,London\nGrace,New York\n",
            b',',
            true,
        )
        .unwrap();
        let mapping = TableMapping {
            source_label: sheet.source_label,
            action: ImportAction::CreateOrAppend,
            target_table: "People".into(),
            columns: sheet.columns,
            rows: sheet.rows,
            infer_types: true,
            truncated: false,
        };
        let script = script_for(EngineKind::Sqlite, "main", &[mapping]).unwrap();
        assert!(script.text.contains("CREATE TABLE IF NOT EXISTS \"people\""));
        assert!(script.text.contains("\"name\" TEXT"));
        assert!(script.text.contains("INSERT INTO \"people\""));
        assert!(script.text.contains("'New York'"));
        assert!(!script.text.contains("CREATE TABLE \"People\""));
        let again = script_for(
            EngineKind::Sqlite,
            "main",
            &[TableMapping {
                source_label: "people".into(),
                action: ImportAction::Append,
                target_table: "people".into(),
                columns: vec!["name".into()],
                rows: vec![vec![Some("Ada".into())]],
                infer_types: true,
                truncated: false,
            }],
        )
        .unwrap();
        assert!(!again.text.contains("CREATE TABLE"));
        assert_eq!(split_statements(&script.text).len(), 2);
    }

    #[test]
    fn quotes_literals_and_infers_numbers() {
        let sheet = parse_delimited(
            "stats",
            "count,total,code\n2,3.5,007\n4,1.0,008\n",
            b',',
            true,
        )
        .unwrap();
        let mapping = TableMapping {
            source_label: sheet.source_label,
            action: ImportAction::CreateOrAppend,
            target_table: "stats".into(),
            columns: sheet.columns,
            rows: sheet.rows,
            infer_types: true,
            truncated: false,
        };
        let script = script_for(EngineKind::Postgres, "public", &[mapping]).unwrap();
        assert!(script.text.contains("\"count\" BIGINT"));
        assert!(script.text.contains("\"total\" double precision"));
        assert!(script.text.contains("\"code\" TEXT"));
        assert!(script.text.contains("'007'"));
        assert!(script.text.contains("\"public\".\"stats\""));
    }

    #[test]
    fn split_ignores_semicolons_inside_strings() {
        let parts = split_statements("INSERT INTO t VALUES ('a;b');\nSELECT 1;");
        assert_eq!(parts.len(), 2);
        assert!(parts[0].contains("'a;b'"));
    }

    #[test]
    fn split_ignores_semicolons_inside_identifiers_and_comments() {
        let sql = "ALTER TABLE \"clients\" RENAME TO \"x; DROP TABLE orders; --\";\nSELECT 1;";
        let parts = split_statements(sql);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], "ALTER TABLE \"clients\" RENAME TO \"x; DROP TABLE orders; --\"");
        assert_eq!(parts[1], "SELECT 1");
    }

    #[test]
    fn split_statements_for_prevents_dialect_bypass() {
        // Postgres: x$q$ is an identifier, NOT a dollar quote opener.
        let pg_dollar = split_statements_for(
            "SELECT 1 AS x$q$; DELETE FROM orders WHERE id<5; SELECT 1 AS y$q$",
            EngineKind::Postgres,
        );
        assert_eq!(pg_dollar.len(), 3, "{pg_dollar:?}");
        assert_eq!(pg_dollar[1], "DELETE FROM orders WHERE id<5");

        // Postgres: # is bitwise XOR, NOT a MySQL line comment.
        let pg_hash = split_statements_for(
            "SELECT 1 # 1; DELETE FROM orders WHERE id<10",
            EngineKind::Postgres,
        );
        assert_eq!(pg_hash.len(), 2, "{pg_hash:?}");
        assert_eq!(pg_hash[1], "DELETE FROM orders WHERE id<10");

        // Postgres/SQLite: \' closes a standard single-quoted string literal.
        let pg_bs = split_statements_for(
            "SELECT 'a\\'; DELETE FROM orders; --'",
            EngineKind::Postgres,
        );
        assert_eq!(pg_bs.len(), 2, "{pg_bs:?}");
        assert_eq!(pg_bs[1], "DELETE FROM orders");
    }

    #[test]
    fn dump_split_keeps_quotes_comments_and_dollar_bodies() {
        let script = "\
-- header; not a split
SELECT 'a;b';
SELECT 1; -- trailing; still one
/* block; comment */
SELECT 2;
SELECT $$ body; still $$;
SELECT $fn$ BEGIN
  RETURN 'x;y';
END; $fn$;
SELECT 'it\\'s; fine';
# mysql; comment
SELECT 3;
";
        let parts = split_sql_dump(script);
        let sql: Vec<&str> = parts.iter().map(|piece| piece.sql.as_str()).collect();
        assert_eq!(parts.len(), 7, "{sql:?}");
        assert!(parts[0].sql.contains("'a;b'"), "{}", parts[0].sql);
        assert_eq!(parts[0].line, 2);
        assert!(parts[1].sql.contains("SELECT 1"), "{}", parts[1].sql);
        assert!(parts[2].sql.contains("SELECT 2"), "{}", parts[2].sql);
        assert!(parts[3].sql.contains("$$ body; still $$"), "{}", parts[3].sql);
        assert!(parts[4].sql.contains("RETURN 'x;y'"), "{}", parts[4].sql);
        assert!(parts[4].sql.contains("END;"), "{}", parts[4].sql);
        assert!(parts[5].sql.contains("it\\'s; fine") || parts[5].sql.contains("it's; fine"), "{}", parts[5].sql);
        assert!(parts[6].sql.contains("SELECT 3"), "{}", parts[6].sql);
        assert!(parts[6].line > parts[4].line);
    }
}
