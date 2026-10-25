//! SQL planning for the streaming import.
//!
//! The live import and "Generate script" both go through these builders so the
//! four actions, the dialect limit clause, and the column intersection stay in
//! one place. Nothing here opens a database.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::EngineKind;
use crate::quote::{qualified_name, quote_ident};
use crate::result::ColumnInfo;
use crate::{Error, Result};

/// Options for one CSV source.
///
/// Empty cells stay empty strings unless `empty_as_null` is set. Trim is off
/// unless requested. Type inference is on so a created table is not all text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsvOptions {
    pub delimiter: Option<u8>,
    pub has_header: bool,
    /// When set, an empty field (after trim, if trim is on) becomes SQL NULL.
    pub empty_as_null: bool,
    /// Trim whitespace on each field.
    pub trim: bool,
    /// Infer numeric types from a sample when creating a table.
    pub infer_types: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self {
            delimiter: None,
            has_header: true,
            empty_as_null: false,
            trim: false,
            infer_types: true,
        }
    }
}

/// Where one import source reads from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceRef {
    Csv {
        path: String,
    },
    JsonLines {
        path: String,
    },
    Json {
        path: String,
        /// Object key whose value is the array to read. Empty means the file itself is an array.
        root: String,
    },
    Excel {
        path: String,
        sheet: String,
        /// Rows skipped before the header row.
        skip_rows: u32,
    },
    Xml {
        path: String,
        /// Element that wraps one record. Child elements are the columns.
        item: String,
    },
    Table {
        connection_id: Uuid,
        schema: String,
        name: String,
    },
    Query {
        connection_id: Uuid,
        sql: String,
    },
}

impl SourceRef {
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Csv { path }
            | Self::JsonLines { path }
            | Self::Json { path, .. }
            | Self::Excel { path, .. }
            | Self::Xml { path, .. } => Some(path),
            Self::Table { .. } | Self::Query { .. } => None,
        }
    }
}

/// One source in a streaming import job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSourceSpec {
    pub label: String,
    pub source: SourceRef,
    pub target_table: String,
    pub action: ImportAction,
    pub column_map: Option<Vec<ColumnMapEntry>>,
    pub csv: CsvOptions,
}

/// Rows kept for a wizard preview. The streaming import does not use this cap.
pub const IMPORT_PREVIEW_ROWS: usize = 100;

/// Rows sampled when inferring CSV column types. Later values that do not fit
/// fail the insert and name the row.
pub const IMPORT_INFER_ROWS: usize = 2_000;

/// Multi-row INSERT size. SQL Server allows at most 1000 rows per VALUES list
/// and 2100 parameters; 500 stays under both.
pub const IMPORT_BATCH_ROWS: usize = 500;

/// What to do with one source when it reaches the target.
///
/// Names follow DbGate: create-or-append, append, truncate-and-import, drop-and-create.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportAction {
    /// Create the table when it is missing; otherwise append.
    CreateOrAppend,
    /// Append. Errors with "not found" when the table is missing.
    Append,
    /// Create when missing, otherwise truncate, then insert.
    TruncateImport,
    /// Drop the table if it exists, then create it and insert.
    DropCreate,
}

impl ImportAction {
    pub fn all() -> [Self; 4] {
        [
            Self::CreateOrAppend,
            Self::Append,
            Self::TruncateImport,
            Self::DropCreate,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::CreateOrAppend => "Create table/append",
            Self::Append => "Append data",
            Self::TruncateImport => "Truncate and import",
            Self::DropCreate => "Drop and create",
        }
    }

    /// True when this action may create a table that is not already there.
    pub fn creates_when_missing(self) -> bool {
        !matches!(self, Self::Append)
    }
}

/// One explicit source-to-target column pair. `include` false skips the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnMapEntry {
    pub source: String,
    pub target: String,
    pub include: bool,
}

/// Columns that will actually be inserted, plus the source columns left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnPlan {
    /// Indexes into the source column list, in insert order.
    pub source_indexes: Vec<usize>,
    /// Target column names with the target's real casing.
    pub target_columns: Vec<String>,
    /// Source columns that were not inserted.
    pub dropped: Vec<String>,
}

impl ColumnPlan {
    pub fn is_empty(&self) -> bool {
        self.source_indexes.is_empty()
    }
}

