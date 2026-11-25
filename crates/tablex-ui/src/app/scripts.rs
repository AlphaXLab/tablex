//! SQL and Laravel snippets for the sidebar context menu.
//!
//! Generators quote identifiers for the engine. Callers log anything they execute.

use tablex_core::{qualified_name, quote_ident, CellValue, EngineKind, RelationKind, ResultSet};

use super::sql_literal;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ColumnDef {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub primary_key: bool,
    pub default_sql: Option<String>,
}

pub(super) enum DdlSource {
    /// Run this and read the creation statement from the result.
    Query(String),
    /// Postgres tables have no SHOW CREATE. Build it from the column catalog.
    Reconstruct,
}

pub(super) fn display_name(engine: EngineKind, schema: &str, name: &str) -> String {
    if schema.is_empty() || (engine == EngineKind::Sqlite && schema.eq_ignore_ascii_case("main")) {
        name.to_string()
    } else {
        format!("{schema}.{name}")
    }
}

pub(super) fn pin_order(schema: &str, name: &str, pins: &[(String, String)]) -> usize {
    pins.iter()
        .position(|(pinned_schema, pinned_name)| pinned_schema == schema && pinned_name == name)
        .unwrap_or(usize::MAX)
}

pub(super) fn drop_script(
    engine: EngineKind,
    schema: &str,
    name: &str,
    kind: RelationKind,
    cascade: bool,
) -> tablex_core::Result<String> {
    let qualified = qualified_name(engine, schema, name)?;
    let word = match kind {
        RelationKind::View => "VIEW",
        RelationKind::Trigger => "TRIGGER",
        RelationKind::Sequence => "SEQUENCE",
        RelationKind::Function => "FUNCTION",
        _ => "TABLE",
    };
    let cascade = if cascade && engine == EngineKind::Postgres {
        " CASCADE"
    } else {
        ""
    };
    Ok(format!("DROP {word} {qualified}{cascade};"))
}

pub(super) fn truncate_script(
    engine: EngineKind,
    schema: &str,
    name: &str,
    cascade: bool,
) -> tablex_core::Result<String> {
    let qualified = qualified_name(engine, schema, name)?;
    Ok(match engine {
        EngineKind::Sqlite => format!("DELETE FROM {qualified};"),
        EngineKind::Mysql | EngineKind::SqlServer => format!("TRUNCATE TABLE {qualified};"),
        EngineKind::Postgres => {
            let cascade = if cascade { " CASCADE" } else { "" };
            format!("TRUNCATE TABLE {qualified}{cascade};")
        }
        EngineKind::Redis => {
            return Err(tablex_core::Error::msg(
                "Redis does not support TRUNCATE; use FLUSHDB carefully from the query tab",
            ));
        }
    })
}

pub(super) fn ddl_source(
    engine: EngineKind,
    schema: &str,
    name: &str,
    kind: RelationKind,
) -> DdlSource {
    match engine {
        EngineKind::Postgres if kind != RelationKind::View => DdlSource::Reconstruct,
        EngineKind::Postgres => {
            let Some(qualified) = qualified_name(engine, schema, name).ok() else {
                return DdlSource::Reconstruct;
            };
            DdlSource::Query(format!(
                "SELECT 'CREATE OR REPLACE VIEW {} AS ' || pg_get_viewdef({}::regclass, true) AS sql",
                qualified.replace('\'', "''"),
                sql_literal(&qualified)
            ))
        }
        EngineKind::Mysql => {
            let Some(qualified) = qualified_name(engine, schema, name).ok() else {
                return DdlSource::Reconstruct;
            };
            let verb = if kind == RelationKind::View {
                "VIEW"
            } else {
                "TABLE"
            };
            DdlSource::Query(format!("SHOW CREATE {verb} {qualified}"))
        }
        EngineKind::Sqlite => {
            let master = if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
                "sqlite_master".to_string()
            } else {
                match quote_ident(engine, schema) {
                    Ok(quoted) => format!("{quoted}.sqlite_master"),
                    Err(_) => "sqlite_master".to_string(),
                }
            };
            DdlSource::Query(format!(
                "SELECT sql FROM {master} WHERE name = {} AND type IN ('table', 'view')",
                sql_literal(name)
            ))
        }
        EngineKind::SqlServer => DdlSource::Reconstruct,
        EngineKind::Redis => DdlSource::Reconstruct,
    }
}

