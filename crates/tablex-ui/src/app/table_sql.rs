//! SQL that TableX sends when a table tab loads data, structure, or indexes.
//!
//! Filters, hidden columns, sort, and the limit/offset popover all become part
//! of this statement. The table tab logs the same text it executes.

use tablex_core::{qualified_name, quote_ident, CellValue, EngineKind};

use super::sql_literal;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterOp {
    Eq,
    Ne,
    Lt,
    Gt,
    Lte,
    Gte,
    Contains,
    StartsWith,
    EndsWith,
    In,
    NotIn,
    IsNull,
    IsNotNull,
    /// The value is a boolean SQL expression, ANDed as-is. The column is ignored.
    Raw,
}

impl FilterOp {
    pub(super) const ALL: [FilterOp; 14] = [
        Self::Eq,
        Self::Ne,
        Self::Lt,
        Self::Gt,
        Self::Lte,
        Self::Gte,
        Self::Contains,
        Self::StartsWith,
        Self::EndsWith,
        Self::In,
        Self::NotIn,
        Self::IsNull,
        Self::IsNotNull,
        Self::Raw,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Eq => "=",
            Self::Ne => "<>",
            Self::Lt => "<",
            Self::Gt => ">",
            Self::Lte => "<=",
            Self::Gte => ">=",
            Self::Contains => "Contains",
            Self::StartsWith => "Starts with",
            Self::EndsWith => "Ends with",
            Self::In => "IN",
            Self::NotIn => "NOT IN",
            Self::IsNull => "IS NULL",
            Self::IsNotNull => "IS NOT NULL",
            Self::Raw => "Raw SQL",
        }
    }

    pub(super) fn needs_value(self) -> bool {
        !matches!(self, Self::IsNull | Self::IsNotNull)
    }
}

/// Enter in the focused filter value field applies the row, the same as Apply.
///
/// `active` means this field has the caret. The caller keeps that focus:
/// a single-line edit would otherwise blur on Enter and the next key
/// (typing, Ctrl/Cmd+A) would hit the grid.
pub(super) fn filter_value_enter_applies(active: bool, enter_pressed: bool) -> bool {
    active && enter_pressed
}

#[derive(Clone)]
pub(super) struct RowFilter {
    pub on: bool,
    pub column: String,
    pub op: FilterOp,
    pub value: String,
}

impl RowFilter {
    pub(super) fn new(column: impl Into<String>) -> Self {
        Self {
            on: true,
            column: column.into(),
            op: FilterOp::Eq,
            value: String::new(),
        }
    }
}

#[allow(dead_code)]
pub(super) fn table_select_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[String],
    hidden: &[String],
    filters: &[RowFilter],
    sort_column: Option<&str>,
    sort_desc: bool,
    limit: u64,
    offset: u64,
) -> Option<String> {
    table_select_sql_with_pk(
        engine,
        schema,
        table,
        columns,
        hidden,
        filters,
        sort_column,
        sort_desc,
        &[],
        limit,
        offset,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn table_select_sql_with_pk(
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[String],
    hidden: &[String],
    filters: &[RowFilter],
    sort_column: Option<&str>,
    sort_desc: bool,
    pk_columns: &[String],
    limit: u64,
    offset: u64,
) -> Option<String> {
    let from = qualified_name(engine, schema, table).ok()?;
    let projection = projection(engine, columns, hidden)?;
    let mut sql = format!("SELECT {projection} FROM {from}");
    if let Some(clause) = where_clause(engine, filters) {
        sql.push_str(" WHERE ");
        sql.push_str(&clause);
    }
    let limit = limit.max(1);
    let mut has_order = false;
    if let Some(column) = sort_column.filter(|column| !column.is_empty()) {
        let quoted = quote_ident(engine, column).ok()?;
        let direction = if sort_desc { "DESC" } else { "ASC" };
        sql.push_str(&format!(" ORDER BY {quoted} {direction}"));
        has_order = true;
    } else if !pk_columns.is_empty() {
        let mut pk_terms = Vec::with_capacity(pk_columns.len());
        for pk in pk_columns {
            if !pk.is_empty() {
                if let Ok(quoted) = quote_ident(engine, pk) {
                    pk_terms.push(format!("{quoted} ASC"));
                }
            }
        }
        if !pk_terms.is_empty() {
            sql.push_str(" ORDER BY ");
            sql.push_str(&pk_terms.join(", "));
            has_order = true;
        }
    }
    match engine {
        EngineKind::SqlServer => {
            // OFFSET/FETCH requires ORDER BY on SQL Server.
            if !has_order {
                sql.push_str(" ORDER BY (SELECT NULL)");
            }
            sql.push_str(&format!(
                " OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY"
            ));
        }
        EngineKind::Redis => return None,
        EngineKind::Postgres | EngineKind::Mysql | EngineKind::Sqlite => {
            sql.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
        }
    }
    Some(sql)
}

pub(super) fn table_count_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    filters: &[RowFilter],
) -> Option<String> {
    let from = qualified_name(engine, schema, table).ok()?;
    let mut sql = format!("SELECT COUNT(*) AS table_rows FROM {from}");
    if let Some(clause) = where_clause(engine, filters) {
        sql.push_str(" WHERE ");
        sql.push_str(&clause);
    }
    Some(sql)
}

pub(super) fn structure_sql(engine: EngineKind, schema: &str, table: &str) -> Option<String> {
    let table_lit = sql_literal(table);
    match engine {
        EngineKind::Sqlite => Some(format!(
            "SELECT c.name AS name, c.type AS type, \
             CASE WHEN c.\"notnull\" = 0 AND c.pk = 0 THEN 'YES' ELSE 'NO' END AS nullable, \
             c.dflt_value AS \"default\", \
             CASE WHEN c.pk > 0 THEN 'PK' ELSE '' END AS key, \
             COALESCE((SELECT f.\"table\" || '(' || f.\"to\" || ')' \
                FROM pragma_foreign_key_list({table_lit}) AS f \
                WHERE f.\"from\" = c.name LIMIT 1), '') AS foreign_key \
             FROM pragma_table_info({table_lit}) AS c \
             ORDER BY c.cid"
        )),
        EngineKind::Postgres => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT c.column_name AS name, \
                 COALESCE(( \
                    SELECT pg_catalog.format_type(a.atttypid, a.atttypmod) \
                    FROM pg_catalog.pg_attribute a \
                    JOIN pg_catalog.pg_class cls ON cls.oid = a.attrelid \
                    JOIN pg_catalog.pg_namespace ns ON ns.oid = cls.relnamespace \
                    WHERE ns.nspname = c.table_schema AND cls.relname = c.table_name \
                      AND a.attname = c.column_name AND a.attnum > 0 AND NOT a.attisdropped \
                    LIMIT 1 \
                 ), c.data_type) AS type, c.is_nullable AS nullable, \
                 c.column_default AS \"default\", \
                 CASE WHEN EXISTS ( \
                    SELECT 1 FROM information_schema.table_constraints tc \
                    JOIN information_schema.key_column_usage kcu \
                      ON kcu.constraint_name = tc.constraint_name \
                     AND kcu.table_schema = tc.table_schema \
                    WHERE tc.table_schema = c.table_schema AND tc.table_name = c.table_name \
                      AND tc.constraint_type = 'PRIMARY KEY' AND kcu.column_name = c.column_name \
                 ) THEN 'PK' ELSE '' END AS key, \
                 COALESCE(( \
                    SELECT ccu.table_name || '(' || ccu.column_name || ')' \
                    FROM information_schema.table_constraints tc \
                    JOIN information_schema.key_column_usage kcu \
                      ON kcu.constraint_name = tc.constraint_name \
                     AND kcu.table_schema = tc.table_schema \
                    JOIN information_schema.constraint_column_usage ccu \
                      ON ccu.constraint_name = tc.constraint_name \
                     AND ccu.table_schema = tc.table_schema \
                    WHERE tc.table_schema = c.table_schema AND tc.table_name = c.table_name \
                      AND tc.constraint_type = 'FOREIGN KEY' AND kcu.column_name = c.column_name \
                    LIMIT 1 \
                 ), '') AS foreign_key \
                 FROM information_schema.columns c \
                 WHERE c.table_schema = {schema_lit} AND c.table_name = {table_lit} \
                 ORDER BY c.ordinal_position"
            ))
        }
        EngineKind::Mysql => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT c.COLUMN_NAME AS name, c.COLUMN_TYPE AS type, c.IS_NULLABLE AS nullable, \
                 c.COLUMN_DEFAULT AS `default`, c.COLUMN_KEY AS `key`, \
                 COALESCE(( \
                    SELECT CONCAT(kcu.REFERENCED_TABLE_NAME, '(', kcu.REFERENCED_COLUMN_NAME, ')') \
                    FROM information_schema.KEY_COLUMN_USAGE kcu \
                    WHERE kcu.TABLE_SCHEMA = c.TABLE_SCHEMA AND kcu.TABLE_NAME = c.TABLE_NAME \
                      AND kcu.COLUMN_NAME = c.COLUMN_NAME \
                      AND kcu.REFERENCED_TABLE_NAME IS NOT NULL \
                    LIMIT 1 \
                 ), '') AS foreign_key \
                 FROM information_schema.COLUMNS c \
                 WHERE c.TABLE_SCHEMA = {schema_lit} AND c.TABLE_NAME = {table_lit} \
                 ORDER BY c.ORDINAL_POSITION"
            ))
        }
        EngineKind::SqlServer => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT c.name AS name, \
                 TYPE_NAME(c.user_type_id) AS type, \
                 CASE WHEN c.is_nullable = 1 THEN 'YES' ELSE 'NO' END AS nullable, \
                 ISNULL(dc.definition, '') AS [default], \
                 CASE WHEN EXISTS ( \
                    SELECT 1 FROM sys.index_columns ic \
                    INNER JOIN sys.indexes i ON i.object_id = ic.object_id AND i.index_id = ic.index_id \
                    WHERE ic.object_id = c.object_id AND ic.column_id = c.column_id AND i.is_primary_key = 1 \
                 ) THEN 'PK' ELSE '' END AS [key], \
                 ISNULL(( \
                    SELECT OBJECT_NAME(fk.referenced_object_id) + '(' + rc.name + ')' \
                    FROM sys.foreign_key_columns fkc \
                    INNER JOIN sys.foreign_keys fk ON fk.object_id = fkc.constraint_object_id \
                    INNER JOIN sys.columns rc ON rc.object_id = fkc.referenced_object_id \
                      AND rc.column_id = fkc.referenced_column_id \
                    WHERE fkc.parent_object_id = c.object_id AND fkc.parent_column_id = c.column_id \
                 ), '') AS foreign_key \
                 FROM sys.columns c \
                 INNER JOIN sys.tables t ON t.object_id = c.object_id \
                 INNER JOIN sys.schemas s ON s.schema_id = t.schema_id \
                 LEFT JOIN sys.default_constraints dc ON dc.parent_object_id = c.object_id \
                   AND dc.parent_column_id = c.column_id \
                 WHERE s.name = {schema_lit} AND t.name = {table_lit} \
                 ORDER BY c.column_id"
            ))
        }
        EngineKind::Redis => None,
    }
}