/// Live progress for one source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportRunStatus {
    Queued,
    Running,
    Done,
    Error,
    Cancelled,
}

/// One source after the job finishes or is cancelled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSourceReport {
    pub rows_written: u64,
    pub elapsed_ms: u128,
    pub status: ImportRunStatus,
    pub message: String,
}

/// Fallback DDL type when CSV inference is off, matching DbGate's text fallback.
pub fn text_fallback(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Postgres => "varchar",
        EngineKind::SqlServer => "nvarchar(max)",
        EngineKind::Mysql => "longtext",
        EngineKind::Sqlite | EngineKind::Redis => "TEXT",
    }
}

/// Map a source column type onto the target engine.
///
/// Same-engine catalog types (for example Postgres `character varying(40)`)
/// should be passed through [`preserve_or_map`] instead of this function.
pub fn map_column_type(target: EngineKind, source_type: &str) -> String {
    let raw = source_type.trim();
    if raw.is_empty() {
        return text_fallback(target).to_string();
    }
    let lower = raw.to_ascii_lowercase();
    let head = lower
        .split(|ch: char| matches!(ch, '(' | ' ' | '['))
        .next()
        .unwrap_or(&lower)
        .trim();
    if is_int_type(head) {
        return match target {
            EngineKind::Sqlite => "INTEGER",
            EngineKind::Postgres | EngineKind::Mysql | EngineKind::SqlServer => "BIGINT",
            EngineKind::Redis => "TEXT",
        }
        .to_string();
    }
    if is_float_type(head) {
        return match target {
            EngineKind::Sqlite => "REAL",
            EngineKind::Postgres => "double precision",
            EngineKind::Mysql => "DOUBLE",
            EngineKind::SqlServer => "FLOAT",
            EngineKind::Redis => "TEXT",
        }
        .to_string();
    }
    if is_bool_type(head) {
        return match target {
            EngineKind::Postgres => "boolean",
            EngineKind::Mysql => "tinyint(1)",
            EngineKind::SqlServer => "bit",
            EngineKind::Sqlite => "INTEGER",
            EngineKind::Redis => "TEXT",
        }
        .to_string();
    }
    if is_temporal_type(head) {
        return match target {
            EngineKind::Postgres if head.contains("date") && !head.contains("time") => {
                "date".to_string()
            }
            EngineKind::Postgres => "timestamp".to_string(),
            EngineKind::Mysql if head.contains("date") && !head.contains("time") => {
                "date".to_string()
            }
            EngineKind::Mysql => "datetime".to_string(),
            EngineKind::SqlServer if head.contains("date") && !head.contains("time") => {
                "date".to_string()
            }
            EngineKind::SqlServer => "datetime2".to_string(),
            EngineKind::Sqlite | EngineKind::Redis => "TEXT".to_string(),
        };
    }
    // Keep a safe same-family text type, including length when it is already
    // a plain SQL type token.
    if is_text_type(head) && safe_type_token(raw) {
        if target == EngineKind::SqlServer
            && !lower.contains("nvarchar")
            && !lower.contains("nchar")
        {
            return text_fallback(target).to_string();
        }
        if matches!(target, EngineKind::Sqlite) {
            return "TEXT".to_string();
        }
        return raw.to_string();
    }
    text_fallback(target).to_string()
}

/// Use the catalog type when both engines match and the type is safe to inline.
/// Otherwise map it.
pub fn preserve_or_map(source: EngineKind, target: EngineKind, source_type: &str) -> String {
    let raw = source_type.trim();
    if source == target && safe_type_token(raw) {
        return raw.to_string();
    }
    map_column_type(target, raw)
}

fn safe_type_token(raw: &str) -> bool {
    !raw.is_empty()
        && raw
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '(' | ')' | ',' | '_'))
}

fn is_int_type(head: &str) -> bool {
    matches!(
        head,
        "int"
            | "int2"
            | "int4"
            | "int8"
            | "integer"
            | "bigint"
            | "smallint"
            | "tinyint"
            | "mediumint"
            | "serial"
            | "bigserial"
            | "smallserial"
            | "year"
            | "intn"
            | "i1"
            | "i2"
            | "i4"
            | "i8"
            | "serial2"
            | "serial4"
            | "serial8"
    )
}

