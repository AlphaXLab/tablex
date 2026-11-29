use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions, PgRow, PgSslMode};
use sqlx::{Column, Row, TypeInfo};

use tablex_core::{
    select_page_sql, CellValue, ColumnInfo, ConnectionConfig, DatabaseSession, EngineKind, Error,
    RelationInfo, RelationKind, Result, SchemaInfo, SslMode, StatementOutcome,
};

use crate::decode::{
    self, try_naive_date, try_naive_datetime, try_naive_time, try_text, try_timestamptz_offset,
    try_timestamptz_utc,
};
use crate::exec::{self, bind_i64};

pub struct PostgresSession {
    pool: PgPool,
    secret: String,
    /// Schema applied with `SET search_path` before each ad-hoc statement.
    search_path: std::sync::Mutex<Option<String>>,
}

impl PostgresSession {
    pub async fn connect(config: &ConnectionConfig) -> Result<Self> {
        if config.host.trim().is_empty() {
            return Err(Error::msg("host is required"));
        }
        let database = if config.database.trim().is_empty() {
            "postgres"
        } else {
            config.database.trim()
        };
        let mut options = PgConnectOptions::new()
            .host(config.host.trim())
            .port(config.port)
            .username(config.username.trim())
            .password(&config.password)
            .database(database)
            .ssl_mode(pg_ssl(config.ssl_mode))
            .application_name("tablex");
        if !config.ssl_ca.trim().is_empty() {
            options = options.ssl_root_cert(config.ssl_ca.trim());
        }
        if !config.ssl_cert.trim().is_empty() {
            options = options.ssl_client_cert(config.ssl_cert.trim());
        }
        if !config.ssl_key.trim().is_empty() {
            options = options.ssl_client_key(config.ssl_key.trim());
        }
        exec::preflight_tcp(config.host.trim(), config.port).await?;
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(20))
            .connect_with(options)
            .await
            .map_err(|err| exec::sql_err(err, &config.password))?;
        Ok(Self {
            pool,
            secret: config.password.clone(),
            search_path: std::sync::Mutex::new(None),
        })
    }

    async fn relation_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>> {
        let rows = sqlx::query(
            "SELECT a.attname AS name,
                    pg_catalog.format_type(a.atttypid, a.atttypmod) AS type_name
             FROM pg_attribute a
             JOIN pg_class c ON c.oid = a.attrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1
               AND c.relname = $2
               AND a.attnum > 0
               AND NOT a.attisdropped
             ORDER BY a.attnum",
        )
        .bind(schema)
        .bind(table)
        .fetch_all(&self.pool)
        .await
        .map_err(|err| exec::sql_err(err, &self.secret))?;
        Ok(map_columns(rows))
    }
}

fn pg_ssl(mode: SslMode) -> PgSslMode {
    match mode {
        SslMode::Disable => PgSslMode::Disable,
        SslMode::Prefer => PgSslMode::Prefer,
        SslMode::Require => PgSslMode::Require,
        SslMode::VerifyCa => PgSslMode::VerifyCa,
        SslMode::VerifyFull => PgSslMode::VerifyFull,
    }
}

fn map_columns(rows: Vec<PgRow>) -> Vec<ColumnInfo> {
    rows.into_iter()
        .map(|row| ColumnInfo {
            name: row.try_get("name").unwrap_or_default(),
            type_name: row.try_get("type_name").unwrap_or_default(),
        })
        .collect()
}

fn decode_row(row: &PgRow) -> Vec<CellValue> {
    (0..row.columns().len())
        .map(|index| decode_cell(row, index))
        .collect()
}

