//! Import planning: CSV parsing and SQL generation.
//!
//! The UI and the engine both call this module. It does not open a database.
//! Generated statements quote identifiers and literals so a cell cannot break
//! out of the script.

use std::fs;
use std::path::Path;

use crate::config::EngineKind;
use crate::quote::{qualified_name, quote_ident};
use crate::{Error, Result};

/// How many data rows one preview or script will carry.
pub const IMPORT_ROW_CAP: usize = 2_000;

/// Sources shown in the import wizard.
///
/// CSV files and another database are implemented. The other kinds stay in the
/// menu so the wizard matches the full flow, and the UI says they are not in
/// this version yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        matches!(self, Self::Database | Self::Csv)
    }
}

/// What to do with one source when it reaches the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportAction {
    Create,
    Append,
}

impl ImportAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Create => "Create table",
            Self::Append => "Append rows",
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

/// Read a UTF-8 CSV (or similarly delimited) file.
pub fn read_delimited_file(
    path: &Path,
    delimiter: Option<u8>,
    has_header: bool,
) -> Result<ParsedSheet> {
    let mut text = fs::read_to_string(path)?;
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    let label = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "import".to_string());
    let delimiter = delimiter.unwrap_or_else(|| detect_delimiter(&text));
    parse_delimited(&label, &text, delimiter, has_header)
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

/// Parse an in-memory delimited document.
pub fn parse_delimited(
    source_label: &str,
    text: &str,
    delimiter: u8,
    has_header: bool,
) -> Result<ParsedSheet> {
    let records = parse_records(text, delimiter)?;
    let records: Vec<Vec<String>> = records
        .into_iter()
        .filter(|record| record.iter().any(|field| !field.is_empty()))
        .collect();
    if records.is_empty() {
        return Err(Error::msg(format!("{source_label} has no rows")));
    }
    let width = records.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return Err(Error::msg(format!("{source_label} has no columns")));
    }
    let (headers, data) = if has_header {
        let header = records[0].clone();
        (header, records.into_iter().skip(1).collect::<Vec<_>>())
    } else {
        (
            (1..=width).map(|index| format!("col_{index}")).collect(),
            records,
        )
    };
    let mut used = Vec::new();
    let columns: Vec<String> = (0..width)
        .map(|index| {
            let raw = headers.get(index).map(String::as_str).unwrap_or("");
            let name = sanitize_ident(raw, index + 1, &used);
            used.push(name.clone());
            name
        })
        .collect();
    let mut truncated = false;
    let mut rows = Vec::new();
    for record in data {
        if rows.len() >= IMPORT_ROW_CAP {
            truncated = true;
            break;
        }
        let mut row = Vec::with_capacity(width);
        for index in 0..width {
            let field = record.get(index).map(String::as_str).unwrap_or("");
            row.push(Some(field.to_string()));
        }
        rows.push(row);
    }
    Ok(ParsedSheet {
        source_label: source_label.to_string(),
        columns,
        rows,
        truncated,
    })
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
    if limited.len() > IMPORT_ROW_CAP {
        limited.truncate(IMPORT_ROW_CAP);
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
    for mapping in mappings {
        if mapping.columns.is_empty() {
            return Err(Error::msg(format!(
                "{} has no columns",
                mapping.source_label
            )));
        }
        let table = sanitize_ident(&mapping.target_table, 1, &[]);
        let qualified = qualified_name(engine, schema, &table)?;
        let quoted_cols: Vec<String> = mapping
            .columns
            .iter()
            .map(|column| quote_ident(engine, column))
            .collect::<Result<Vec<_>>>()?;
        if mapping.action == ImportAction::Create {
            let defs: Vec<String> = mapping
                .columns
                .iter()
                .zip(quoted_cols.iter())
                .enumerate()
                .map(|(index, (_name, quoted))| {
                    let samples = mapping.rows.iter().filter_map(|row| row.get(index));
                    format!("{quoted} {}", infer_type(engine, samples))
                })
                .collect();
            statements.push(format!(
                "CREATE TABLE {qualified} (\n  {}\n)",
                defs.join(",\n  ")
            ));
        }
        if mapping.rows.is_empty() {
            continue;
        }
        let column_list = quoted_cols.join(", ");
        for chunk in mapping.rows.chunks(40) {
            let values = chunk
                .iter()
                .map(|row| {
                    let cells = (0..mapping.columns.len())
                        .map(|index| match row.get(index) {
                            Some(Some(text)) => quote_literal(engine, text),
                            _ => "NULL".to_string(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("({cells})")
                })
                .collect::<Vec<_>>()
                .join(",\n  ");
            statements.push(format!(
                "INSERT INTO {qualified} ({column_list}) VALUES\n  {values}"
            ));
        }
    }
    if statements.is_empty() {
        return Err(Error::msg("The mapping produced no SQL."));
    }
    let text = statements
        .iter()
        .map(|statement| format!("{statement};"))
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(ImportScript { statements, text })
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
                } else if ch == '#' {
                    mode = DumpMode::LineComment;
                    buf.push(ch);
                    index += 1;
                } else if ch == '\'' {
                    note_code(&mut saw_code, &mut start_line, line);
                    mode = DumpMode::Single;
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
                } else if let Some((tag, len)) = dollar_open(&chars, index) {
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
            DumpMode::Single => {
                if ch == '\n' {
                    line += 1;
                }
                if ch == '\\' && index + 1 < chars.len() {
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
    Single,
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
    let mut end = index + 1;
    while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    if chars.get(end) != Some(&'$') {
        return None;
    }
    let tag: String = chars[index..=end].iter().collect();
    Some((tag, end - index + 1))
}

/// Split a script on semicolons that are outside single-quoted literals.
pub fn split_statements(script: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut chars = script.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            current.push(ch);
            if quoted && chars.peek() == Some(&'\'') {
                current.push(chars.next().unwrap_or('\''));
            } else {
                quoted = !quoted;
            }
            continue;
        }
        if ch == ';' && !quoted {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                statements.push(trimmed.to_string());
            }
            current.clear();
            continue;
        }
        current.push(ch);
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        statements.push(trimmed.to_string());
    }
    statements
}

fn infer_type<'a>(
    engine: EngineKind,
    samples: impl Iterator<Item = &'a Option<String>>,
) -> &'static str {
    let mut saw_int = false;
    let mut saw_float = false;
    for sample in samples.flatten() {
        if sample.is_empty() {
            continue;
        }
        if is_integer(sample) {
            saw_int = true;
            continue;
        }
        if is_float(sample) {
            saw_float = true;
            continue;
        }
        return "TEXT";
    }
    if saw_float {
        return match engine {
            EngineKind::Sqlite => "REAL",
            EngineKind::Postgres => "double precision",
            EngineKind::Mysql => "DOUBLE",
            EngineKind::SqlServer => "FLOAT",
            EngineKind::Redis => "TEXT",
        };
    }
    if saw_int {
        return match engine {
            EngineKind::Sqlite => "INTEGER",
            EngineKind::Postgres | EngineKind::Mysql => "BIGINT",
            EngineKind::SqlServer => "BIGINT",
            EngineKind::Redis => "TEXT",
        };
    }
    "TEXT"
}

