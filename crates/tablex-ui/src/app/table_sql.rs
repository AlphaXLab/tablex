//! SQL that TableX sends when a table tab loads data, structure, or indexes.
//!
//! Filters, hidden columns, sort, and the limit/offset popover all become part
//! of this statement. The table tab logs the same text it executes.

use tablex_core::{qualified_name, quote_ident, EngineKind};

use super::sql_literal;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterOp {
    Eq,
    Ne,
    Lt,
    Gt,
    Contains,
    IsNull,
    IsNotNull,
}

impl FilterOp {
    pub(super) const ALL: [FilterOp; 7] = [
        Self::Eq,
        Self::Ne,
        Self::Lt,
        Self::Gt,
        Self::Contains,
        Self::IsNull,
        Self::IsNotNull,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Eq => "=",
            Self::Ne => "<>",
            Self::Lt => "<",
            Self::Gt => ">",
            Self::Contains => "Contains",
            Self::IsNull => "IS NULL",
            Self::IsNotNull => "IS NOT NULL",
        }
    }

    pub(super) fn needs_value(self) -> bool {
        !matches!(self, Self::IsNull | Self::IsNotNull)
    }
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
    let from = qualified_name(engine, schema, table).ok()?;
    let projection = projection(engine, columns, hidden)?;
    let mut sql = format!("SELECT {projection} FROM {from}");
    if let Some(clause) = where_clause(engine, filters) {
        sql.push_str(" WHERE ");
        sql.push_str(&clause);
    }
    if let Some(column) = sort_column.filter(|column| !column.is_empty()) {
        let quoted = quote_ident(engine, column).ok()?;
        let direction = if sort_desc { "DESC" } else { "ASC" };
        sql.push_str(&format!(" ORDER BY {quoted} {direction}"));
    }
    let limit = limit.max(1);
    sql.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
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
                "SELECT c.column_name AS name, c.data_type AS type, c.is_nullable AS nullable, \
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
        if !filter.on || filter.column.trim().is_empty() {
            continue;
        }
        let column = quote_ident(engine, filter.column.trim()).ok()?;
        let piece = match filter.op {
            FilterOp::Eq => format!("{column} = {}", sql_value(&filter.value)),
            FilterOp::Ne => format!("{column} <> {}", sql_value(&filter.value)),
            FilterOp::Lt => format!("{column} < {}", sql_value(&filter.value)),
            FilterOp::Gt => format!("{column} > {}", sql_value(&filter.value)),
            FilterOp::Contains => {
                format!(
                    "{column} LIKE {}",
                    sql_literal(&format!("%{}%", filter.value))
                )
            }
            FilterOp::IsNull => format!("{column} IS NULL"),
            FilterOp::IsNotNull => format!("{column} IS NOT NULL"),
        };
        parts.push(piece);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" AND "))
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