pub(super) fn column_catalog_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
) -> tablex_core::Result<String> {
    Ok(match engine {
        EngineKind::Sqlite => {
            let source = if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
                format!("pragma_table_info({})", sql_literal(table))
            } else {
                format!(
                    "pragma_table_info({}, {})",
                    sql_literal(table),
                    sql_literal(schema)
                )
            };
            format!(
                "SELECT name AS column_name, type AS column_type, \
                 CASE WHEN \"notnull\" = 0 THEN 'YES' ELSE 'NO' END AS is_nullable, \
                 CASE WHEN pk > 0 THEN 'PRI' ELSE '' END AS column_key, \
                 dflt_value AS column_default FROM {source}"
            )
        }
        EngineKind::Mysql => format!(
            "SELECT COLUMN_NAME AS column_name, COLUMN_TYPE AS column_type, \
             IS_NULLABLE AS is_nullable, COLUMN_KEY AS column_key, \
             COLUMN_DEFAULT AS column_default \
             FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {} \
             ORDER BY ORDINAL_POSITION",
            sql_literal(schema),
            sql_literal(table)
        ),
        EngineKind::Postgres => format!(
            "SELECT c.column_name AS column_name, \
             COALESCE(( \
               SELECT pg_catalog.format_type(a.atttypid, a.atttypmod) \
               FROM pg_catalog.pg_attribute a \
               JOIN pg_catalog.pg_class cls ON cls.oid = a.attrelid \
               JOIN pg_catalog.pg_namespace ns ON ns.oid = cls.relnamespace \
               WHERE ns.nspname = c.table_schema AND cls.relname = c.table_name \
                 AND a.attname = c.column_name AND a.attnum > 0 AND NOT a.attisdropped \
               LIMIT 1 \
             ), c.data_type) AS column_type, \
             c.is_nullable AS is_nullable, \
             CASE WHEN t.constraint_type = 'PRIMARY KEY' THEN 'PRI' ELSE '' END AS column_key, \
             c.column_default AS column_default \
             FROM information_schema.columns c \
             LEFT JOIN information_schema.key_column_usage k \
               ON k.table_schema = c.table_schema \
              AND k.table_name = c.table_name \
              AND k.column_name = c.column_name \
             LEFT JOIN information_schema.table_constraints t \
               ON t.constraint_schema = k.table_schema \
              AND t.constraint_name = k.constraint_name \
              AND t.table_schema = k.table_schema \
              AND t.constraint_type = 'PRIMARY KEY' \
             WHERE c.table_schema = {} AND c.table_name = {} \
             ORDER BY c.ordinal_position",
            sql_literal(schema),
            sql_literal(table)
        ),
        EngineKind::SqlServer => format!(
            "SELECT c.name AS column_name, \
             TYPE_NAME(c.user_type_id) AS column_type, \
             CASE WHEN c.is_nullable = 1 THEN 'YES' ELSE 'NO' END AS is_nullable, \
             CASE WHEN EXISTS ( \
                SELECT 1 FROM sys.index_columns ic \
                INNER JOIN sys.indexes i ON i.object_id = ic.object_id AND i.index_id = ic.index_id \
                WHERE ic.object_id = c.object_id AND ic.column_id = c.column_id AND i.is_primary_key = 1 \
             ) THEN 'PRI' ELSE '' END AS column_key, \
             ISNULL(dc.definition, '') AS column_default \
             FROM sys.columns c \
             INNER JOIN sys.tables t ON t.object_id = c.object_id \
             INNER JOIN sys.schemas s ON s.schema_id = t.schema_id \
             LEFT JOIN sys.default_constraints dc ON dc.parent_object_id = c.object_id \
               AND dc.parent_column_id = c.column_id \
             WHERE s.name = {} AND t.name = {} \
             ORDER BY c.column_id",
            sql_literal(schema),
            sql_literal(table)
        ),
        EngineKind::Redis => {
            return Err(tablex_core::Error::msg(
                "Redis keys have no column catalog",
            ));
        }
    })
}

pub(super) fn count_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
) -> tablex_core::Result<String> {
    let qualified = qualified_name(engine, schema, table)?;
    Ok(format!("SELECT COUNT(*) AS count FROM {qualified}"))
}

pub(super) fn select_all_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
) -> tablex_core::Result<String> {
    let qualified = qualified_name(engine, schema, table)?;
    Ok(format!("SELECT * FROM {qualified}"))
}

pub(super) fn create_script(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
) -> tablex_core::Result<String> {
    let qualified = qualified_name(engine, schema, table)?;
    let mut lines = Vec::new();
    let mut keys = Vec::new();
    for column in columns {
        let ident = quote_ident(engine, &column.name)?;
        let mut line = format!("    {ident} {}", column.type_name.trim());
        if !column.nullable {
            line.push_str(" NOT NULL");
        }
        if let Some(default) = column
            .default_sql
            .as_ref()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
        {
            line.push_str(" DEFAULT ");
            line.push_str(default);
        }
        lines.push(line);
        if column.primary_key {
            keys.push(ident);
        }
    }
    if !keys.is_empty() {
        lines.push(format!("    PRIMARY KEY ({})", keys.join(", ")));
    }
    Ok(format!(
        "CREATE TABLE {qualified} (\n{}\n);",
        lines.join(",\n")
    ))
}

pub(super) fn laravel_migration(table: &str, columns: &[ColumnDef]) -> String {
    let mut body = Vec::new();
    let key_count = columns.iter().filter(|column| column.primary_key).count();
    let mut composite = Vec::new();
    for column in columns {
        let single_key = column.primary_key && key_count == 1;
        if let Some(line) = laravel_column(column, single_key) {
            body.push(format!("            {line}"));
        }
        if column.primary_key && !single_key {
            composite.push(php_quote(&column.name));
        } else if column.primary_key && single_key && integer_family(&column.type_name).is_none() {
            composite.push(php_quote(&column.name));
        }
    }
    if !composite.is_empty() {
        if composite.len() == 1 {
            body.push(format!("            $table->primary({});", composite[0]));
        } else {
            body.push(format!(
                "            $table->primary([{}]);",
                composite.join(", ")
            ));
        }
    }
    let columns_php = body.join("\n");
    format!(
        "<?php\n\n\
         use Illuminate\\Database\\Migrations\\Migration;\n\
         use Illuminate\\Database\\Schema\\Blueprint;\n\
         use Illuminate\\Support\\Facades\\Schema;\n\n\
         return new class extends Migration\n\
         {{\n\
             public function up(): void\n\
             {{\n\
                 Schema::create('{table}', function (Blueprint $table) {{\n\
         {columns_php}\n\
                 }});\n\
             }}\n\n\
             public function down(): void\n\
             {{\n\
                 Schema::dropIfExists('{table}');\n\
             }}\n\
         }};\n",
        table = php_escape(table),
    )
}

