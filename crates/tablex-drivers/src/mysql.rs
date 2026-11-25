use std::time::Duration;

use async_trait::async_trait;
use sqlx::mysql::{MySqlConnectOptions, MySqlPool, MySqlPoolOptions, MySqlRow, MySqlSslMode};
use sqlx::{Column, Row, TypeInfo};

use tablex_core::{
    select_page_sql, CellValue, ColumnInfo, ConnectionConfig, DatabaseSession, EngineKind, Error,
    RelationInfo, RelationKind, Result, SchemaInfo, SslMode, StatementOutcome,
};

use crate::decode::{
    self, try_naive_date, try_naive_datetime, try_naive_time, try_text, try_timestamptz_utc,
};
use crate::exec::{self, bind_i64};

pub struct MysqlSession {
    pool: MySqlPool,
    secret: String,
    /// Database applied with `USE` before each ad-hoc statement.
    current_database: std::sync::Mutex<Option<String>>,
}

impl MysqlSession {
    pub async fn connect(config: &ConnectionConfig) -> Result<Self> {
        if config.host.trim().is_empty() {
            return Err(Error::msg("host is required"));
        }
        let mut options = MySqlConnectOptions::new()
            .host(config.host.trim())
            .port(config.port)
            .username(config.username.trim())
            .password(&config.password)
            .ssl_mode(mysql_ssl(config.ssl_mode));
        if !config.database.trim().is_empty() {
            options = options.database(config.database.trim());
        }
        if !config.ssl_ca.trim().is_empty() {
            options = options.ssl_ca(config.ssl_ca.trim());
        }
        if !config.ssl_cert.trim().is_empty() {
            options = options.ssl_client_cert(config.ssl_cert.trim());
        }
        if !config.ssl_key.trim().is_empty() {
            options = options.ssl_client_key(config.ssl_key.trim());
        }
        exec::preflight_tcp(config.host.trim(), config.port).await?;
        let pool = MySqlPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(20))
            .connect_with(options)
            .await
            .map_err(|err| exec::sql_err(err, &config.password))?;
        Ok(Self {
            pool,
            secret: config.password.clone(),
            current_database: std::sync::Mutex::new(None),
        })
    }

    async fn relation_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>> {
        let rows = sqlx::query(
            "SELECT column_name AS name, column_type AS type_name
             FROM information_schema.columns
             WHERE table_schema = ? AND table_name = ?
             ORDER BY ordinal_position",
        )
        .bind(schema)
        .bind(table)
        .fetch_all(&self.pool)
        .await
        .map_err(|err| exec::sql_err(err, &self.secret))?;
        Ok(map_columns(rows))
    }
}

fn mysql_ssl(mode: SslMode) -> MySqlSslMode {
    match mode {
        SslMode::Disable => MySqlSslMode::Disabled,
        SslMode::Prefer => MySqlSslMode::Preferred,
        SslMode::Require => MySqlSslMode::Required,
        SslMode::VerifyCa => MySqlSslMode::VerifyCa,
        SslMode::VerifyFull => MySqlSslMode::VerifyIdentity,
    }
}

fn map_columns(rows: Vec<MySqlRow>) -> Vec<ColumnInfo> {
    rows.into_iter()
        .map(|row| ColumnInfo {
            name: row.try_get("name").unwrap_or_default(),
            type_name: row.try_get("type_name").unwrap_or_default(),
        })
        .collect()
}

fn decode_row(row: &MySqlRow) -> Vec<CellValue> {
    (0..row.columns().len())
        .map(|index| decode_cell(row, index))
        .collect()
}

fn decode_cell(row: &MySqlRow, index: usize) -> CellValue {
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
    // sqlx treats every MySQL integer as bool-compatible, and bool's Display is
    // "true"/"false". Integers have to win, or a bigint `1` is imported as text.
    if let Some(cell) = try_text::<_, i8>(row, index) {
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
    if let Some(cell) = try_text::<_, u32>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, u64>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, f32>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, f64>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, bool>(row, index) {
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
    if let Some(cell) = try_text::<_, serde_json::Value>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, sqlx::types::Decimal>(row, index) {
        return cell;
    }
    if let Some(cell) = decode::try_bytes(row, index) {
        return cell;
    }
    decode::fallback(&type_name)
}

#[async_trait]
impl DatabaseSession for MysqlSession {
    fn engine(&self) -> EngineKind {
        EngineKind::Mysql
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
            "SELECT table_name AS name, table_type AS kind
             FROM information_schema.tables
             WHERE table_schema = ?
             ORDER BY table_name",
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
        let sql = select_page_sql(EngineKind::Mysql, schema, table)?;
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
        let database = self
            .current_database
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()?;
        tablex_core::session_schema_sql(EngineKind::Mysql, &database)
            .ok()
            .flatten()
    }

    async fn execute(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        let database = self
            .current_database
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone();
        if let Some(database) = database.filter(|name| !name.is_empty()) {
            if let Some(prelude) = tablex_core::session_schema_sql(EngineKind::Mysql, &database)? {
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
        exec::check_read_only_single_statement(EngineKind::Mysql, sql)?;
        let database = self
            .current_database
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone();
        let prelude = database
            .filter(|name| !name.is_empty())
            .and_then(|d| tablex_core::session_schema_sql(EngineKind::Mysql, &d).ok().flatten());
        let mut setup: Vec<&str> = Vec::new();
        if let Some(ref p) = prelude {
            setup.push(p.as_str());
        }
        setup.push("SET SESSION TRANSACTION READ ONLY");
        setup.push("START TRANSACTION READ ONLY");
        exec::run_sql_bracketed(
            &self.pool,
            &setup,
            sql,
            &["ROLLBACK", "SET SESSION TRANSACTION READ WRITE"],
            max_rows.max(1),
            &self.secret,
            decode_row,
        )
        .await
    }

    async fn cancel(&self) -> Result<()> {
        let rows = sqlx::query(
            "SELECT id FROM information_schema.processlist
             WHERE id <> CONNECTION_ID() AND command = 'Query'",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|err| exec::sql_err(err, &self.secret))?;
        for row in rows {
            let id: i64 = row.try_get("id").unwrap_or(0);
            if id <= 0 {
                continue;
            }
            let kill = format!("KILL QUERY {id}");
            let _ = sqlx::raw_sql(sqlx::AssertSqlSafe(kill))
                .execute(&self.pool)
                .await;
        }
        Ok(())
    }

    async fn set_default_schema(&self, schema: &str) -> Result<()> {
        let schema = schema.trim();
        if schema.is_empty() {
            return Ok(());
        }
        let Some(prelude) = tablex_core::session_schema_sql(EngineKind::Mysql, schema)? else {
            return Ok(());
        };
        *self
            .current_database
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