pub(super) fn index_sql(engine: EngineKind, schema: &str, table: &str) -> Option<String> {
    let table_lit = sql_literal(table);
    match engine {
        EngineKind::Sqlite => Some(format!(
            "SELECT name, kind, origin, columns FROM ( \
                SELECT 'PRIMARY' AS name, 'PRIMARY KEY' AS kind, 'pk' AS origin, \
                    (SELECT group_concat(c.name, ', ') FROM pragma_table_info({table_lit}) AS c WHERE c.pk > 0) AS columns, \
                    0 AS ord \
                WHERE EXISTS (SELECT 1 FROM pragma_table_info({table_lit}) AS c WHERE c.pk > 0) \
                UNION ALL \
                SELECT il.name, \
                    CASE WHEN il.\"unique\" = 1 THEN 'UNIQUE' ELSE '' END, \
                    il.origin, \
                    (SELECT group_concat(ii.name, ', ') FROM pragma_index_info(il.name) AS ii), \
                    1 \
                FROM pragma_index_list({table_lit}) AS il \
             ) ORDER BY ord, name"
        )),
        EngineKind::Postgres => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT indexname AS name, indexdef AS definition \
                 FROM pg_indexes \
                 WHERE schemaname = {schema_lit} AND tablename = {table_lit} \
                 ORDER BY indexname"
            ))
        }
        EngineKind::Mysql => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT INDEX_NAME AS name, \
                 CASE WHEN NON_UNIQUE = 0 THEN 'UNIQUE' ELSE '' END AS kind, \
                 GROUP_CONCAT(COLUMN_NAME ORDER BY SEQ_IN_INDEX) AS columns \
                 FROM information_schema.STATISTICS \
                 WHERE TABLE_SCHEMA = {schema_lit} AND TABLE_NAME = {table_lit} \
                 GROUP BY INDEX_NAME, NON_UNIQUE \
                 ORDER BY INDEX_NAME"
            ))
        }
        EngineKind::SqlServer => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT i.name AS name, \
                 CASE WHEN i.is_primary_key = 1 THEN 'PRIMARY KEY' \
                      WHEN i.is_unique = 1 THEN 'UNIQUE' ELSE '' END AS kind, \
                 STUFF(( \
                    SELECT ', ' + c.name \
                    FROM sys.index_columns ic \
                    INNER JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id \
                    WHERE ic.object_id = i.object_id AND ic.index_id = i.index_id \
                    ORDER BY ic.key_ordinal \
                    FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, '') AS columns \
                 FROM sys.indexes i \
                 INNER JOIN sys.tables t ON t.object_id = i.object_id \
                 INNER JOIN sys.schemas s ON s.schema_id = t.schema_id \
                 WHERE s.name = {schema_lit} AND t.name = {table_lit} AND i.name IS NOT NULL \
                 ORDER BY i.name"
            ))
        }
        EngineKind::Redis => None,
    }
}