pub(super) fn clone_script(
    engine: EngineKind,
    schema: &str,
    table: &str,
    new_name: &str,
    include_data: bool,
) -> tablex_core::Result<String> {
    let old = qualified_name(engine, schema, table)?;
    let new = qualified_name(engine, schema, new_name)?;
    let create = match engine {
        EngineKind::Mysql => format!("CREATE TABLE {new} LIKE {old};"),
        EngineKind::Postgres => format!("CREATE TABLE {new} (LIKE {old} INCLUDING ALL);"),
        EngineKind::Sqlite => format!("CREATE TABLE {new} AS SELECT * FROM {old} WHERE 0;"),
        EngineKind::SqlServer => format!("SELECT * INTO {new} FROM {old} WHERE 1 = 0;"),
        EngineKind::Redis => {
            return Err(tablex_core::Error::msg(
                "Redis does not support cloning tables",
            ));
        }
    };
    if include_data {
        Ok(format!("{create}\nINSERT INTO {new} SELECT * FROM {old};"))
    } else {
        Ok(create)
    }
}

pub(super) fn is_rename_supported(engine: EngineKind, kind: RelationKind) -> bool {
    match (engine, kind) {
        (EngineKind::Redis, _) => false,
        (EngineKind::Sqlite, RelationKind::Table) => true,
        (EngineKind::Sqlite, _) => false,
        (EngineKind::Mysql, RelationKind::Table | RelationKind::View) => true,
        (EngineKind::Mysql, _) => false,
        (EngineKind::Postgres, RelationKind::Table | RelationKind::View | RelationKind::Sequence) => true,
        (EngineKind::Postgres, _) => false,
        (EngineKind::SqlServer, RelationKind::Table | RelationKind::View) => true,
        (EngineKind::SqlServer, _) => false,
    }
}

pub(super) fn rename_relation_script(
    engine: EngineKind,
    schema: &str,
    name: &str,
    new_name: &str,
    kind: RelationKind,
) -> tablex_core::Result<String> {
    if !is_rename_supported(engine, kind) {
        let kind_str = match kind {
            RelationKind::View => "views",
            RelationKind::Trigger => "triggers",
            RelationKind::Sequence => "sequences",
            RelationKind::Function => "functions",
            _ => "objects",
        };
        return Err(tablex_core::Error::msg(format!(
            "{engine:?} does not support renaming {kind_str} directly"
        )));
    }
    let old = qualified_name(engine, schema, name)?;
    let new_ident = quote_ident(engine, new_name)?;
    let word = match kind {
        RelationKind::View => "VIEW",
        RelationKind::Sequence => "SEQUENCE",
        _ => "TABLE",
    };
    let sql = match engine {
        EngineKind::Postgres => format!("ALTER {word} {old} RENAME TO {new_ident};"),
        EngineKind::Mysql => {
            let new_qualified = qualified_name(engine, schema, new_name)?;
            format!("RENAME TABLE {old} TO {new_qualified};")
        }
        EngineKind::Sqlite => {
            format!("ALTER TABLE {old} RENAME TO {new_ident};")
        }
        EngineKind::SqlServer => {
            let escaped_schema = schema.replace(']', "]]").replace('\'', "''");
            let escaped_name = name.replace(']', "]]").replace('\'', "''");
            let to_lit = new_name.replace('\'', "''");
            format!("EXEC sp_rename N'[{escaped_schema}].[{escaped_name}]', N'{to_lit}', N'OBJECT';")
        }
        EngineKind::Redis => {
            return Err(tablex_core::Error::msg(
                "Redis does not support renaming tables or views",
            ));
        }
    };
    Ok(sql)
}

#[derive(Clone, Debug)]
pub(super) struct CsvOptions {
    pub header: bool,
    pub delimiter: String,
    pub null_as: String,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self {
            header: true,
            delimiter: ",".into(),
            null_as: String::new(),
        }
    }
}