fn is_integer(value: &str) -> bool {
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return false;
    }
    digits.len() <= 18
}

fn is_float(value: &str) -> bool {
    let digits = value.strip_prefix('-').unwrap_or(value);
    let mut parts = digits.split('.');
    let whole = parts.next().unwrap_or("");
    let frac = match parts.next() {
        Some(frac) => frac,
        None => return false,
    };
    parts.next().is_none()
        && !whole.is_empty()
        && !frac.is_empty()
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && frac.bytes().all(|byte| byte.is_ascii_digit())
}

fn quote_literal(engine: EngineKind, value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\'' => escaped.push_str("''"),
            '\\' if engine == EngineKind::Mysql => escaped.push_str("\\\\"),
            _ => escaped.push(ch),
        }
    }
    format!("'{escaped}'")
}

fn sanitize_ident(raw: &str, index: usize, used: &[String]) -> String {
    let mut name = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            name.push(ch.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    while name.ends_with('_') {
        name.pop();
    }
    if name.is_empty() || name.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        name = format!("col_{index}");
    }
    let base = name.clone();
    let mut candidate = name;
    let mut suffix = 2u32;
    while used.iter().any(|existing| existing == &candidate) {
        candidate = format!("{base}_{suffix}");
        suffix += 1;
    }
    candidate
}

fn parse_records(text: &str, delimiter: u8) -> Result<Vec<Vec<String>>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        if ch == '"' && field.is_empty() {
            quoted = true;
            continue;
        }
        if ch == delimiter as char {
            record.push(std::mem::take(&mut field));
            continue;
        }
        if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            record.push(std::mem::take(&mut field));
            records.push(std::mem::take(&mut record));
            continue;
        }
        field.push(ch);
    }
    if quoted {
        return Err(Error::msg("A quoted field was not closed"));
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            action: ImportAction::Create,
            target_table: "People".into(),
            columns: sheet.columns,
            rows: sheet.rows,
        };
        let script = script_for(EngineKind::Sqlite, "main", &[mapping]).unwrap();
        assert!(script.text.contains("CREATE TABLE \"people\""));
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
            action: ImportAction::Create,
            target_table: "stats".into(),
            columns: sheet.columns,
            rows: sheet.rows,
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