pub(super) fn relation_sql(engine: EngineKind, schema: &str, table: &str) -> Option<String> {
    let table_lit = sql_literal(table);
    match engine {
        EngineKind::Sqlite => Some(format!(
            "SELECT \
                'fk_' || f.\"table\" || '_' || f.\"from\" || '_' || f.id AS name, \
                f.\"from\" AS from_column, \
                f.\"table\" AS target_table, \
                f.\"to\" AS target_column, \
                f.on_update, \
                f.on_delete \
             FROM pragma_foreign_key_list({table_lit}) AS f \
             ORDER BY f.id, f.seq"
        )),
        EngineKind::Postgres => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT \
                    tc.constraint_name AS name, \
                    kcu.column_name AS from_column, \
                    ccu.table_name AS target_table, \
                    ccu.column_name AS target_column, \
                    rc.update_rule AS on_update, \
                    rc.delete_rule AS on_delete \
                 FROM information_schema.table_constraints tc \
                 JOIN information_schema.key_column_usage kcu \
                   ON tc.constraint_name = kcu.constraint_name \
                  AND tc.table_schema = kcu.table_schema \
                 JOIN information_schema.referential_constraints rc \
                   ON tc.constraint_name = rc.constraint_name \
                  AND tc.table_schema = rc.constraint_schema \
                 JOIN information_schema.constraint_column_usage ccu \
                   ON rc.unique_constraint_name = ccu.constraint_name \
                  AND rc.unique_constraint_schema = ccu.constraint_schema \
                 WHERE tc.constraint_type = 'FOREIGN KEY' \
                   AND tc.table_schema = {schema_lit} \
                   AND tc.table_name = {table_lit} \
                 ORDER BY tc.constraint_name, kcu.ordinal_position"
            ))
        }
        EngineKind::Mysql => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT \
                    kcu.CONSTRAINT_NAME AS name, \
                    kcu.COLUMN_NAME AS from_column, \
                    kcu.REFERENCED_TABLE_NAME AS target_table, \
                    kcu.REFERENCED_COLUMN_NAME AS target_column, \
                    rc.UPDATE_RULE AS on_update, \
                    rc.DELETE_RULE AS on_delete \
                 FROM information_schema.KEY_COLUMN_USAGE kcu \
                 JOIN information_schema.REFERENTIAL_CONSTRAINTS rc \
                   ON kcu.CONSTRAINT_NAME = rc.CONSTRAINT_NAME \
                  AND kcu.CONSTRAINT_SCHEMA = rc.CONSTRAINT_SCHEMA \
                 WHERE kcu.TABLE_SCHEMA = {schema_lit} \
                   AND kcu.TABLE_NAME = {table_lit} \
                   AND kcu.REFERENCED_TABLE_NAME IS NOT NULL \
                 ORDER BY kcu.CONSTRAINT_NAME, kcu.ORDINAL_POSITION"
            ))
        }
        EngineKind::SqlServer => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT \
                    fk.name AS name, \
                    col.name AS from_column, \
                    ref_t.name AS target_table, \
                    ref_col.name AS target_column, \
                    fk.update_referential_action_desc AS on_update, \
                    fk.delete_referential_action_desc AS on_delete \
                 FROM sys.foreign_keys fk \
                 INNER JOIN sys.foreign_key_columns fkc ON fk.object_id = fkc.constraint_object_id \
                 INNER JOIN sys.tables t ON t.object_id = fk.parent_object_id \
                 INNER JOIN sys.schemas s ON s.schema_id = t.schema_id \
                 INNER JOIN sys.columns col ON col.object_id = fkc.parent_object_id AND col.column_id = fkc.parent_column_id \
                 INNER JOIN sys.tables ref_t ON ref_t.object_id = fk.referenced_object_id \
                 INNER JOIN sys.columns ref_col ON ref_col.object_id = fkc.referenced_object_id AND ref_col.column_id = fkc.referenced_column_id \
                 WHERE s.name = {schema_lit} AND t.name = {table_lit} \
                 ORDER BY fk.name"
            ))
        }
        EngineKind::Redis => None,
    }
}

pub(super) fn add_foreign_key_template(engine: EngineKind, schema: &str, table: &str) -> String {
    let qual = qualified_name(engine, schema, table).unwrap_or_else(|_| table.to_string());
    match engine {
        EngineKind::Sqlite => format!(
            "-- SQLite foreign keys are defined during CREATE TABLE.\n\
             -- Example table definition with foreign key:\n\
             -- CREATE TABLE {qual} (\n\
             --     id INTEGER PRIMARY KEY,\n\
             --     parent_id INTEGER REFERENCES parent_table(id) ON DELETE CASCADE\n\
             -- );"
        ),
        EngineKind::Postgres | EngineKind::SqlServer | EngineKind::Mysql => format!(
            "ALTER TABLE {qual}\n\
             ADD CONSTRAINT fk_{table}_ref\n\
             FOREIGN KEY (parent_id)\n\
             REFERENCES target_table (id)\n\
             ON UPDATE CASCADE\n\
             ON DELETE SET NULL;"
        ),
        EngineKind::Redis => String::new(),
    }
}

#[allow(dead_code)]
pub(super) fn drop_foreign_key_sql(engine: EngineKind, schema: &str, table: &str, constraint_name: &str) -> String {
    let qual = qualified_name(engine, schema, table).unwrap_or_else(|_| table.to_string());
    match engine {
        EngineKind::Mysql => format!("ALTER TABLE {qual} DROP FOREIGN KEY `{constraint_name}`;"),
        EngineKind::Postgres | EngineKind::SqlServer => format!("ALTER TABLE {qual} DROP CONSTRAINT \"{constraint_name}\";"),
        EngineKind::Sqlite => format!("-- SQLite does not support ALTER TABLE DROP CONSTRAINT directly."),
        EngineKind::Redis => String::new(),
    }
}

#[allow(dead_code)]
pub(super) fn trigger_list_sql(engine: EngineKind, schema: &str) -> Option<String> {
    let schema_lit = sql_literal(schema);
    match engine {
        EngineKind::Sqlite => Some(
            "SELECT name, tbl_name AS target_table, 'trigger' AS kind \
             FROM sqlite_master \
             WHERE type = 'trigger' AND name NOT LIKE 'sqlite_%' \
             ORDER BY name".to_string()
        ),
        EngineKind::Postgres => {
            if schema.is_empty() { return None; }
            Some(format!(
                "SELECT trigger_name AS name, event_object_table AS target_table, action_timing AS timing, event_manipulation AS event \
                 FROM information_schema.triggers \
                 WHERE trigger_schema = {schema_lit} \
                 ORDER BY trigger_name"
            ))
        }
        EngineKind::Mysql => {
            if schema.is_empty() { return None; }
            Some(format!(
                "SELECT TRIGGER_NAME AS name, EVENT_OBJECT_TABLE AS target_table, ACTION_TIMING AS timing, EVENT_MANIPULATION AS event \
                 FROM information_schema.TRIGGERS \
                 WHERE TRIGGER_SCHEMA = {schema_lit} \
                 ORDER BY TRIGGER_NAME"
            ))
        }
        EngineKind::SqlServer => {
            Some(
                "SELECT t.name AS name, OBJECT_NAME(t.parent_id) AS target_table, \
                 CASE WHEN t.is_disabled = 1 THEN 'DISABLED' ELSE 'ACTIVE' END AS status \
                 FROM sys.triggers t \
                 ORDER BY t.name".to_string()
            )
        }
        EngineKind::Redis => None,
    }
}

pub(super) fn sequence_list_sql(engine: EngineKind, schema: &str) -> Option<String> {
    let schema_lit = sql_literal(schema);
    match engine {
        EngineKind::Sqlite => Some(
            "SELECT name, seq AS current_value \
             FROM sqlite_sequence \
             ORDER BY name".to_string()
        ),
        EngineKind::Postgres => {
            if schema.is_empty() { return None; }
            Some(format!(
                "SELECT sequence_name AS name, data_type, start_value, minimum_value, maximum_value, increment, cycle_option \
                 FROM information_schema.sequences \
                 WHERE sequence_schema = {schema_lit} \
                 ORDER BY sequence_name"
            ))
        }
        EngineKind::Mysql => {
            if schema.is_empty() { return None; }
            Some(format!(
                "SELECT TABLE_NAME AS name, AUTO_INCREMENT AS current_value \
                 FROM information_schema.TABLES \
                 WHERE TABLE_SCHEMA = {schema_lit} AND AUTO_INCREMENT IS NOT NULL \
                 ORDER BY TABLE_NAME"
            ))
        }
        EngineKind::SqlServer => {
            if schema.is_empty() { return None; }
            Some(format!(
                "SELECT seq.name AS name, TYPE_NAME(seq.user_type_id) AS data_type, seq.start_value, seq.increment, seq.current_value \
                 FROM sys.sequences seq \
                 INNER JOIN sys.schemas s ON s.schema_id = seq.schema_id \
                 WHERE s.name = {schema_lit} \
                 ORDER BY seq.name"
            ))
        }
        EngineKind::Redis => None,
    }
}

pub(super) fn trigger_def_sql(engine: EngineKind, schema: &str, trigger: &str) -> Option<String> {
    let trig_lit = sql_literal(trigger);
    match engine {
        EngineKind::Sqlite => Some(format!(
            "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = {trig_lit}"
        )),
        EngineKind::Postgres => {
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT pg_get_triggerdef(t.oid, true) AS definition \
                 FROM pg_trigger t \
                 JOIN pg_class c ON c.oid = t.tgrelid \
                 JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = {schema_lit} AND t.tgname = {trig_lit} AND NOT t.tgisinternal"
            ))
        }
        EngineKind::Mysql => {
            Some(format!(
                "SHOW CREATE TRIGGER `{schema}`.`{trigger}`"
            ))
        }
        EngineKind::SqlServer => {
            Some(format!(
                "SELECT OBJECT_DEFINITION(OBJECT_ID({trig_lit})) AS definition"
            ))
        }
        EngineKind::Redis => None,
    }
}