fn decode_cell(row: &PgRow, index: usize) -> CellValue {
    if decode::is_null(row, index) {
        return CellValue::Null;
    }
    let type_name = row
        .columns()
        .get(index)
        .map(|column| column.type_info().name().to_string())
        .unwrap_or_default();
    if let Some(cell) = try_text::<_, String>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, bool>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, i16>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, i32>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, i64>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, f32>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, f64>(row, index) {
        return cell;
    }
    if let Some(cell) = try_naive_date(row, index) {
        return cell;
    }
    if let Some(cell) = try_naive_time(row, index) {
        return cell;
    }
    if let Some(cell) = try_naive_datetime(row, index) {
        return cell;
    }
    if let Some(cell) = try_timestamptz_utc(row, index) {
        return cell;
    }
    if let Some(cell) = try_timestamptz_offset(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, uuid::Uuid>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, serde_json::Value>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, sqlx::types::Decimal>(row, index) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<String>(row, index, true) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<i32>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<i64>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<i16>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<f64>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<f32>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<bool>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<uuid::Uuid>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<sqlx::types::Decimal>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<chrono::NaiveDate>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<chrono::NaiveTime>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<chrono::NaiveDateTime>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<chrono::DateTime<chrono::Utc>>(row, index, false) {
        return cell;
    }
    if let Some(cell) = try_pg_array::<serde_json::Value>(row, index, true) {
        return cell;
    }
    if let Some(cell) = decode::try_bytes(row, index) {
        return cell;
    }
    // Only use `as_str()` on text-protocol results (`raw_sql`). On binary-protocol
    // results (`fetch_table`), raw wire bytes contain binary headers/NULs and must
    // never be interpreted as UTF-8 text.
    if let Ok(raw) = row.try_get_raw(index) {
        if raw.format() == sqlx::postgres::PgValueFormat::Text {
            if let Ok(text) = raw.as_str() {
                return CellValue::Text(text.to_string());
            }
        }
    }
    decode::fallback(&type_name)
}

fn try_pg_array<'a, T>(row: &'a PgRow, index: usize, quote_text: bool) -> Option<CellValue>
where
    Vec<Option<T>>: sqlx::Decode<'a, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
    T: ToString,
{
    let items = row.try_get::<Vec<Option<T>>, _>(index).ok()?;
    let mut out = String::from("{");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match item {
            None => out.push_str("NULL"),
            Some(val) => {
                let s = val.to_string();
                if quote_text && pg_array_elem_needs_quotes(&s) {
                    out.push('"');
                    for ch in s.chars() {
                        if ch == '"' || ch == '\\' {
                            out.push('\\');
                        }
                        out.push(ch);
                    }
                    out.push('"');
                } else {
                    out.push_str(&s);
                }
            }
        }
    }
    out.push('}');
    Some(CellValue::Text(out))
}

fn pg_array_elem_needs_quotes(s: &str) -> bool {
    s.is_empty()
        || s.eq_ignore_ascii_case("null")
        || s.chars()
            .any(|c| c == ',' || c == '"' || c == '\\' || c == '{' || c == '}' || c.is_whitespace())
}

#[async_trait]
impl DatabaseSession for PostgresSession {
    fn engine(&self) -> EngineKind {
        EngineKind::Postgres
    }