fn is_float_type(head: &str) -> bool {
    matches!(
        head,
        "float"
            | "float4"
            | "float8"
            | "double"
            | "real"
            | "decimal"
            | "numeric"
            | "money"
            | "number"
    ) || head.starts_with("double")
}

fn is_bool_type(head: &str) -> bool {
    matches!(head, "bool" | "boolean" | "bit")
}

fn is_temporal_type(head: &str) -> bool {
    matches!(
        head,
        "date"
            | "time"
            | "timetz"
            | "timestamp"
            | "timestamptz"
            | "datetime"
            | "datetime2"
            | "datetimeoffset"
            | "smalldatetime"
    ) || head.contains("timestamp")
}

fn is_text_type(head: &str) -> bool {
    matches!(
        head,
        "text"
            | "varchar"
            | "character"
            | "char"
            | "nvarchar"
            | "nchar"
            | "clob"
            | "tinytext"
            | "mediumtext"
            | "longtext"
            | "string"
            | "uuid"
            | "json"
            | "jsonb"
            | "xml"
    ) || head.contains("char")
        || head.contains("text")
}

/// Infer a CSV column from a bounded sample. Empty cells are ignored.
/// `infer` false always returns the dialect text fallback.
pub fn infer_column_type<'a>(
    engine: EngineKind,
    infer: bool,
    samples: impl Iterator<Item = &'a str>,
) -> String {
    if !infer {
        return text_fallback(engine).to_string();
    }
    let mut saw_int = false;
    let mut saw_float = false;
    for sample in samples {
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
        return "TEXT".to_string();
    }
    if saw_float {
        return match engine {
            EngineKind::Sqlite => "REAL",
            EngineKind::Postgres => "double precision",
            EngineKind::Mysql => "DOUBLE",
            EngineKind::SqlServer => "FLOAT",
            EngineKind::Redis => "TEXT",
        }
        .to_string();
    }
    if saw_int {
        return match engine {
            EngineKind::Sqlite => "INTEGER",
            EngineKind::Postgres | EngineKind::Mysql | EngineKind::SqlServer => "BIGINT",
            EngineKind::Redis => "TEXT",
        }
        .to_string();
    }
    "TEXT".to_string()
}

pub fn is_integer(value: &str) -> bool {
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return false;
    }
    digits.len() <= 18
}

pub fn is_float(value: &str) -> bool {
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

/// Case-insensitive match against introspected tables. Returns the real name.
pub fn match_table_name<'a>(requested: &str, existing: &'a [String]) -> Option<&'a str> {
    let requested = requested.trim();
    if requested.is_empty() {
        return None;
    }
    existing
        .iter()
        .find(|name| name.eq_ignore_ascii_case(requested))
        .map(String::as_str)
}

/// Identifier for a table TableX is creating. Existing tables keep their real name.
pub fn name_for_new_table(requested: &str) -> String {
    sanitize_ident(requested, 1, &[])
}

/// Setup statements for one action. `table` is the resolved name (real casing
/// when the table exists, sanitized when TableX creates it).
pub fn action_setup_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    action: ImportAction,
    columns: &[(String, String)],
    table_exists: bool,
) -> Result<Vec<String>> {
    if table.trim().is_empty() {
        return Err(Error::msg("Target table name is empty"));
    }
    match action {
        ImportAction::Append => {
            if !table_exists {
                return Err(Error::msg(format!("Table {table} not found")));
            }
            Ok(Vec::new())
        }
        ImportAction::CreateOrAppend => {
            if table_exists {
                Ok(Vec::new())
            } else {
                Ok(vec![create_table_sql(engine, schema, table, columns)?])
            }
        }
        ImportAction::TruncateImport => {
            if table_exists {
                Ok(vec![truncate_table_sql(engine, schema, table)?])
            } else {
                Ok(vec![create_table_sql(engine, schema, table, columns)?])
            }
        }
        ImportAction::DropCreate => {
            if columns.is_empty() {
                return Err(Error::msg(format!("{table} has no columns")));
            }
            Ok(vec![
                drop_table_sql(engine, schema, table)?,
                create_table_sql(engine, schema, table, columns)?,
            ])
        }
    }
}