fn projection(engine: EngineKind, columns: &[String], hidden: &[String]) -> Option<String> {
    if columns.is_empty() {
        return Some("*".to_string());
    }
    let shown: Vec<&str> = columns
        .iter()
        .filter(|name| !hidden.iter().any(|hidden| hidden == *name))
        .map(String::as_str)
        .collect();
    if shown.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(shown.len());
    for name in shown {
        parts.push(quote_ident(engine, name).ok()?);
    }
    Some(parts.join(", "))
}

fn where_clause(engine: EngineKind, filters: &[RowFilter]) -> Option<String> {
    let mut parts = Vec::new();
    for filter in filters {
        if !filter.on {
            continue;
        }
        if filter.op == FilterOp::Raw {
            let sql = filter.value.trim();
            if !sql.is_empty() {
                parts.push(format!("({sql})"));
            }
            continue;
        }
        if filter.column.trim().is_empty() {
            continue;
        }
        let column = quote_ident(engine, filter.column.trim()).ok()?;
        let piece = match filter.op {
            FilterOp::Eq => format!("{column} = {}", sql_value(&filter.value)),
            FilterOp::Ne => format!("{column} <> {}", sql_value(&filter.value)),
            FilterOp::Lt => format!("{column} < {}", sql_value(&filter.value)),
            FilterOp::Gt => format!("{column} > {}", sql_value(&filter.value)),
            FilterOp::Lte => format!("{column} <= {}", sql_value(&filter.value)),
            FilterOp::Gte => format!("{column} >= {}", sql_value(&filter.value)),
            FilterOp::Contains => {
                format!(
                    "{column} LIKE {}",
                    sql_literal(&format!("%{}%", filter.value))
                )
            }
            FilterOp::StartsWith => {
                format!(
                    "{column} LIKE {}",
                    sql_literal(&format!("{}%", filter.value))
                )
            }
            FilterOp::EndsWith => {
                format!(
                    "{column} LIKE {}",
                    sql_literal(&format!("%{}", filter.value))
                )
            }
            FilterOp::In => {
                let items = format_in_clause(&filter.value);
                format!("{column} IN ({items})")
            }
            FilterOp::NotIn => {
                let items = format_in_clause(&filter.value);
                format!("{column} NOT IN ({items})")
            }
            FilterOp::IsNull => format!("{column} IS NULL"),
            FilterOp::IsNotNull => format!("{column} IS NOT NULL"),
            FilterOp::Raw => continue,
        };
        parts.push(piece);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" AND "))
    }
}

fn format_in_clause(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return "NULL".into();
    }
    let parts: Vec<String> = raw
        .split(',')
        .map(|item| {
            let item = item.trim();
            if item.parse::<i64>().is_ok()
                || (item.parse::<f64>().is_ok()
                    && !item.starts_with('+')
                    && (item.contains('.') || item.contains('e') || item.contains('E')))
            {
                item.to_string()
            } else {
                sql_literal(item)
            }
        })
        .collect();
    if parts.is_empty() {
        "NULL".into()
    } else {
        parts.join(", ")
    }
}

/// A cell the user changed and has not committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PendingValue {
    Null,
    Text(String),
    /// `SET col = DEFAULT`
    Default,
    /// Engine clock: `NOW()` on Postgres, `CURRENT_TIMESTAMP` on MySQL/SQLite,
    /// `SYSDATETIME()` on SQL Server.
    Now,
    /// `TRUE` / `FALSE`, or `1` / `0` on SQL Server.
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum UpdateError {
    NoPrimaryKey,
    MissingKey(String),
}

impl UpdateError {
    pub(super) fn message(&self) -> String {
        match self {
            Self::NoPrimaryKey => {
                "This table has no primary key, so the row cannot be updated.".into()
            }
            Self::MissingKey(name) => format!(
                "The primary key column {name} is not in this result, so the row cannot be updated."
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Consensus {
    Same(PendingValue),
    Multiple,
}

/// One value when every selected row agrees, otherwise `(multiple values)`.
pub(super) fn consensus(values: &[PendingValue]) -> Option<Consensus> {
    let first = values.first()?;
    if values.iter().all(|value| value == first) {
        Some(Consensus::Same(first.clone()))
    } else {
        Some(Consensus::Multiple)
    }
}

pub(super) fn cell_pending(cell: &CellValue) -> PendingValue {
    match cell {
        CellValue::Null => PendingValue::Null,
        CellValue::Text(text) => PendingValue::Text(text.clone()),
    }
}

pub(super) fn pending_display(value: &PendingValue) -> String {
    match value {
        PendingValue::Null => String::new(),
        PendingValue::Text(text) => text.clone(),
        PendingValue::Default => "DEFAULT".into(),
        PendingValue::Now => "NOW()".into(),
        PendingValue::Bool(true) => "TRUE".into(),
        PendingValue::Bool(false) => "FALSE".into(),
    }
}

pub(super) fn primary_key_sql(engine: EngineKind, schema: &str, table: &str) -> Option<String> {
    let table_lit = sql_literal(table);
    match engine {
        EngineKind::Sqlite => {
            let source = if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
                format!("pragma_table_info({table_lit})")
            } else {
                format!("pragma_table_info({table_lit}, {})", sql_literal(schema))
            };
            Some(format!(
                "SELECT c.name AS name FROM {source} AS c WHERE c.pk > 0 ORDER BY c.pk"
            ))
        }
        EngineKind::Postgres => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT kcu.column_name AS name \
                 FROM information_schema.table_constraints tc \
                 JOIN information_schema.key_column_usage kcu \
                   ON kcu.constraint_name = tc.constraint_name \
                  AND kcu.table_schema = tc.table_schema \
                  AND kcu.table_name = tc.table_name \
                 WHERE tc.table_schema = {schema_lit} AND tc.table_name = {table_lit} \
                   AND tc.constraint_type = 'PRIMARY KEY' \
                 ORDER BY kcu.ordinal_position"
            ))
        }
        EngineKind::Mysql => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT kcu.COLUMN_NAME AS name \
                 FROM information_schema.TABLE_CONSTRAINTS tc \
                 JOIN information_schema.KEY_COLUMN_USAGE kcu \
                   ON kcu.CONSTRAINT_NAME = tc.CONSTRAINT_NAME \
                  AND kcu.TABLE_SCHEMA = tc.TABLE_SCHEMA \
                  AND kcu.TABLE_NAME = tc.TABLE_NAME \
                 WHERE tc.TABLE_SCHEMA = {schema_lit} AND tc.TABLE_NAME = {table_lit} \
                   AND tc.CONSTRAINT_TYPE = 'PRIMARY KEY' \
                 ORDER BY kcu.ORDINAL_POSITION"
            ))
        }
        EngineKind::SqlServer => {
            if schema.is_empty() {
                return None;
            }
            let schema_lit = sql_literal(schema);
            Some(format!(
                "SELECT c.name AS name \
                 FROM sys.indexes i \
                 INNER JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
                 INNER JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id \
                 INNER JOIN sys.tables t ON t.object_id = i.object_id \
                 INNER JOIN sys.schemas s ON s.schema_id = t.schema_id \
                 WHERE s.name = {schema_lit} AND t.name = {table_lit} AND i.is_primary_key = 1 \
                 ORDER BY ic.key_ordinal"
            ))
        }
        EngineKind::Redis => None,
    }
}

/// `UPDATE` for one row. `WHERE` uses the original primary-key cells, so editing
/// the key itself still finds the row. `SET` lists only changed columns.
pub(super) fn update_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    pk_columns: &[String],
    columns: &[String],
    original: &[CellValue],
    changes: &[(String, PendingValue)],
) -> Result<String, UpdateError> {
    if pk_columns.is_empty() {
        return Err(UpdateError::NoPrimaryKey);
    }
    if changes.is_empty() {
        return Ok(String::new());
    }
    let target = qualified_name(engine, schema, table).map_err(|_| UpdateError::NoPrimaryKey)?;
    let mut assignments = Vec::new();
    for (name, value) in changes {
        let quoted =
            quote_ident(engine, name).map_err(|_| UpdateError::MissingKey(name.clone()))?;
        assignments.push(format!("{quoted} = {}", pending_literal(value, engine)));
    }
    let keys = pk_predicate(engine, pk_columns, columns, original)?;
    Ok(format!(
        "UPDATE {target} SET {} WHERE {keys}",
        assignments.join(", ")
    ))
}