pub(super) fn csv_export(
    columns: &[String],
    rows: &[Vec<CellValue>],
    options: &CsvOptions,
) -> String {
    let delimiter = csv_delimiter(&options.delimiter);
    let mut out = String::new();
    if options.header {
        out.push_str(
            &columns
                .iter()
                .map(|column| csv_field(column, delimiter))
                .collect::<Vec<_>>()
                .join(&delimiter.to_string()),
        );
    }
    for row in rows {
        if !out.is_empty() {
            out.push('\n');
        }
        let fields: Vec<String> = columns
            .iter()
            .enumerate()
            .map(|(index, _)| match row.get(index) {
                Some(CellValue::Text(text)) => csv_field(text, delimiter),
                _ => csv_field(&options.null_as, delimiter),
            })
            .collect();
        out.push_str(&fields.join(&delimiter.to_string()));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

pub(super) fn json_export(columns: &[String], rows: &[Vec<CellValue>], null_as: &str) -> String {
    let json_null = null_as.is_empty() || null_as.eq_ignore_ascii_case("null");
    let mut lines = vec!["[".to_string()];
    for (row_index, row) in rows.iter().enumerate() {
        let mut fields = Vec::new();
        for (index, column) in columns.iter().enumerate() {
            let value = match row.get(index) {
                Some(CellValue::Text(text)) => json_string(text),
                _ if json_null => "null".to_string(),
                _ => json_string(null_as),
            };
            fields.push(format!("{}: {value}", json_string(column)));
        }
        let comma = if row_index + 1 == rows.len() { "" } else { "," };
        lines.push(format!("  {{{}}}{comma}", fields.join(", ")));
    }
    lines.push("]".to_string());
    lines.join("\n")
}

pub(super) fn export_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    structure: Option<&[ColumnDef]>,
    columns: &[String],
    rows: &[Vec<CellValue>],
    include_structure: bool,
    include_data: bool,
) -> tablex_core::Result<String> {
    let mut parts = Vec::new();
    if include_structure {
        if let Some(defs) = structure {
            let defs: Vec<ColumnDef> = if columns.is_empty() {
                defs.to_vec()
            } else {
                defs.iter()
                    .filter(|column| columns.iter().any(|name| name == &column.name))
                    .cloned()
                    .collect()
            };
            parts.push(create_script(engine, schema, table, &defs)?);
        }
    }
    if include_data {
        parts.push(insert_script(engine, schema, table, columns, rows)?);
    }
    if parts.is_empty() {
        return Ok(format!(
            "-- nothing to export for {}",
            qualified_name(engine, schema, table).unwrap_or_else(|_| table.to_string())
        ));
    }
    Ok(parts.join("\n"))
}

pub(super) fn insert_script(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[String],
    rows: &[Vec<CellValue>],
) -> tablex_core::Result<String> {
    let qualified = qualified_name(engine, schema, table)?;
    if columns.is_empty() || rows.is_empty() {
        return Ok(format!("-- no rows in {qualified}"));
    }
    let mut idents = Vec::new();
    for column in columns {
        idents.push(quote_ident(engine, column)?);
    }
    let mut lines = vec![format!(
        "INSERT INTO {qualified} ({}) VALUES",
        idents.join(", ")
    )];
    for (index, row) in rows.iter().enumerate() {
        let values: Vec<String> = columns
            .iter()
            .enumerate()
            .map(|(column_index, _)| match row.get(column_index) {
                Some(CellValue::Text(text)) => sql_literal(text),
                _ => "NULL".to_string(),
            })
            .collect();
        let tail = if index + 1 == rows.len() { ";" } else { "," };
        lines.push(format!("    ({}){tail}", values.join(", ")));
    }
    Ok(lines.join("\n"))
}

pub(super) fn parse_columns(result: &ResultSet) -> Vec<ColumnDef> {
    let name_at = column_at(result, &["column_name", "name"], 0);
    let type_at = column_at(result, &["column_type", "type", "data_type"], 1);
    let null_at = column_at(result, &["is_nullable", "notnull"], 2);
    let key_at = column_at(result, &["column_key", "pk"], 3);
    let default_at = column_at(result, &["column_default", "dflt_value"], 4);
    result
        .rows
        .iter()
        .filter_map(|row| {
            let name = cell_text(row, name_at)?;
            if name.is_empty() {
                return None;
            }
            let type_name = cell_text(row, type_at).unwrap_or_default();
            let nullable = nullable_flag(&cell_text(row, null_at).unwrap_or_default());
            let primary_key = primary_flag(&cell_text(row, key_at).unwrap_or_default());
            let default_sql = cell_text(row, default_at).filter(|value| !value.is_empty());
            Some(ColumnDef {
                name,
                type_name,
                nullable,
                primary_key,
                default_sql,
            })
        })
        .collect()
}

/// First cell of a SHOW CREATE / sqlite_master / pg_get_viewdef result.
pub(super) fn ddl_text(result: &ResultSet) -> String {
    let index = result
        .columns
        .iter()
        .position(|column| {
            let name = column.name.to_ascii_lowercase();
            name.contains("create") || name == "sql"
        })
        .unwrap_or(0);
    result
        .rows
        .first()
        .and_then(|row| cell_text(row, index))
        .unwrap_or_default()
}

pub(super) fn split_sql(script: &str) -> Vec<String> {
    tablex_core::split_statements(script)
}

fn column_at(result: &ResultSet, names: &[&str], fallback: usize) -> usize {
    result
        .columns
        .iter()
        .position(|column| {
            let name = column.name.to_ascii_lowercase();
            names.iter().any(|want| name == *want)
        })
        .unwrap_or(fallback)
}

fn cell_text(row: &[CellValue], index: usize) -> Option<String> {
    match row.get(index) {
        Some(CellValue::Text(text)) => Some(text.trim().to_string()),
        _ => None,
    }
}

fn nullable_flag(raw: &str) -> bool {
    matches!(
        raw.to_ascii_lowercase().as_str(),
        "yes" | "true" | "y" | "1"
    )
}

fn primary_flag(raw: &str) -> bool {
    let raw = raw.trim().to_ascii_lowercase();
    raw == "pri" || raw.starts_with("pri") || raw.parse::<u32>().ok().is_some_and(|value| value > 0)
}

fn csv_delimiter(raw: &str) -> char {
    if raw == "\\t" || raw == "\t" {
        '\t'
    } else {
        raw.chars().next().unwrap_or(',')
    }
}

fn csv_field(value: &str, delimiter: char) -> String {
    if value.contains([delimiter, '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if other.is_control() => out.push_str(&format!("\\u{:04x}", other as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

enum IntKind {
    Small,
    Int,
    Big,
}

fn integer_family(type_name: &str) -> Option<IntKind> {
    let lower = type_name.to_ascii_lowercase();
    if lower.contains("tinyint(1)") {
        return None;
    }
    let head = lower
        .split('(')
        .next()
        .unwrap_or(&lower)
        .trim()
        .trim_end_matches(" unsigned")
        .trim();
    match head {
        "bigint" | "int8" | "bigserial" | "serial8" => Some(IntKind::Big),
        "smallint" | "int2" | "smallserial" | "serial2" => Some(IntKind::Small),
        "integer" | "int" | "int4" | "serial" | "serial4" | "mediumint" | "tinyint" => {
            Some(IntKind::Int)
        }
        _ => None,
    }
}

fn laravel_column(column: &ColumnDef, single_key: bool) -> Option<String> {
    let name = php_quote(&column.name);
    let lower = column.type_name.to_ascii_lowercase();
    let mut line = if single_key && column.primary_key {
        match integer_family(&column.type_name) {
            Some(IntKind::Big) => format!("$table->bigIncrements({name})"),
            Some(IntKind::Small) => format!("$table->smallIncrements({name})"),
            Some(IntKind::Int) => format!("$table->increments({name})"),
            None => laravel_type(column, &name, &lower)?,
        }
    } else {
        laravel_type(column, &name, &lower)?
    };
    let increments = line.contains("Increments(");
    if column.nullable && !increments {
        line.push_str("->nullable()");
    }
    if !increments {
        if let Some(default) = column
            .default_sql
            .as_ref()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("null"))
        {
            line.push_str("->default(");
            line.push_str(&php_default(default));
            line.push(')');
        }
    }
    line.push(';');
    Some(line)
}

fn laravel_type(column: &ColumnDef, name: &str, lower: &str) -> Option<String> {
    let _ = column;
    if lower.contains("tinyint(1)") || lower.contains("bool") {
        return Some(format!("$table->boolean({name})"));
    }
    if let Some(kind) = integer_family(lower) {
        return Some(match kind {
            IntKind::Big => format!("$table->bigInteger({name})"),
            IntKind::Small => format!("$table->smallInteger({name})"),
            IntKind::Int => format!("$table->integer({name})"),
        });
    }
    if lower.contains("timestamp") || lower.contains("datetime") {
        return Some(format!("$table->timestamp({name})"));
    }
    if lower == "date" || lower.starts_with("date ") {
        return Some(format!("$table->date({name})"));
    }
    if lower.contains("double") || lower.contains("float") || lower == "real" {
        return Some(format!("$table->double({name})"));
    }
    if lower.contains("blob") || lower.contains("bytea") || lower.contains("binary") {
        return Some(format!("$table->binary({name})"));
    }
    if lower.contains("json") {
        return Some(format!("$table->json({name})"));
    }
    if lower.contains("uuid") {
        return Some(format!("$table->uuid({name})"));
    }
    if lower.contains("numeric") || lower.contains("decimal") {
        if let Some((precision, scale)) = decimal_parts(lower) {
            return Some(format!("$table->decimal({name}, {precision}, {scale})"));
        }
        return Some(format!("$table->decimal({name})"));
    }
    if lower.contains("char")
        || lower.contains("text")
        || lower.contains("string")
        || lower.contains("clob")
    {
        if let Some(len) = char_len(lower) {
            return Some(format!("$table->string({name}, {len})"));
        }
        return Some(format!("$table->string({name})"));
    }
    Some(format!("$table->string({name})"))
}

fn char_len(type_name: &str) -> Option<u32> {
    if !(type_name.contains("char") || type_name.contains("varchar")) {
        return None;
    }
    paren_first(type_name)
}

fn decimal_parts(type_name: &str) -> Option<(u32, u32)> {
    let start = type_name.find('(')?;
    let end = type_name[start..].find(')')? + start;
    let inner = &type_name[start + 1..end];
    let mut parts = inner.split(',');
    let precision = parts.next()?.trim().parse().ok()?;
    let scale = parts.next()?.trim().parse().ok()?;
    Some((precision, scale))
}

fn paren_first(type_name: &str) -> Option<u32> {
    let start = type_name.find('(')?;
    let end = type_name[start..].find(')')? + start;
    type_name[start + 1..end]
        .split(',')
        .next()?
        .trim()
        .parse()
        .ok()
}

fn php_default(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower == "true" || lower == "false" {
        return lower;
    }
    if raw == "0" || raw == "1" {
        return raw.to_string();
    }
    if raw
        .chars()
        .all(|ch| ch.is_ascii_digit() || ch == '.' || ch == '-')
        && !raw.is_empty()
    {
        return raw.to_string();
    }
    if lower.contains("current_timestamp")
        || lower.contains("now()")
        || lower.starts_with("nextval")
        || lower.contains("::")
    {
        return format!(
            "DB::raw('{}')",
            raw.replace('\\', "\\\\").replace('\'', "\\'")
        );
    }
    if let Some(inner) = strip_sql_quotes(raw) {
        return php_quote(&inner);
    }
    php_quote(raw)
}

fn strip_sql_quotes(raw: &str) -> Option<String> {
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        Some(raw[1..raw.len() - 1].replace("''", "'"))
    } else {
        None
    }
}

fn php_quote(value: &str) -> String {
    format!("'{}'", php_escape(value))
}

fn php_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tablex_core::ColumnInfo;

    fn col(
        name: &str,
        type_name: &str,
        nullable: bool,
        primary_key: bool,
        default_sql: Option<&str>,
    ) -> ColumnDef {
        ColumnDef {
            name: name.into(),
            type_name: type_name.into(),
            nullable,
            primary_key,
            default_sql: default_sql.map(str::to_string),
        }
    }

    fn customers() -> Vec<ColumnDef> {
        vec![
            col("id", "INTEGER", false, true, None),
            col("name", "TEXT", false, false, None),
            col("email", "varchar(255)", false, false, None),
            col("city", "TEXT", true, false, Some("'Rangoon'")),
        ]
    }

    #[test]
    fn sqlite_scripts_quote_and_skip_truncate() {
        assert_eq!(
            drop_script(
                EngineKind::Sqlite,
                "main",
                "customers",
                RelationKind::Table,
                true
            )
            .unwrap(),
            "DROP TABLE \"customers\";"
        );
        assert_eq!(
            drop_script(
                EngineKind::Sqlite,
                "main",
                "customer_orders",
                RelationKind::View,
                false
            )
            .unwrap(),
            "DROP VIEW \"customer_orders\";"
        );
        assert_eq!(
            truncate_script(EngineKind::Sqlite, "main", "customers", true).unwrap(),
            "DELETE FROM \"customers\";"
        );
        match ddl_source(EngineKind::Sqlite, "main", "customers", RelationKind::Table) {
            DdlSource::Query(sql) => assert_eq!(
                sql,
                "SELECT sql FROM sqlite_master WHERE name = 'customers' AND type IN ('table', 'view')"
            ),
            DdlSource::Reconstruct => panic!("sqlite reads sqlite_master"),
        }
        match ddl_source(EngineKind::Sqlite, "aux", "customers", RelationKind::Table) {
            DdlSource::Query(sql) => {
                assert!(sql.contains("\"aux\".sqlite_master"), "{sql}");
            }
            DdlSource::Reconstruct => panic!("attached schema still has sqlite_master"),
        }
        let catalog = column_catalog_sql(EngineKind::Sqlite, "main", "customers").unwrap();
        assert!(
            catalog.contains("pragma_table_info('customers')"),
            "{catalog}"
        );
        assert_eq!(
            clone_script(
                EngineKind::Sqlite,
                "main",
                "customers",
                "customers_copy",
                false
            )
            .unwrap(),
            "CREATE TABLE \"customers_copy\" AS SELECT * FROM \"customers\" WHERE 0;"
        );
        assert_eq!(
            clone_script(
                EngineKind::Sqlite,
                "main",
                "customers",
                "customers_copy",
                true
            )
            .unwrap(),
            "CREATE TABLE \"customers_copy\" AS SELECT * FROM \"customers\" WHERE 0;\n\
             INSERT INTO \"customers_copy\" SELECT * FROM \"customers\";"
        );
    }

    #[test]
    fn mysql_scripts_use_backticks_and_show_create() {
        assert_eq!(
            drop_script(
                EngineKind::Mysql,
                "shop",
                "orders",
                RelationKind::Table,
                true
            )
            .unwrap(),
            "DROP TABLE `shop`.`orders`;"
        );
        assert_eq!(
            truncate_script(EngineKind::Mysql, "shop", "orders", false).unwrap(),
            "TRUNCATE TABLE `shop`.`orders`;"
        );
        match ddl_source(EngineKind::Mysql, "shop", "orders", RelationKind::Table) {
            DdlSource::Query(sql) => assert_eq!(sql, "SHOW CREATE TABLE `shop`.`orders`"),
            DdlSource::Reconstruct => panic!("mysql uses SHOW CREATE TABLE"),
        }
        match ddl_source(
            EngineKind::Mysql,
            "shop",
            "customer_orders",
            RelationKind::View,
        ) {
            DdlSource::Query(sql) => assert_eq!(sql, "SHOW CREATE VIEW `shop`.`customer_orders`"),
            DdlSource::Reconstruct => panic!("mysql views use SHOW CREATE VIEW"),
        }
        let catalog = column_catalog_sql(EngineKind::Mysql, "shop", "orders").unwrap();
        assert!(catalog.contains("information_schema.COLUMNS"), "{catalog}");
        assert!(catalog.contains("TABLE_SCHEMA = 'shop'"), "{catalog}");
        assert_eq!(
            clone_script(EngineKind::Mysql, "shop", "orders", "orders_copy", true).unwrap(),
            "CREATE TABLE `shop`.`orders_copy` LIKE `shop`.`orders`;\n\
             INSERT INTO `shop`.`orders_copy` SELECT * FROM `shop`.`orders`;"
        );
    }

    #[test]
    fn postgres_scripts_reconstruct_and_cascade() {
        assert_eq!(
            drop_script(
                EngineKind::Postgres,
                "public",
                "brands",
                RelationKind::Table,
                false
            )
            .unwrap(),
            "DROP TABLE \"public\".\"brands\";"
        );
        assert_eq!(
            drop_script(
                EngineKind::Postgres,
                "public",
                "brands",
                RelationKind::Table,
                true
            )
            .unwrap(),
            "DROP TABLE \"public\".\"brands\" CASCADE;"
        );
        assert_eq!(
            truncate_script(EngineKind::Postgres, "public", "brands", false).unwrap(),
            "TRUNCATE TABLE \"public\".\"brands\";"
        );
        assert_eq!(
            truncate_script(EngineKind::Postgres, "public", "brands", true).unwrap(),
            "TRUNCATE TABLE \"public\".\"brands\" CASCADE;"
        );
        assert!(matches!(
            ddl_source(
                EngineKind::Postgres,
                "public",
                "brands",
                RelationKind::Table
            ),
            DdlSource::Reconstruct
        ));
        match ddl_source(
            EngineKind::Postgres,
            "public",
            "customer_orders",
            RelationKind::View,
        ) {
            DdlSource::Query(sql) => {
                assert!(sql.contains("pg_get_viewdef"), "{sql}");
                assert!(
                    sql.contains("CREATE OR REPLACE VIEW \"public\".\"customer_orders\""),
                    "{sql}"
                );
            }
            DdlSource::Reconstruct => panic!("postgres views use pg_get_viewdef"),
        }
        let catalog = column_catalog_sql(EngineKind::Postgres, "public", "brands").unwrap();
        assert!(catalog.contains("information_schema.columns"), "{catalog}");
        assert!(catalog.contains("PRIMARY KEY"), "{catalog}");
        assert!(catalog.contains("table_schema = 'public'"), "{catalog}");
        assert_eq!(
            clone_script(
                EngineKind::Postgres,
                "public",
                "brands",
                "brands_copy",
                false
            )
            .unwrap(),
            "CREATE TABLE \"public\".\"brands_copy\" (LIKE \"public\".\"brands\" INCLUDING ALL);"
        );
    }

    #[test]
    fn create_script_rebuilds_a_table_from_columns() {
        let columns = vec![
            col("id", "integer", false, true, None),
            col("title", "text", true, false, None),
        ];
        assert_eq!(
            create_script(EngineKind::Postgres, "public", "brands", &columns).unwrap(),
            "CREATE TABLE \"public\".\"brands\" (\n    \
             \"id\" integer NOT NULL,\n    \
             \"title\" text,\n    \
             PRIMARY KEY (\"id\")\n);"
        );
        let columns = vec![
            col("id", "bigint", false, true, None),
            col("qty", "int", true, false, Some("1")),
        ];
        assert_eq!(
            create_script(EngineKind::Mysql, "shop", "orders", &columns).unwrap(),
            "CREATE TABLE `shop`.`orders` (\n    \
             `id` bigint NOT NULL,\n    \
             `qty` int DEFAULT 1,\n    \
             PRIMARY KEY (`id`)\n);"
        );
    }

    #[test]
    fn laravel_maps_types_to_schema_builder_calls() {
        let php = laravel_migration("customers", &customers());
        assert!(php.contains("Schema::create('customers'"), "{php}");
        assert!(php.contains("$table->increments('id');"), "{php}");
        assert!(php.contains("$table->string('name');"), "{php}");
        assert!(php.contains("$table->string('email', 255);"), "{php}");
        assert!(
            php.contains("$table->string('city')->nullable()->default('Rangoon');"),
            "{php}"
        );
        assert!(php.contains("Schema::dropIfExists('customers');"), "{php}");

        let extra = vec![
            col("id", "bigint", false, true, None),
            col("qty", "integer", true, false, None),
            col("flag", "boolean", false, false, Some("true")),
            col(
                "updated_at",
                "timestamp",
                true,
                false,
                Some("CURRENT_TIMESTAMP"),
            ),
            col("price", "numeric(10,2)", true, false, None),
            col("blob", "bytea", true, false, None),
            col("code", "text", false, true, None),
        ];
        let php = laravel_migration("widgets", &extra);
        assert!(php.contains("$table->bigInteger('id');"), "{php}");
        assert!(php.contains("$table->integer('qty')->nullable();"), "{php}");
        assert!(
            php.contains("$table->boolean('flag')->default(true);"),
            "{php}"
        );
        assert!(
            php.contains(
                "$table->timestamp('updated_at')->nullable()->default(DB::raw('CURRENT_TIMESTAMP'));"
            ),
            "{php}"
        );
        assert!(
            php.contains("$table->decimal('price', 10, 2)->nullable();"),
            "{php}"
        );
        assert!(php.contains("$table->binary('blob')->nullable();"), "{php}");
        assert!(php.contains("$table->primary(['id', 'code']);"), "{php}");
    }

    #[test]
    fn pinned_names_sort_ahead_of_the_rest() {
        let pins = vec![
            ("main".into(), "orders".into()),
            ("main".into(), "customers".into()),
        ];
        let mut rows = vec!["customers", "orders", "notes"];
        rows.sort_by_key(|name| pin_order("main", name, &pins));
        assert_eq!(rows, ["orders", "customers", "notes"]);
    }

    #[test]
    fn catalog_rows_become_column_defs() {
        let result = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "column_name".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "column_type".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "is_nullable".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "column_key".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "column_default".into(),
                    type_name: "text".into(),
                },
            ],
            rows: vec![vec![
                CellValue::Text("id".into()),
                CellValue::Text("integer".into()),
                CellValue::Text("NO".into()),
                CellValue::Text("PRI".into()),
                CellValue::Null,
            ]],
            truncated: false,
        };
        let columns = parse_columns(&result);
        assert_eq!(columns.len(), 1);
        assert!(columns[0].primary_key);
        assert!(!columns[0].nullable);
        assert_eq!(columns[0].default_sql, None);
    }

    #[test]
    fn csv_and_inserts_quote_text_and_nulls() {
        let columns = vec!["id".into(), "name".into()];
        let rows = vec![
            vec![
                CellValue::Text("1".into()),
                CellValue::Text("Ada, Lovelace".into()),
            ],
            vec![CellValue::Text("2".into()), CellValue::Null],
        ];
        assert_eq!(
            csv_export(&columns, &rows, &CsvOptions::default()),
            "id,name\n1,\"Ada, Lovelace\"\n2,\n"
        );
        let options = CsvOptions {
            header: false,
            delimiter: ";".into(),
            null_as: "\\N".into(),
        };
        let semi = vec![
            vec![
                CellValue::Text("1".into()),
                CellValue::Text("Ada; Lovelace".into()),
            ],
            vec![CellValue::Text("2".into()), CellValue::Null],
        ];
        assert_eq!(
            csv_export(&columns, &semi, &options),
            "1;\"Ada; Lovelace\"\n2;\\N\n"
        );
        assert_eq!(
            insert_script(EngineKind::Sqlite, "main", "customers", &columns, &rows).unwrap(),
            "INSERT INTO \"customers\" (\"id\", \"name\") VALUES\n    \
             ('1', 'Ada, Lovelace'),\n    \
             ('2', NULL);"
        );
    }

    #[test]
    fn sql_export_can_include_create_and_inserts() {
        let columns = vec!["id".into(), "name".into()];
        let defs = vec![
            col("id", "integer", false, true, None),
            col("name", "text", true, false, None),
            col("city", "text", true, false, None),
        ];
        let rows = vec![vec![
            CellValue::Text("1".into()),
            CellValue::Text("Ada".into()),
        ]];
        let data_only = export_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            None,
            &columns,
            &rows,
            false,
            true,
        )
        .unwrap();
        assert!(
            data_only.starts_with("INSERT INTO \"customers\""),
            "{data_only}"
        );
        assert!(!data_only.contains("CREATE TABLE"));
        let both = export_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            Some(&defs),
            &columns,
            &rows,
            true,
            true,
        )
        .unwrap();
        assert!(both.contains("CREATE TABLE \"customers\""), "{both}");
        assert!(!both.contains("\"city\""), "{both}");
        assert!(
            both.contains("INSERT INTO \"customers\" (\"id\", \"name\")"),
            "{both}"
        );
        let structure = export_sql(
            EngineKind::Postgres,
            "public",
            "customers",
            Some(&defs),
            &[],
            &[],
            true,
            false,
        )
        .unwrap();
        assert!(
            structure.contains("CREATE TABLE \"public\".\"customers\""),
            "{structure}"
        );
        assert!(structure.contains("\"city\" text"), "{structure}");
        assert!(!structure.contains("INSERT"), "{structure}");
    }

    #[test]
    fn rename_relation_script_matches_dialect() {
        let pg = rename_relation_script(
            EngineKind::Postgres,
            "public",
            "customers",
            "clients",
            RelationKind::Table,
        )
        .unwrap();
        assert_eq!(pg, "ALTER TABLE \"public\".\"customers\" RENAME TO \"clients\";");

        let pg_view = rename_relation_script(
            EngineKind::Postgres,
            "public",
            "v_customers",
            "v_clients",
            RelationKind::View,
        )
        .unwrap();
        assert_eq!(pg_view, "ALTER VIEW \"public\".\"v_customers\" RENAME TO \"v_clients\";");

        let mysql = rename_relation_script(
            EngineKind::Mysql,
            "store",
            "customers",
            "clients",
            RelationKind::Table,
        )
        .unwrap();
        assert_eq!(mysql, "RENAME TABLE `store`.`customers` TO `store`.`clients`;");

        let sqlite = rename_relation_script(
            EngineKind::Sqlite,
            "main",
            "customers",
            "clients",
            RelationKind::Table,
        )
        .unwrap();
        assert_eq!(sqlite, "ALTER TABLE \"customers\" RENAME TO \"clients\";");
    }
}