pub fn create_table_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[(String, String)],
) -> Result<String> {
    if columns.is_empty() {
        return Err(Error::msg(format!("{table} has no columns")));
    }
    let qualified = qualified_name(engine, schema, table)?;
    let mut defs = Vec::with_capacity(columns.len());
    for (name, ty) in columns {
        let ty = if safe_type_token(ty) {
            ty.as_str()
        } else {
            text_fallback(engine)
        };
        defs.push(format!("{} {ty}", quote_ident(engine, name)?));
    }
    Ok(format!(
        "CREATE TABLE {qualified} (\n  {}\n)",
        defs.join(",\n  ")
    ))
}

pub fn create_table_if_not_exists_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[(String, String)],
) -> Result<String> {
    let statement = create_table_sql(engine, schema, table, columns)?;
    Ok(statement.replacen("CREATE TABLE", "CREATE TABLE IF NOT EXISTS", 1))
}

pub fn drop_table_sql(engine: EngineKind, schema: &str, table: &str) -> Result<String> {
    let qualified = qualified_name(engine, schema, table)?;
    Ok(format!("DROP TABLE IF EXISTS {qualified}"))
}

pub fn truncate_table_sql(engine: EngineKind, schema: &str, table: &str) -> Result<String> {
    let qualified = qualified_name(engine, schema, table)?;
    match engine {
        // SQLite has no TRUNCATE. MySQL's TRUNCATE commits on its own, so a
        // failed import could not put the old rows back. DELETE stays inside
        // the per-table transaction and rolls back with it.
        EngineKind::Sqlite | EngineKind::Mysql => Ok(format!("DELETE FROM {qualified}")),
        EngineKind::Redis => Err(Error::msg("Redis has no tables to truncate")),
        _ => Ok(format!("TRUNCATE TABLE {qualified}")),
    }
}

/// True when this statement commits by itself on engines that auto-commit DDL.
/// `DELETE` is not in this set, so a MySQL truncate-and-import can roll back.
pub fn implicit_commit_statement(sql: &str) -> bool {
    let word = sql
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_start_matches('(')
        .to_ascii_lowercase();
    matches!(
        word.as_str(),
        "create" | "drop" | "truncate" | "alter" | "rename"
    )
}

pub fn insert_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[String],
    types: &[String],
    rows: &[Vec<Option<String>>],
) -> Result<String> {
    if columns.is_empty() || rows.is_empty() {
        return Err(Error::msg("Nothing to insert"));
    }
    let qualified = qualified_name(engine, schema, table)?;
    let column_list = columns
        .iter()
        .map(|column| quote_ident(engine, column))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    let mut values = Vec::with_capacity(rows.len());
    for row in rows {
        let mut cells = Vec::with_capacity(columns.len());
        for index in 0..columns.len() {
            let ty = types.get(index).map(String::as_str).unwrap_or("");
            cells.push(sql_literal(
                engine,
                row.get(index).and_then(|cell| cell.as_deref()),
                ty,
            ));
        }
        values.push(format!("({})", cells.join(", ")));
    }
    Ok(format!(
        "INSERT INTO {qualified} ({column_list}) VALUES\n  {}",
        values.join(",\n  ")
    ))
}

/// Quote a cell for the target column type.
///
/// Numbers and booleans are unquoted when they parse, so a text parameter is
/// not required and Postgres will not reject a string bound into `bigint`.
/// Anything else is a quoted literal. A value that does not match a numeric
/// column is still quoted, and the engine reports the conversion error.
pub fn sql_literal(engine: EngineKind, value: Option<&str>, ty: &str) -> String {
    let Some(value) = value else {
        return "NULL".to_string();
    };
    let head = ty
        .split(|ch: char| matches!(ch, '(' | ' '))
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if is_int_type(&head) && is_integer(value) {
        return value.to_string();
    }
    if is_float_type(&head) && (is_float(value) || is_integer(value)) {
        return value.to_string();
    }
    if is_bool_type(&head) {
        if let Some(bit) = parse_bool(value) {
            return match engine {
                EngineKind::Postgres => {
                    if bit {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                }
                _ => {
                    if bit {
                        "1".to_string()
                    } else {
                        "0".to_string()
                    }
                }
            };
        }
    }
    quote_literal(engine, value)
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "t" | "yes" | "y" => Some(true),
        "0" | "false" | "f" | "no" | "n" => Some(false),
        _ => None,
    }
}