/// `DELETE` for one loaded row. `WHERE` uses the original primary-key cells.
pub(super) fn delete_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    pk_columns: &[String],
    columns: &[String],
    original: &[CellValue],
) -> Result<String, UpdateError> {
    if pk_columns.is_empty() {
        return Err(UpdateError::NoPrimaryKey);
    }
    let target = qualified_name(engine, schema, table).map_err(|_| UpdateError::NoPrimaryKey)?;
    let keys = pk_predicate(engine, pk_columns, columns, original)?;
    Ok(format!("DELETE FROM {target} WHERE {keys}"))
}

/// `INSERT` for one staged row. An empty map uses the engine's default-values form.
pub(super) fn insert_row_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    values: &std::collections::HashMap<String, PendingValue>,
) -> Option<String> {
    if engine == EngineKind::Redis {
        return None;
    }
    let target = qualified_name(engine, schema, table).ok()?;
    if values.is_empty() {
        return Some(match engine {
            EngineKind::Mysql => format!("INSERT INTO {target} () VALUES ()"),
            EngineKind::Postgres | EngineKind::Sqlite | EngineKind::SqlServer => {
                format!("INSERT INTO {target} DEFAULT VALUES")
            }
            EngineKind::Redis => return None,
        });
    }
    let mut names: Vec<&String> = values.keys().collect();
    names.sort();
    let mut columns = Vec::new();
    let mut literals = Vec::new();
    for name in names {
        let quoted = quote_ident(engine, name).ok()?;
        columns.push(quoted);
        literals.push(pending_literal(&values[name], engine));
    }
    Some(format!(
        "INSERT INTO {target} ({}) VALUES ({})",
        columns.join(", "),
        literals.join(", ")
    ))
}

fn pk_predicate(
    engine: EngineKind,
    pk_columns: &[String],
    columns: &[String],
    original: &[CellValue],
) -> Result<String, UpdateError> {
    let mut keys = Vec::new();
    for name in pk_columns {
        let quoted =
            quote_ident(engine, name).map_err(|_| UpdateError::MissingKey(name.clone()))?;
        let Some(index) = columns.iter().position(|column| column == name) else {
            return Err(UpdateError::MissingKey(name.clone()));
        };
        let cell = original.get(index).unwrap_or(&CellValue::Null);
        keys.push(match cell {
            CellValue::Null => format!("{quoted} IS NULL"),
            CellValue::Text(text) => format!("{quoted} = {}", sql_literal(text)),
        });
    }
    Ok(keys.join(" AND "))
}

fn pending_literal(value: &PendingValue, engine: EngineKind) -> String {
    match value {
        PendingValue::Null => "NULL".into(),
        PendingValue::Text(text) => format_smart_literal(text, engine),
        PendingValue::Default => "DEFAULT".into(),
        PendingValue::Now => now_literal(engine).into(),
        PendingValue::Bool(flag) => bool_literal(engine, *flag).into(),
    }
}

pub(super) fn format_smart_literal(text: &str, engine: EngineKind) -> String {
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("NULL") {
        return "NULL".into();
    }
    if trimmed.eq_ignore_ascii_case("DEFAULT") {
        return "DEFAULT".into();
    }
    if trimmed.eq_ignore_ascii_case("TRUE") {
        return bool_literal(engine, true).into();
    }
    if trimmed.eq_ignore_ascii_case("FALSE") {
        return bool_literal(engine, false).into();
    }
    if trimmed.eq_ignore_ascii_case("NOW()") || trimmed.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
        return now_literal(engine).into();
    }
    // Explicit raw expression or unquoted literal hint prefix: e.g. "EXPR:..." or "RAW:..." or "SQL:..."
    if let Some(expr) = trimmed
        .strip_prefix("EXPR:")
        .or_else(|| trimmed.strip_prefix("expr:"))
        .or_else(|| trimmed.strip_prefix("RAW:"))
        .or_else(|| trimmed.strip_prefix("raw:"))
        .or_else(|| trimmed.strip_prefix("SQL:"))
        .or_else(|| trimmed.strip_prefix("sql:"))
    {
        return expr.trim().to_string();
    }
    sql_literal(text)
}

/// Dialect boolean literal. SQL Server `bit` takes 1 / 0; the others take TRUE / FALSE.
pub(super) fn bool_literal(engine: EngineKind, value: bool) -> &'static str {
    match engine {
        EngineKind::SqlServer => {
            if value {
                "1"
            } else {
                "0"
            }
        }
        EngineKind::Postgres | EngineKind::Mysql | EngineKind::Sqlite | EngineKind::Redis => {
            if value {
                "TRUE"
            } else {
                "FALSE"
            }
        }
    }
}

/// Dialect clock expression used when staging `NOW()` from the temporal menu.
pub(super) fn now_literal(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Postgres => "NOW()",
        EngineKind::Mysql | EngineKind::Sqlite => "CURRENT_TIMESTAMP",
        EngineKind::SqlServer => "SYSDATETIME()",
        EngineKind::Redis => "NOW()",
    }
}

fn sql_value(raw: &str) -> String {
    let value = raw.trim();
    if is_plain_number(value) {
        value.to_string()
    } else {
        sql_literal(value)
    }
}

fn is_plain_number(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let rest = value
        .strip_prefix('+')
        .or_else(|| value.strip_prefix('-'))
        .unwrap_or(value);
    if rest.is_empty() {
        return false;
    }
    if let Some((whole, frac)) = rest.split_once('.') {
        return !whole.is_empty()
            && !frac.is_empty()
            && !frac.contains('.')
            && digits(whole)
            && digits(frac)
            && !leading_zero(whole);
    }
    digits(rest) && !leading_zero(rest)
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|ch| ch.is_ascii_digit())
}