    async fn list_databases(&self) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT datname AS name
             FROM pg_database
             WHERE NOT datistemplate AND datallowconn
             ORDER BY datname",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|err| exec::sql_err(err, &self.secret))?;
        Ok(rows
            .into_iter()
            .filter_map(|row| row.try_get::<String, _>("name").ok())
            .filter(|name| !name.is_empty())
            .collect())
    }

    async fn list_schemas(&self) -> Result<Vec<SchemaInfo>> {
        let rows = sqlx::query(
            "SELECT schema_name AS name
             FROM information_schema.schemata
             ORDER BY schema_name",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|err| exec::sql_err(err, &self.secret))?;
        Ok(rows
            .into_iter()
            .map(|row| SchemaInfo {
                name: row.try_get("name").unwrap_or_default(),
            })
            .collect())
    }

    async fn list_relations(&self, schema: &str) -> Result<Vec<RelationInfo>> {
        let rows = sqlx::query(
            "SELECT c.relname AS name,
                    CASE c.relkind
                        WHEN 'v' THEN 'view'
                        WHEN 'm' THEN 'view'
                        ELSE 'table'
                    END AS kind
             FROM pg_class c
             JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1
               AND c.relkind IN ('r', 'p', 'v', 'm', 'f')
             ORDER BY c.relname",
        )
        .bind(schema)
        .fetch_all(&self.pool)
        .await
        .map_err(|err| exec::sql_err(err, &self.secret))?;
        Ok(rows
            .into_iter()
            .map(|row| RelationInfo {
                name: row.try_get("name").unwrap_or_default(),
                kind: RelationKind::parse(
                    row.try_get::<String, _>("kind").as_deref().unwrap_or(""),
                ),
            })
            .collect())
    }

    async fn fetch_table(
        &self,
        schema: &str,
        table: &str,
        limit: u64,
        offset: u64,
    ) -> Result<StatementOutcome> {
        let sql = select_page_sql(EngineKind::Postgres, schema, table)?;
        let mut outcome = exec::run_page(
            &self.pool,
            &sql,
            bind_i64(limit.saturating_add(1)),
            bind_i64(offset),
            limit,
            &self.secret,
            decode_row,
        )
        .await?;
        exec::fill_columns(&mut outcome, self.relation_columns(schema, table).await);
        Ok(outcome)
    }

    fn connection_prelude(&self) -> Option<String> {
        let schema = self
            .search_path
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()?;
        tablex_core::session_schema_sql(EngineKind::Postgres, &schema)
            .ok()
            .flatten()
    }

    async fn execute(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        let schema = self
            .search_path
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone();
        if let Some(schema) = schema.filter(|name| !name.is_empty()) {
            if let Some(prelude) = tablex_core::session_schema_sql(EngineKind::Postgres, &schema)? {
                return exec::run_sql_with_prelude(
                    &self.pool,
                    &prelude,
                    sql,
                    max_rows.max(1),
                    &self.secret,
                    decode_row,
                )
                .await;
            }
        }
        exec::run_sql(&self.pool, sql, max_rows.max(1), &self.secret, decode_row).await
    }

    async fn execute_read_only(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        exec::check_read_only_single_statement(EngineKind::Postgres, sql)?;
        let schema = self
            .search_path
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone();
        let prelude = schema
            .filter(|name| !name.is_empty())
            .and_then(|s| tablex_core::session_schema_sql(EngineKind::Postgres, &s).ok().flatten());
        let mut setup: Vec<&str> = Vec::new();
        if let Some(ref p) = prelude {
            setup.push(p.as_str());
        }
        setup.push("SET default_transaction_read_only = on");
        setup.push("BEGIN READ ONLY");
        exec::run_sql_bracketed(
            &self.pool,
            &setup,
            sql,
            &["ROLLBACK", "RESET default_transaction_read_only"],
            max_rows.max(1),
            &self.secret,
            decode_row,
        )
        .await
    }

    async fn cancel(&self) -> Result<()> {
        let _rows = sqlx::query(
            "SELECT pg_cancel_backend(pid) FROM pg_stat_activity
             WHERE application_name = 'tablex'
               AND state = 'active'
               AND pid <> pg_backend_pid()",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|err| exec::sql_err(err, &self.secret))?;
        Ok(())
    }

    async fn set_default_schema(&self, schema: &str) -> Result<()> {
        let schema = schema.trim();
        if schema.is_empty() {
            return Ok(());
        }
        let Some(prelude) = tablex_core::session_schema_sql(EngineKind::Postgres, schema)? else {
            return Ok(());
        };
        *self
            .search_path
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = Some(schema.to_string());
        sqlx::raw_sql(sqlx::AssertSqlSafe(prelude))
            .execute(&self.pool)
            .await
            .map_err(|err| exec::sql_err(err, &self.secret))?;
        Ok(())
    }

    async fn list_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>> {
        self.relation_columns(schema, table).await
    }

    async fn begin(&self) -> Result<Box<dyn tablex_core::ImportTxn>> {
        exec::begin_sqlx(&self.pool, &self.secret, decode_row).await
    }

    async fn query_batches(
        &self,
        sql: &str,
        batch_rows: u64,
    ) -> Result<Box<dyn tablex_core::BatchCursor>> {
        Ok(exec::spawn_stream(
            self.pool.clone(),
            sql.to_string(),
            batch_rows.max(1) as usize,
            self.secret.clone(),
            decode_row,
        ))
    }
}