pub fn quote_literal(engine: EngineKind, value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\'' => escaped.push_str("''"),
            '\\' if engine == EngineKind::Mysql => escaped.push_str("\\\\"),
            _ => escaped.push(ch),
        }
    }
    match engine {
        EngineKind::SqlServer => format!("N'{escaped}'"),
        _ => format!("'{escaped}'"),
    }
}

/// `SELECT` that previews a table without `LIMIT` on SQL Server.
pub fn preview_table_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    limit: u64,
) -> Result<String> {
    let name = qualified_name(engine, schema, table)?;
    match engine {
        EngineKind::SqlServer => Ok(format!("SELECT TOP ({limit}) * FROM {name}")),
        EngineKind::Redis => Err(Error::msg(
            "Redis does not use SQL SELECT; browse keys from the sidebar",
        )),
        _ => Ok(format!("SELECT * FROM {name} LIMIT {limit}")),
    }
}

/// Preview a user query. SQL Server uses `TOP`, everyone else uses `LIMIT`.
pub fn preview_query_sql(engine: EngineKind, sql: &str, limit: u64) -> Result<String> {
    let inner = strip_sql(sql);
    if inner.is_empty() {
        return Err(Error::msg("The query is empty"));
    }
    match engine {
        EngineKind::SqlServer => Ok(format!("SELECT TOP ({limit}) * FROM ({inner}) AS _tx_src")),
        EngineKind::Redis => Err(Error::msg("Redis cannot preview a SQL query")),
        _ => Ok(format!("SELECT * FROM ({inner}) AS _tx_src LIMIT {limit}")),
    }
}

/// One page of a table. SQL Server uses `OFFSET … FETCH` and needs `ORDER BY`.
pub fn page_table_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    order_columns: &[String],
    limit: u64,
    offset: u64,
) -> Result<String> {
    let name = qualified_name(engine, schema, table)?;
    match engine {
        EngineKind::SqlServer => {
            let order = order_by_list(engine, order_columns)?;
            Ok(format!(
                "SELECT * FROM {name} ORDER BY {order} OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY"
            ))
        }
        EngineKind::Redis => Err(Error::msg("Redis cannot page a SQL table")),
        _ => Ok(format!(
            "SELECT * FROM {name} LIMIT {limit} OFFSET {offset}"
        )),
    }
}

/// One page of a user query.
pub fn page_query_sql(engine: EngineKind, sql: &str, limit: u64, offset: u64) -> Result<String> {
    let inner = strip_sql(sql);
    if inner.is_empty() {
        return Err(Error::msg("The query is empty"));
    }
    match engine {
        EngineKind::SqlServer => Ok(format!(
            "SELECT * FROM ({inner}) AS _tx_src ORDER BY (SELECT NULL) OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY"
        )),
        EngineKind::Redis => Err(Error::msg("Redis cannot page a SQL query")),
        _ => Ok(format!(
            "SELECT * FROM ({inner}) AS _tx_src LIMIT {limit} OFFSET {offset}"
        )),
    }
}

/// Full read of a table. SQL Server includes `ORDER BY` so paging can append `OFFSET`.
pub fn stream_table_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    order_columns: &[String],
) -> Result<String> {
    let name = qualified_name(engine, schema, table)?;
    match engine {
        EngineKind::SqlServer => {
            let order = order_by_list(engine, order_columns)?;
            Ok(format!("SELECT * FROM {name} ORDER BY {order}"))
        }
        EngineKind::Redis => Err(Error::msg("Redis cannot stream a SQL table")),
        _ => Ok(format!("SELECT * FROM {name}")),
    }
}

fn order_by_list(engine: EngineKind, columns: &[String]) -> Result<String> {
    if columns.is_empty() {
        return Ok("(SELECT NULL)".to_string());
    }
    let mut parts = Vec::with_capacity(columns.len());
    for column in columns {
        parts.push(quote_ident(engine, column)?);
    }
    Ok(parts.join(", "))
}

pub fn strip_sql(sql: &str) -> String {
    sql.trim().trim_end_matches(';').trim().to_string()
}