fn leading_zero(value: &str) -> bool {
    value.len() > 1 && value.starts_with('0')
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SchemaChange {
    AddColumn {
        name: String,
        type_name: String,
        not_null: bool,
        default_val: String,
        is_pk: bool,
        is_unique: bool,
    },
    RenameColumn { from: String, to: String },
    DropColumn { name: String },
    AddIndex { name: String, columns: String },
    DropIndex { name: String },
}

/// One statement for the structure dialog. The dialog shows this text before it runs.
pub(super) fn schema_change_sql(
    engine: EngineKind,
    schema: &str,
    table: &str,
    change: &SchemaChange,
) -> Result<String, String> {
    if engine == EngineKind::Redis {
        return Err("Redis has no columns or indexes to alter.".into());
    }
    let target = qualified_name(engine, schema, table).map_err(|err| err.to_string())?;
    match change {
        SchemaChange::AddColumn {
            name,
            type_name,
            not_null,
            default_val,
            is_pk,
            is_unique,
        } => {
            let trimmed_name = name.trim();
            if trimmed_name.is_empty() {
                return Err("Enter a column name.".into());
            }
            let name = quote_ident(engine, trimmed_name).map_err(|err| err.to_string())?;
            let type_name = type_name.trim();
            if type_name.is_empty() {
                return Err("Enter a column type.".into());
            }
            if type_name.chars().any(|ch| {
                !(ch.is_ascii_alphanumeric()
                    || ch == '_'
                    || ch == '('
                    || ch == ')'
                    || ch == ','
                    || ch == ' ')
            }) {
                return Err("Column type has unsupported characters.".into());
            }
            let verb = if engine == EngineKind::SqlServer {
                "ADD"
            } else {
                "ADD COLUMN"
            };
            let mut clause = format!("ALTER TABLE {target} {verb} {name} {type_name}");
            if *is_pk {
                clause.push_str(" PRIMARY KEY");
            } else if *is_unique {
                clause.push_str(" UNIQUE");
            }
            if *not_null && !*is_pk {
                clause.push_str(" NOT NULL");
            }
            let default_trimmed = default_val.trim();
            if !default_trimmed.is_empty() {
                clause.push_str(&format!(" DEFAULT {default_trimmed}"));
            }
            Ok(clause)
        }
        SchemaChange::RenameColumn { from, to } => {
            let from_name = from.trim();
            let to_name = to.trim();
            if from_name.is_empty() || to_name.is_empty() {
                return Err("Enter the current name and the new name.".into());
            }
            if engine == EngineKind::SqlServer {
                let path = if schema.is_empty() {
                    format!("{table}.{from_name}")
                } else {
                    format!("{schema}.{table}.{from_name}")
                };
                let path = path.replace('\'', "''");
                let to_lit = to_name.replace('\'', "''");
                return Ok(format!("EXEC sp_rename N'{path}', N'{to_lit}', N'COLUMN'"));
            }
            let from_sql = quote_ident(engine, from_name).map_err(|err| err.to_string())?;
            let to_sql = quote_ident(engine, to_name).map_err(|err| err.to_string())?;
            Ok(format!(
                "ALTER TABLE {target} RENAME COLUMN {from_sql} TO {to_sql}"
            ))
        }
        SchemaChange::DropColumn { name } => {
            let name = quote_ident(engine, name.trim()).map_err(|err| err.to_string())?;
            Ok(format!("ALTER TABLE {target} DROP COLUMN {name}"))
        }
        SchemaChange::AddIndex { name, columns } => {
            let index = quote_ident(engine, name.trim()).map_err(|err| err.to_string())?;
            let columns = quote_column_list(engine, columns)?;
            Ok(format!("CREATE INDEX {index} ON {target} ({columns})"))
        }
        SchemaChange::DropIndex { name } => {
            let index = quote_ident(engine, name.trim()).map_err(|err| err.to_string())?;
            match engine {
                EngineKind::Mysql => Ok(format!("DROP INDEX {index} ON {target}")),
                EngineKind::SqlServer => Ok(format!("DROP INDEX {index} ON {target}")),
                EngineKind::Postgres | EngineKind::Sqlite => {
                    let omit_schema = schema.is_empty()
                        || (engine == EngineKind::Sqlite && schema.eq_ignore_ascii_case("main"));
                    let qualified = if omit_schema {
                        index
                    } else {
                        let schema_sql =
                            quote_ident(engine, schema).map_err(|err| err.to_string())?;
                        format!("{schema_sql}.{index}")
                    };
                    Ok(format!("DROP INDEX {qualified}"))
                }
                EngineKind::Redis => unreachable!(),
            }
        }
    }
}

fn quote_column_list(engine: EngineKind, columns: &str) -> Result<String, String> {
    let mut quoted = Vec::new();
    for part in columns.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        quoted.push(quote_ident(engine, part).map_err(|err| err.to_string())?);
    }
    if quoted.is_empty() {
        return Err("Name the columns in the index.".into());
    }
    Ok(quoted.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_in_the_filter_value_applies() {
        assert!(filter_value_enter_applies(true, true));
        assert!(!filter_value_enter_applies(true, false));
        assert!(!filter_value_enter_applies(false, true));
        assert!(!filter_value_enter_applies(false, false));
    }

    #[test]
    fn filters_sort_columns_and_page_shape_the_select() {
        let filters = vec![
            RowFilter {
                on: true,
                column: "city".into(),
                op: FilterOp::Contains,
                value: "don".into(),
            },
            RowFilter {
                on: true,
                column: "id".into(),
                op: FilterOp::Gt,
                value: "1".into(),
            },
            RowFilter {
                on: false,
                column: "name".into(),
                op: FilterOp::Eq,
                value: "skip".into(),
            },
            RowFilter {
                on: true,
                column: "email".into(),
                op: FilterOp::IsNull,
                value: "ignored".into(),
            },
        ];
        let sql = table_select_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &["id".into(), "name".into(), "email".into(), "city".into()],
            &["email".into()],
            &filters,
            Some("name"),
            true,
            300,
            20,
        )
        .unwrap();
        assert!(sql.starts_with("SELECT \"id\", \"name\", \"city\" FROM \"customers\""));
        assert!(sql.contains("\"city\" LIKE '%don%'"));
        assert!(sql.contains("\"id\" > 1"));
        assert!(sql.contains("\"email\" IS NULL"));
        assert!(!sql.contains("skip"));
        assert!(sql.contains("ORDER BY \"name\" DESC"));
        assert!(sql.contains("LIMIT 300 OFFSET 20"));
        assert!(sql.matches(" AND ").count() >= 1);
    }

    #[test]
    fn count_uses_the_same_where_clause() {
        let filters = vec![RowFilter {
            on: true,
            column: "city".into(),
            op: FilterOp::Eq,
            value: "London".into(),
        }];
        let sql = table_count_sql(EngineKind::Mysql, "shop", "orders", &filters).unwrap();
        assert!(sql.contains("COUNT(*) AS table_rows"));
        assert!(sql.contains("FROM `shop`.`orders`"));
        assert!(sql.contains("`city` = 'London'"));
        assert!(!sql.contains("LIMIT"));
    }

    #[test]
    fn structure_and_index_sql_follow_the_engine() {
        let sqlite = structure_sql(EngineKind::Sqlite, "main", "customers").unwrap();
        assert!(sqlite.contains("pragma_table_info('customers')"));
        assert!(sqlite.contains("pragma_foreign_key_list('customers')"));
        assert!(sqlite.contains("nullable"));

        let mysql = structure_sql(EngineKind::Mysql, "shop", "orders").unwrap();
        assert!(mysql.contains("information_schema.COLUMNS"));
        assert!(mysql.contains("'shop'"));
        assert!(mysql.contains("'orders'"));

        let postgres = structure_sql(EngineKind::Postgres, "public", "orders").unwrap();
        assert!(postgres.contains("information_schema.columns"));
        assert!(postgres.contains("PRIMARY KEY"));
        assert!(postgres.contains("'public'"));

        let sqlite_idx = index_sql(EngineKind::Sqlite, "main", "customers").unwrap();
        assert!(sqlite_idx.contains("pragma_index_list('customers')"));
        assert!(sqlite_idx.contains("PRIMARY KEY"));
        let mysql_idx = index_sql(EngineKind::Mysql, "shop", "orders").unwrap();
        assert!(mysql_idx.contains("information_schema.STATISTICS"));
        let pg_idx = index_sql(EngineKind::Postgres, "public", "orders").unwrap();
        assert!(pg_idx.contains("pg_indexes"));
        assert!(index_sql(EngineKind::Postgres, "", "orders").is_none());
    }

    #[test]
    fn primary_key_sql_follows_the_engine() {
        let sqlite = primary_key_sql(EngineKind::Sqlite, "main", "customers").unwrap();
        assert!(sqlite.contains("pragma_table_info('customers')"));
        assert!(sqlite.contains("c.pk > 0"));
        assert!(!sqlite.contains("pragma_table_info('customers',"));

        let mysql = primary_key_sql(EngineKind::Mysql, "shop", "orders").unwrap();
        assert!(mysql.contains("information_schema.TABLE_CONSTRAINTS"));
        assert!(mysql.contains("'shop'"));
        assert!(mysql.contains("PRIMARY KEY"));

        let postgres = primary_key_sql(EngineKind::Postgres, "public", "orders").unwrap();
        assert!(postgres.contains("information_schema.table_constraints"));
        assert!(postgres.contains("'public'"));
        assert!(postgres.contains("ordinal_position"));
        assert!(primary_key_sql(EngineKind::Postgres, "", "orders").is_none());
    }

    #[test]
    fn update_sets_changed_columns_and_keys_on_the_original_primary_key() {
        let columns = ["id".to_string(), "name".to_string(), "city".to_string()];
        let original = [
            CellValue::Text("1".into()),
            CellValue::Text("Ada".into()),
            CellValue::Text("London".into()),
        ];
        let changes = [
            ("city".to_string(), PendingValue::Text("Rangoon".into())),
            ("name".to_string(), PendingValue::Null),
        ];
        let sqlite = update_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &["id".into()],
            &columns,
            &original,
            &changes,
        )
        .unwrap();
        assert_eq!(
            sqlite,
            "UPDATE \"customers\" SET \"city\" = 'Rangoon', \"name\" = NULL WHERE \"id\" = '1'"
        );

        let mysql = update_sql(
            EngineKind::Mysql,
            "shop",
            "orders",
            &["id".into(), "line".into()],
            &["id".into(), "line".into(), "qty".into()],
            &[
                CellValue::Text("4".into()),
                CellValue::Text("2".into()),
                CellValue::Text("9".into()),
            ],
            &[("qty".into(), PendingValue::Text("3".into()))],
        )
        .unwrap();
        assert_eq!(
            mysql,
            "UPDATE `shop`.`orders` SET `qty` = '3' WHERE `id` = '4' AND `line` = '2'"
        );

        let postgres = update_sql(
            EngineKind::Postgres,
            "public",
            "brands",
            &["id".into()],
            &["id".into(), "updated_at".into(), "title".into()],
            &[
                CellValue::Text("73".into()),
                CellValue::Text("2025-09-08 07:29:22".into()),
                CellValue::Text("old".into()),
            ],
            &[
                ("updated_at".into(), PendingValue::Now),
                ("title".into(), PendingValue::Default),
            ],
        )
        .unwrap();
        assert_eq!(
            postgres,
            "UPDATE \"public\".\"brands\" SET \"updated_at\" = NOW(), \"title\" = DEFAULT WHERE \"id\" = '73'"
        );

        let clock = update_sql(
            EngineKind::Sqlite,
            "main",
            "brands",
            &["id".into()],
            &["id".into(), "updated_at".into()],
            &[CellValue::Text("1".into()), CellValue::Text("old".into())],
            &[("updated_at".into(), PendingValue::Now)],
        )
        .unwrap();
        assert!(clock.contains("CURRENT_TIMESTAMP"));
        assert!(!clock.contains("NOW()"));

        let mysql_now = update_sql(
            EngineKind::Mysql,
            "shop",
            "brands",
            &["id".into()],
            &["id".into(), "updated_at".into()],
            &[CellValue::Text("1".into()), CellValue::Null],
            &[("updated_at".into(), PendingValue::Now)],
        )
        .unwrap();
        assert!(mysql_now.contains("CURRENT_TIMESTAMP"), "{mysql_now}");

        let sqlserver_now = update_sql(
            EngineKind::SqlServer,
            "dbo",
            "brands",
            &["id".into()],
            &["id".into(), "updated_at".into()],
            &[CellValue::Text("1".into()), CellValue::Null],
            &[("updated_at".into(), PendingValue::Now)],
        )
        .unwrap();
        assert!(sqlserver_now.contains("SYSDATETIME()"), "{sqlserver_now}");
        assert!(!sqlserver_now.contains("SYSUTCDATETIME"));
    }

    #[test]
    fn now_literal_matches_each_sql_dialect() {
        assert_eq!(now_literal(EngineKind::Postgres), "NOW()");
        assert_eq!(now_literal(EngineKind::Mysql), "CURRENT_TIMESTAMP");
        assert_eq!(now_literal(EngineKind::Sqlite), "CURRENT_TIMESTAMP");
        assert_eq!(now_literal(EngineKind::SqlServer), "SYSDATETIME()");
    }

    #[test]
    fn null_default_and_text_pending_literals_are_unquoted_keywords() {
        assert_eq!(
            pending_literal(&PendingValue::Null, EngineKind::Postgres),
            "NULL"
        );
        assert_eq!(
            pending_literal(&PendingValue::Default, EngineKind::Mysql),
            "DEFAULT"
        );
        assert_eq!(
            pending_literal(&PendingValue::Text("2025-01-01".into()), EngineKind::Sqlite),
            "'2025-01-01'"
        );
        assert_eq!(
            pending_literal(&PendingValue::Bool(true), EngineKind::Postgres),
            "TRUE"
        );
        assert_eq!(
            pending_literal(&PendingValue::Bool(false), EngineKind::Mysql),
            "FALSE"
        );
        assert_eq!(
            pending_literal(&PendingValue::Bool(true), EngineKind::SqlServer),
            "1"
        );
        assert_eq!(
            pending_literal(&PendingValue::Bool(false), EngineKind::SqlServer),
            "0"
        );
    }

    #[test]
    fn boolean_update_writes_keywords_not_quoted_strings() {
        let sql = update_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &["id".into()],
            &["id".into(), "is_active".into(), "flag".into()],
            &[
                CellValue::Text("1".into()),
                CellValue::Text("1".into()),
                CellValue::Text("0".into()),
            ],
            &[
                ("is_active".into(), PendingValue::Bool(false)),
                ("flag".into(), PendingValue::Default),
            ],
        )
        .unwrap();
        assert!(
            sql.contains("\"is_active\" = FALSE"),
            "{sql}"
        );
        assert!(sql.contains("\"flag\" = DEFAULT"), "{sql}");
        assert!(!sql.contains("'FALSE'"), "{sql}");
        assert!(!sql.contains("'DEFAULT'"), "{sql}");

        let null_sql = update_sql(
            EngineKind::Postgres,
            "public",
            "customers",
            &["id".into()],
            &["id".into(), "is_active".into()],
            &[
                CellValue::Text("1".into()),
                CellValue::Text("true".into()),
            ],
            &[("is_active".into(), PendingValue::Null)],
        )
        .unwrap();
        assert!(null_sql.contains("\"is_active\" = NULL"), "{null_sql}");
        assert!(!null_sql.contains("'NULL'"), "{null_sql}");
    }

    #[test]
    fn update_uses_the_original_key_when_the_key_itself_changes() {
        let sql = update_sql(
            EngineKind::Postgres,
            "public",
            "customers",
            &["id".into()],
            &["id".into(), "city".into()],
            &[
                CellValue::Text("1".into()),
                CellValue::Text("London".into()),
            ],
            &[("id".into(), PendingValue::Text("9".into()))],
        )
        .unwrap();
        assert_eq!(
            sql,
            "UPDATE \"public\".\"customers\" SET \"id\" = '9' WHERE \"id\" = '1'"
        );
    }

    #[test]
    fn update_refuses_a_table_without_a_primary_key() {
        let err = update_sql(
            EngineKind::Sqlite,
            "main",
            "notes",
            &[],
            &["body".into()],
            &[CellValue::Text("x".into())],
            &[("body".into(), PendingValue::Text("y".into()))],
        )
        .unwrap_err();
        assert_eq!(err, UpdateError::NoPrimaryKey);
        assert!(err.message().contains("no primary key"));

        let hidden = update_sql(
            EngineKind::Mysql,
            "shop",
            "orders",
            &["id".into()],
            &["name".into()],
            &[CellValue::Text("Ada".into())],
            &[("name".into(), PendingValue::Text("Grace".into()))],
        )
        .unwrap_err();
        assert_eq!(hidden, UpdateError::MissingKey("id".into()));
    }

    #[test]
    fn differing_cells_are_multiple_values() {
        let same = consensus(&[
            cell_pending(&CellValue::Text("London".into())),
            cell_pending(&CellValue::Text("London".into())),
        ]);
        assert_eq!(
            same,
            Some(Consensus::Same(PendingValue::Text("London".into())))
        );
        let mixed = consensus(&[PendingValue::Text("London".into()), PendingValue::Null]);
        assert_eq!(mixed, Some(Consensus::Multiple));
        assert_eq!(consensus(&[]), None);
    }

    #[tokio::test]
    async fn sqlite_update_changes_only_the_keyed_row() {
        use tablex_core::ConnectionConfig;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shop.db");
        let mut config = ConnectionConfig::sqlite("shop", path.display().to_string());
        config.create_if_missing = true;
        let session = tablex_drivers::connect(&config).await.unwrap();
        session
            .execute(
                "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT, city TEXT);
                 INSERT INTO customers (id, name, city) VALUES (1, 'Ada', 'London'), (2, 'Grace', 'New York');
                 CREATE TABLE notes (body TEXT);
                 INSERT INTO notes (body) VALUES ('x');",
                10,
            )
            .await
            .unwrap();

        let sql = update_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &["id".into()],
            &["id".into(), "name".into(), "city".into()],
            &[
                CellValue::Text("1".into()),
                CellValue::Text("Ada".into()),
                CellValue::Text("London".into()),
            ],
            &[("city".into(), PendingValue::Text("Rangoon".into()))],
        )
        .unwrap();
        session.execute(&sql, 10).await.unwrap();

        let got = session
            .execute("SELECT city FROM customers ORDER BY id", 10)
            .await
            .unwrap();
        let rows = got.result.unwrap().rows;
        assert_eq!(rows[0][0], CellValue::Text("Rangoon".into()));
        assert_eq!(rows[1][0], CellValue::Text("New York".into()));

        let refused = update_sql(
            EngineKind::Sqlite,
            "main",
            "notes",
            &[],
            &["body".into()],
            &[CellValue::Text("x".into())],
            &[("body".into(), PendingValue::Text("y".into()))],
        );
        assert!(matches!(refused, Err(UpdateError::NoPrimaryKey)));
    }

    #[test]
    fn delete_and_insert_sql_cover_staged_rows() {
        let delete = delete_sql(
            EngineKind::Postgres,
            "billing",
            "orders",
            &["id".into()],
            &["id".into(), "note".into()],
            &[CellValue::Text("7".into()), CellValue::Null],
        )
        .unwrap();
        assert_eq!(
            delete,
            "DELETE FROM \"billing\".\"orders\" WHERE \"id\" = '7'"
        );

        let empty = insert_row_sql(
            EngineKind::Postgres,
            "billing",
            "orders",
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert_eq!(empty, "INSERT INTO \"billing\".\"orders\" DEFAULT VALUES");

        let mysql = insert_row_sql(
            EngineKind::Mysql,
            "shop",
            "orders",
            &std::collections::HashMap::new(),
        )
        .unwrap();
        assert!(mysql.contains("() VALUES ()"), "{mysql}");

        let mut values = std::collections::HashMap::new();
        values.insert("note".into(), PendingValue::Text("hi".into()));
        values.insert("paid".into(), PendingValue::Null);
        let insert = insert_row_sql(EngineKind::Postgres, "billing", "orders", &values).unwrap();
        assert!(insert.contains("\"note\""));
        assert!(insert.contains("\"paid\""));
        assert!(insert.contains("NULL"));
        assert!(insert.contains("'hi'"));
        assert!(insert_row_sql(
            EngineKind::Redis,
            "",
            "orders",
            &std::collections::HashMap::new()
        )
        .is_none());
    }

    #[test]
    fn raw_sql_filter_is_anded_as_written() {
        let filters = vec![RowFilter {
            on: true,
            column: String::new(),
            op: FilterOp::Raw,
            value: "city <> 'London'".into(),
        }];
        let clause = where_clause(EngineKind::Sqlite, &filters).unwrap();
        assert_eq!(clause, "(city <> 'London')");
        let sql = table_select_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &[],
            &[],
            &filters,
            None,
            false,
            10,
            0,
        )
        .unwrap();
        assert!(sql.contains("WHERE (city <> 'London')"), "{sql}");
    }

    #[test]
    fn schema_change_sql_previews_alter_and_index() {
        let add = schema_change_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &SchemaChange::AddColumn {
                name: "note".into(),
                type_name: "TEXT".into(),
                not_null: false,
                default_val: String::new(),
                is_pk: false,
                is_unique: false,
            },
        )
        .unwrap();
        assert_eq!(add, "ALTER TABLE \"customers\" ADD COLUMN \"note\" TEXT");
        let rename = schema_change_sql(
            EngineKind::Postgres,
            "public",
            "customers",
            &SchemaChange::RenameColumn {
                from: "city".into(),
                to: "town".into(),
            },
        )
        .unwrap();
        assert!(
            rename.contains("RENAME COLUMN \"city\" TO \"town\""),
            "{rename}"
        );
        let index = schema_change_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &SchemaChange::AddIndex {
                name: "customers_city".into(),
                columns: "city, name".into(),
            },
        )
        .unwrap();
        assert!(
            index.contains("CREATE INDEX \"customers_city\" ON \"customers\" (\"city\", \"name\")"),
            "{index}"
        );
        let drop = schema_change_sql(
            EngineKind::Sqlite,
            "main",
            "customers",
            &SchemaChange::DropColumn {
                name: "note".into(),
            },
        )
        .unwrap();
        assert!(drop.contains("DROP COLUMN \"note\""), "{drop}");
        assert!(schema_change_sql(
            EngineKind::Redis,
            "",
            "customers",
            &SchemaChange::DropIndex { name: "x".into() },
        )
        .is_err());
    }

    #[test]
    fn test_relation_and_foreign_key_sql() {
        let sqlite = relation_sql(EngineKind::Sqlite, "main", "orders").unwrap();
        assert!(sqlite.contains("pragma_foreign_key_list('orders')"));

        let pg = relation_sql(EngineKind::Postgres, "public", "orders").unwrap();
        assert!(pg.contains("information_schema.referential_constraints"));

        let mysql = relation_sql(EngineKind::Mysql, "shop", "orders").unwrap();
        assert!(mysql.contains("information_schema.REFERENTIAL_CONSTRAINTS"));

        let mssql = relation_sql(EngineKind::SqlServer, "dbo", "orders").unwrap();
        assert!(mssql.contains("sys.foreign_keys"));

        assert_eq!(relation_sql(EngineKind::Redis, "", "orders"), None);

        let add_fk = add_foreign_key_template(EngineKind::Postgres, "public", "orders");
        assert!(add_fk.contains("ADD CONSTRAINT fk_orders_ref"));

        let drop_fk_pg = drop_foreign_key_sql(EngineKind::Postgres, "public", "orders", "fk_user");
        assert_eq!(drop_fk_pg, "ALTER TABLE \"public\".\"orders\" DROP CONSTRAINT \"fk_user\";");

        let drop_fk_my = drop_foreign_key_sql(EngineKind::Mysql, "shop", "orders", "fk_user");
        assert_eq!(drop_fk_my, "ALTER TABLE `shop`.`orders` DROP FOREIGN KEY `fk_user`;");
    }

    #[test]
    fn test_triggers_and_sequences_sql() {
        let sqlite_trig = trigger_list_sql(EngineKind::Sqlite, "main").unwrap();
        assert!(sqlite_trig.contains("type = 'trigger'"));

        let pg_trig = trigger_list_sql(EngineKind::Postgres, "public").unwrap();
        assert!(pg_trig.contains("information_schema.triggers"));

        let mysql_trig = trigger_list_sql(EngineKind::Mysql, "shop").unwrap();
        assert!(mysql_trig.contains("information_schema.TRIGGERS"));

        let mssql_trig = trigger_list_sql(EngineKind::SqlServer, "dbo").unwrap();
        assert!(mssql_trig.contains("sys.triggers"));

        let sqlite_seq = sequence_list_sql(EngineKind::Sqlite, "main").unwrap();
        assert!(sqlite_seq.contains("sqlite_sequence"));

        let pg_seq = sequence_list_sql(EngineKind::Postgres, "public").unwrap();
        assert!(pg_seq.contains("information_schema.sequences"));

        let trig_def_sqlite = trigger_def_sql(EngineKind::Sqlite, "main", "after_insert").unwrap();
        assert!(trig_def_sqlite.contains("sqlite_master"));

        let trig_def_pg = trigger_def_sql(EngineKind::Postgres, "public", "after_insert").unwrap();
        assert!(trig_def_pg.contains("pg_get_triggerdef"));
    }
}