/// Intersect source columns with the target table.
///
/// When `target_columns` is empty the table is being created: every included
/// source column is kept under a sanitized name. When the target exists, only
/// columns that match a real target column (case-insensitively, or via the
/// sanitized source name) are kept, and the SQL uses the target's real name.
pub fn plan_columns(
    source_columns: &[String],
    target_columns: &[ColumnInfo],
    column_map: Option<&[ColumnMapEntry]>,
) -> ColumnPlan {
    if let Some(map) = column_map {
        return plan_mapped(source_columns, target_columns, map);
    }
    if target_columns.is_empty() {
        let mut used = Vec::new();
        let mut source_indexes = Vec::new();
        let mut names = Vec::new();
        for (index, source) in source_columns.iter().enumerate() {
            let name = sanitize_ident(source, index + 1, &used);
            used.push(name.clone());
            source_indexes.push(index);
            names.push(name);
        }
        return ColumnPlan {
            source_indexes,
            target_columns: names,
            dropped: Vec::new(),
        };
    }
    let mut source_indexes = Vec::new();
    let mut names = Vec::new();
    let mut dropped = Vec::new();
    let mut used_targets = Vec::new();
    for (index, source) in source_columns.iter().enumerate() {
        match find_target(source, index, target_columns, &used_targets) {
            Some(real) => {
                used_targets.push(real.to_string());
                source_indexes.push(index);
                names.push(real.to_string());
            }
            None => dropped.push(source.clone()),
        }
    }
    ColumnPlan {
        source_indexes,
        target_columns: names,
        dropped,
    }
}

fn plan_mapped(
    source_columns: &[String],
    target_columns: &[ColumnInfo],
    map: &[ColumnMapEntry],
) -> ColumnPlan {
    let mut source_indexes = Vec::new();
    let mut names = Vec::new();
    let mut used_sources = Vec::new();
    let mut used_targets = Vec::new();
    for entry in map {
        if !entry.include {
            continue;
        }
        let Some(source_index) = source_columns
            .iter()
            .position(|name| name.eq_ignore_ascii_case(entry.source.trim()))
        else {
            continue;
        };
        if used_sources.contains(&source_index) {
            continue;
        }
        let target_name = if target_columns.is_empty() {
            sanitize_ident(&entry.target, names.len() + 1, &names)
        } else {
            match find_target(&entry.target, 0, target_columns, &used_targets) {
                Some(real) => real.to_string(),
                None => continue,
            }
        };
        if used_targets
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&target_name))
        {
            continue;
        }
        used_sources.push(source_index);
        used_targets.push(target_name.clone());
        source_indexes.push(source_index);
        names.push(target_name);
    }
    let dropped = source_columns
        .iter()
        .enumerate()
        .filter(|(index, _)| !used_sources.contains(index))
        .map(|(_, name)| name.clone())
        .collect();
    ColumnPlan {
        source_indexes,
        target_columns: names,
        dropped,
    }
}

fn find_target<'a>(
    source: &str,
    index: usize,
    target_columns: &'a [ColumnInfo],
    used: &[String],
) -> Option<&'a str> {
    let sanitized = sanitize_ident(source, index + 1, &[]);
    target_columns.iter().find_map(|column| {
        if used
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&column.name))
        {
            return None;
        }
        let same = column.name.eq_ignore_ascii_case(source.trim());
        let via_sanitized = column.name.eq_ignore_ascii_case(&sanitized);
        if same || via_sanitized {
            Some(column.name.as_str())
        } else {
            None
        }
    })
}

pub fn sanitize_ident(raw: &str, index: usize, used: &[String]) -> String {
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

pub fn dropped_column_message(table: &str, dropped: &[String]) -> Option<String> {
    if dropped.is_empty() {
        None
    } else {
        Some(format!(
            "skipped columns not in {table}: {}",
            dropped.join(", ")
        ))
    }
}

/// MySQL commits DDL implicitly, so the insert transaction starts after setup.
pub fn ddl_inside_transaction(engine: EngineKind) -> bool {
    !matches!(engine, EngineKind::Mysql | EngineKind::Redis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, ty: &str) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: ty.into(),
        }
    }

    #[test]
    fn limit_clause_is_dialect_aware() {
        let pg = preview_table_sql(EngineKind::Postgres, "public", "Orders", 100).unwrap();
        assert_eq!(pg, "SELECT * FROM \"public\".\"Orders\" LIMIT 100");
        assert!(!pg.to_ascii_lowercase().contains(" top "));

        let ms = preview_table_sql(EngineKind::SqlServer, "dbo", "Orders", 100).unwrap();
        assert_eq!(ms, "SELECT TOP (100) * FROM [dbo].[Orders]");
        assert!(!ms.to_ascii_lowercase().contains("limit"));

        let page = page_table_sql(
            EngineKind::SqlServer,
            "dbo",
            "Orders",
            &["Id".into()],
            500,
            1000,
        )
        .unwrap();
        assert!(
            page.contains("OFFSET 1000 ROWS FETCH NEXT 500 ROWS ONLY"),
            "{page}"
        );
        assert!(page.contains("ORDER BY [Id]"), "{page}");
        assert!(!page.to_ascii_lowercase().contains("limit"));

        let my = page_query_sql(EngineKind::Mysql, "SELECT * FROM t;", 10, 20).unwrap();
        assert_eq!(
            my,
            "SELECT * FROM (SELECT * FROM t) AS _tx_src LIMIT 10 OFFSET 20"
        );
        let ms_query = preview_query_sql(EngineKind::SqlServer, "SELECT a FROM t;", 100).unwrap();
        assert!(ms_query.contains("SELECT TOP (100)"), "{ms_query}");
        assert!(!ms_query.to_ascii_lowercase().contains("limit"));
    }

    #[test]
    fn four_actions_per_engine() {
        let columns = vec![
            ("id".into(), "BIGINT".into()),
            ("name".into(), "TEXT".into()),
        ];
        for engine in [
            EngineKind::Postgres,
            EngineKind::Mysql,
            EngineKind::Sqlite,
            EngineKind::SqlServer,
        ] {
            let append = action_setup_sql(
                engine,
                "public",
                "Users",
                ImportAction::Append,
                &columns,
                true,
            )
            .unwrap();
            assert!(append.is_empty(), "{engine:?}");
            let missing = action_setup_sql(
                engine,
                "public",
                "Users",
                ImportAction::Append,
                &columns,
                false,
            );
            let err = missing.unwrap_err().to_string();
            assert!(err.contains("not found"), "{engine:?} {err}");

            let create = action_setup_sql(
                engine,
                "public",
                "Users",
                ImportAction::CreateOrAppend,
                &columns,
                false,
            )
            .unwrap();
            assert!(
                create[0].contains("CREATE TABLE"),
                "{engine:?} {}",
                create[0]
            );
            assert!(!create[0].contains("IF NOT EXISTS"), "{engine:?}");
            let again = action_setup_sql(
                engine,
                "public",
                "Users",
                ImportAction::CreateOrAppend,
                &columns,
                true,
            )
            .unwrap();
            assert!(again.is_empty(), "{engine:?}");

            let truncate = action_setup_sql(
                engine,
                "public",
                "Users",
                ImportAction::TruncateImport,
                &columns,
                true,
            )
            .unwrap();
            match engine {
                EngineKind::Sqlite | EngineKind::Mysql => {
                    assert!(truncate[0].starts_with("DELETE FROM"), "{}", truncate[0]);
                    assert!(!implicit_commit_statement(&truncate[0]), "{}", truncate[0]);
                }
                _ => {
                    assert!(truncate[0].starts_with("TRUNCATE TABLE"), "{}", truncate[0]);
                    assert!(implicit_commit_statement(&truncate[0]), "{}", truncate[0]);
                }
            }
            // The existing mixed-case name is not lowercased.
            assert!(
                truncate[0].contains("Users"),
                "{engine:?} lowered the name: {}",
                truncate[0]
            );
            assert!(!truncate[0].contains("users"), "{engine:?} {}", truncate[0]);

            let drop = action_setup_sql(
                engine,
                "public",
                "Users",
                ImportAction::DropCreate,
                &columns,
                true,
            )
            .unwrap();
            assert!(drop[0].starts_with("DROP TABLE IF EXISTS"), "{}", drop[0]);
            assert!(drop[1].starts_with("CREATE TABLE"), "{}", drop[1]);
            assert!(drop[0].contains("Users"), "{}", drop[0]);
        }
    }

    #[test]
    fn column_intersection_keeps_target_casing_and_lists_dropped() {
        let source = vec![
            "id".into(),
            "Name".into(),
            "extra".into(),
            "First Name".into(),
        ];
        let target = vec![
            col("Id", "bigint"),
            col("name", "text"),
            col("first_name", "text"),
        ];
        let plan = plan_columns(&source, &target, None);
        assert_eq!(plan.source_indexes, vec![0, 1, 3]);
        assert_eq!(
            plan.target_columns,
            vec![
                "Id".to_string(),
                "name".to_string(),
                "first_name".to_string()
            ]
        );
        assert_eq!(plan.dropped, vec!["extra".to_string()]);
        let message = dropped_column_message("Users", &plan.dropped).unwrap();
        assert!(message.contains("extra"), "{message}");

        let created = plan_columns(&source, &[], None);
        assert_eq!(
            created.target_columns,
            vec![
                "id".to_string(),
                "name".to_string(),
                "extra".to_string(),
                "first_name".to_string()
            ]
        );
        assert!(created.dropped.is_empty());
    }

    #[test]
    fn column_map_skips_unchecked_and_rejects_unknown_targets() {
        let source = vec!["id".into(), "name".into(), "extra".into()];
        let target = vec![col("id", "int"), col("name", "text")];
        let map = vec![
            ColumnMapEntry {
                source: "id".into(),
                target: "id".into(),
                include: true,
            },
            ColumnMapEntry {
                source: "extra".into(),
                target: "name".into(),
                include: false,
            },
            ColumnMapEntry {
                source: "name".into(),
                target: "missing".into(),
                include: true,
            },
        ];
        let plan = plan_columns(&source, &target, Some(&map));
        assert_eq!(plan.source_indexes, vec![0]);
        assert_eq!(plan.target_columns, vec!["id".to_string()]);
        assert!(plan.dropped.iter().any(|name| name == "name"));
        assert!(plan.dropped.iter().any(|name| name == "extra"));
    }

    #[test]
    fn resolves_existing_table_without_lowercasing_new_names_only_when_created() {
        let existing = vec!["Users".to_string(), "orders".to_string()];
        assert_eq!(match_table_name("users", &existing), Some("Users"));
        assert_eq!(match_table_name(" Users ", &existing), Some("Users"));
        assert_eq!(match_table_name("nope", &existing), None);
        assert_eq!(name_for_new_table("People"), "people");
        assert_eq!(name_for_new_table("My Table"), "my_table");
    }

    #[test]
    fn preserves_same_engine_types_and_maps_across_engines() {
        assert_eq!(
            preserve_or_map(
                EngineKind::Postgres,
                EngineKind::Postgres,
                "character varying(40)"
            ),
            "character varying(40)"
        );
        assert_eq!(
            preserve_or_map(
                EngineKind::Postgres,
                EngineKind::Sqlite,
                "character varying(40)"
            ),
            "TEXT"
        );
        assert_eq!(map_column_type(EngineKind::SqlServer, "INT8"), "BIGINT");
        assert_eq!(
            infer_column_type(EngineKind::Postgres, false, ["1", "2"].into_iter()),
            "varchar"
        );
        assert_eq!(
            infer_column_type(EngineKind::SqlServer, false, ["1"].into_iter()),
            "nvarchar(max)"
        );
        assert_eq!(
            infer_column_type(EngineKind::Postgres, true, ["2", "4"].into_iter()),
            "BIGINT"
        );
        assert_eq!(
            infer_column_type(EngineKind::Postgres, true, ["2", "x"].into_iter()),
            "TEXT"
        );
    }

    #[test]
    fn insert_quotes_text_and_leaves_numbers_bare() {
        let sql = insert_sql(
            EngineKind::Postgres,
            "public",
            "Users",
            &["id".into(), "name".into()],
            &["BIGINT".into(), "TEXT".into()],
            &[vec![Some("3".into()), Some("O'Brien".into())]],
        )
        .unwrap();
        assert!(sql.contains("INSERT INTO \"public\".\"Users\""), "{sql}");
        assert!(sql.contains("(3, 'O''Brien')"), "{sql}");
        assert!(!sql.contains("\"users\""), "{sql}");

        let ms = insert_sql(
            EngineKind::SqlServer,
            "dbo",
            "Users",
            &["name".into()],
            &["nvarchar(max)".into()],
            &[vec![Some("Ada".into())]],
        )
        .unwrap();
        assert!(ms.contains("N'Ada'"), "{ms}");
        assert!(ms.contains("[Users]"), "{ms}");
    }
}
