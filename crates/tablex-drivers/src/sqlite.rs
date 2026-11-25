use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteRow,
};
use sqlx::{Column, Row, TypeInfo};

use tablex_core::{
    quote_ident, select_page_sql, CellValue, ColumnInfo, ConnectionConfig, DatabaseSession,
    EngineKind, Error, RelationInfo, RelationKind, Result, SchemaInfo, StatementOutcome,
};

use crate::decode::{self, try_text};
use crate::exec::{self, bind_i64};

pub struct SqliteSession {
    pool: SqlitePool,
    /// Bumped by [`DatabaseSession::cancel`]. The progress handler interrupts
    /// when the generation it captured no longer matches.
    cancel_gen: Arc<AtomicU64>,
}

/// Create a self-contained SQLite backup via `VACUUM INTO`, capturing all committed
/// WAL frames without requiring a manual checkpoint or risking a torn file copy.
pub async fn backup_sqlite(from: &std::path::Path, to: &std::path::Path) -> Result<u64> {
    if !from.exists() {
        return Err(Error::msg(format!(
            "SQLite file not found: {}",
            from.display()
        )));
    }
    if let Some(parent) = to.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if to.exists() {
        std::fs::remove_file(to)?;
    }
    let options = SqliteConnectOptions::new()
        .filename(from)
        .create_if_missing(false)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options)
        .await
        .map_err(|err| exec::sql_err(err, ""))?;
    let escaped = to.to_string_lossy().replace('\'', "''");
    let sql = format!("VACUUM INTO '{escaped}'");
    let res = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&pool)
        .await
        .map_err(|err| exec::sql_err(err, ""));
    pool.close().await;
    res?;
    Ok(std::fs::metadata(to)?.len())
}

impl SqliteSession {
    pub async fn connect(config: &ConnectionConfig) -> Result<Self> {
        let path = config.file_path.trim();
        if path.is_empty() {
            return Err(Error::msg("SQLite file path is required"));
        }
        let file = PathBuf::from(path);
        if !config.create_if_missing && !file.exists() {
            return Err(Error::msg(format!(
                "SQLite file not found: {}",
                file.display()
            )));
        }
        if config.create_if_missing {
            if let Some(parent) = file.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
        }
        let options = SqliteConnectOptions::new()
            .filename(&file)
            .create_if_missing(config.create_if_missing)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(20))
            .connect_with(options)
            .await
            .map_err(|err| exec::sql_err(err, ""))?;
        Ok(Self {
            pool,
            cancel_gen: Arc::new(AtomicU64::new(0)),
        })
    }

    async fn relation_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>> {
        let sql = if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
            "SELECT name, type AS type_name FROM pragma_table_info($1) ORDER BY cid".to_string()
        } else {
            format!(
                "SELECT name, type AS type_name FROM {}.pragma_table_info($1) ORDER BY cid",
                quote_ident(EngineKind::Sqlite, schema)?
            )
        };
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(table)
            .fetch_all(&self.pool)
            .await
            .map_err(|err| exec::sql_err(err, ""))?;
        Ok(map_columns(rows))
    }
}

fn map_columns(rows: Vec<SqliteRow>) -> Vec<ColumnInfo> {
    rows.into_iter()
        .map(|row| ColumnInfo {
            name: row.try_get("name").unwrap_or_default(),
            type_name: row.try_get("type_name").unwrap_or_default(),
        })
        .collect()
}

fn decode_row(row: &SqliteRow) -> Vec<CellValue> {
    (0..row.columns().len())
        .map(|index| decode_cell(row, index))
        .collect()
}

fn decode_cell(row: &SqliteRow, index: usize) -> CellValue {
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
    if let Some(cell) = try_text::<_, i64>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, i32>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, f64>(row, index) {
        return cell;
    }
    if let Some(cell) = try_text::<_, bool>(row, index) {
        return cell;
    }
    if let Some(cell) = decode::try_bytes(row, index) {
        return cell;
    }
    decode::fallback(&type_name)
}

#[async_trait]
impl DatabaseSession for SqliteSession {
    fn engine(&self) -> EngineKind {
        EngineKind::Sqlite
    }

    async fn list_schemas(&self) -> Result<Vec<SchemaInfo>> {
        let rows = sqlx::query("PRAGMA database_list")
            .fetch_all(&self.pool)
            .await
            .map_err(|err| exec::sql_err(err, ""))?;
        let mut schemas = Vec::new();
        for row in rows {
            let name: String = row.try_get("name").unwrap_or_default();
            if !name.is_empty() {
                schemas.push(SchemaInfo { name });
            }
        }
        if schemas.is_empty() {
            schemas.push(SchemaInfo {
                name: "main".to_string(),
            });
        }
        Ok(schemas)
    }

    async fn list_relations(&self, schema: &str) -> Result<Vec<RelationInfo>> {
        let master = if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
            "sqlite_master".to_string()
        } else {
            format!("{}.sqlite_master", quote_ident(EngineKind::Sqlite, schema)?)
        };
        let sql = format!(
            "SELECT name, type AS kind FROM {master}
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'
             ORDER BY name"
        );
        let rows = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .fetch_all(&self.pool)
            .await
            .map_err(|err| exec::sql_err(err, ""))?;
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
        let sql = select_page_sql(EngineKind::Sqlite, schema, table)?;
        let mut outcome = exec::run_page(
            &self.pool,
            &sql,
            bind_i64(limit.saturating_add(1)),
            bind_i64(offset),
            limit,
            "",
            decode_row,
        )
        .await?;
        exec::fill_columns(&mut outcome, self.relation_columns(schema, table).await);
        Ok(outcome)
    }

    async fn execute(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        let generation = self.cancel_gen.load(Ordering::SeqCst);
        let flag = Arc::clone(&self.cancel_gen);
        let mut conn = self
            .pool
            .acquire()
            .await
            .map_err(|err| exec::sql_err(err, ""))?;
        {
            // The handler stays registered after the lock is released. Returning
            // false interrupts the statement on the worker thread.
            let mut handle = conn
                .lock_handle()
                .await
                .map_err(|err| exec::sql_err(err, ""))?;
            handle.set_progress_handler(100, move || flag.load(Ordering::Relaxed) == generation);
        }
        exec::run_sql_on(&mut *conn, sql, max_rows.max(1), "", decode_row).await
    }

    async fn execute_read_only(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        exec::check_read_only_single_statement(EngineKind::Sqlite, sql)?;
        let mut conn = self.pool.acquire().await.map_err(|err| exec::sql_err(err, ""))?;
        let generation = self.cancel_gen.load(Ordering::SeqCst);
        let flag = Arc::clone(&self.cancel_gen);
        {
            let mut handle = conn
                .lock_handle()
                .await
                .map_err(|err| exec::sql_err(err, ""))?;
            handle.set_progress_handler(100, move || flag.load(Ordering::Relaxed) == generation);
        }
        sqlx::raw_sql("PRAGMA query_only = ON")
            .execute(&mut *conn)
            .await
            .map_err(|err| exec::sql_err(err, ""))?;
        let result = exec::run_sql_on(&mut *conn, sql, max_rows.max(1), "", decode_row).await;
        if sqlx::raw_sql("PRAGMA query_only = OFF")
            .execute(&mut *conn)
            .await
            .is_err()
        {
            let _ = conn.close().await;
        }
        result
    }

    async fn cancel(&self) -> Result<()> {
        self.cancel_gen.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn list_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>> {
        self.relation_columns(schema, table).await
    }

    async fn begin(&self) -> Result<Box<dyn tablex_core::ImportTxn>> {
        exec::begin_sqlx(&self.pool, "", decode_row).await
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
            String::new(),
            decode_row,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tablex_core::CellValue;

    #[tokio::test]
    async fn sqlite_browses_tables_and_runs_sql() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shop.db");
        let mut config = ConnectionConfig::sqlite("shop", path.display().to_string());
        config.create_if_missing = true;
        let session = SqliteSession::connect(&config).await.unwrap();

        session
            .execute(
                "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT);
                 INSERT INTO customers (name) VALUES ('Ada'), ('Grace');
                 CREATE VIEW customer_names AS SELECT name FROM customers;",
                10,
            )
            .await
            .unwrap();

        let schemas = session.list_schemas().await.unwrap();
        assert!(schemas.iter().any(|schema| schema.name == "main"));

        let relations = session.list_relations("main").await.unwrap();
        assert!(relations.iter().any(|relation| {
            relation.name == "customers" && relation.kind == RelationKind::Table
        }));
        assert!(relations.iter().any(
            |relation| relation.name == "customer_names" && relation.kind == RelationKind::View
        ));

        let page = session
            .fetch_table("main", "customers", 1, 0)
            .await
            .unwrap();
        let set = page.result.expect("rows");
        assert_eq!(set.rows.len(), 1);
        assert!(set.truncated);
        assert!(set.columns.iter().any(|column| column.name == "name"));

        let all = session
            .execute("SELECT name FROM customers ORDER BY name", 10)
            .await
            .unwrap();
        let set = all.result.unwrap();
        let names: Vec<&str> = set.rows.iter().map(|row| row[0].display()).collect();
        assert_eq!(names, ["Ada", "Grace"]);

        let missing = session.execute("SELECT * FROM missing_table", 10).await;
        assert!(missing.is_err());

        let injected = session
            .fetch_table("main", "customers; DROP TABLE customers", 10, 0)
            .await;
        assert!(injected.is_err());
        let still = session
            .execute("SELECT COUNT(*) FROM customers", 5)
            .await
            .unwrap();
        assert_eq!(
            still.result.unwrap().rows[0][0],
            CellValue::Text("2".into())
        );
    }

    #[tokio::test]
    async fn sqlite_boolean_column_keeps_declared_type_and_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flags.db");
        let mut config = ConnectionConfig::sqlite("flags", path.display().to_string());
        config.create_if_missing = true;
        let session = SqliteSession::connect(&config).await.unwrap();
        session
            .execute(
                "CREATE TABLE flags (
                    id INTEGER PRIMARY KEY,
                    is_active BOOLEAN DEFAULT 1,
                    enabled BOOL,
                    qty TINYINT
                 );
                 INSERT INTO flags (id, is_active, enabled, qty) VALUES
                    (1, 1, 0, 3),
                    (2, 0, 1, 4),
                    (3, NULL, NULL, NULL);",
                10,
            )
            .await
            .unwrap();
        let page = session.fetch_table("main", "flags", 10, 0).await.unwrap();
        let set = page.result.expect("rows");
        let ty = |name: &str| {
            set.columns
                .iter()
                .find(|column| column.name == name)
                .map(|column| column.type_name.clone())
                .unwrap_or_default()
        };
        assert!(
            ty("is_active").eq_ignore_ascii_case("boolean"),
            "is_active type {}",
            ty("is_active")
        );
        // sqlx reports a declared BOOL column as BOOLEAN. Both spellings are
        // bool affinity; the catalog row below still stores the declared BOOL.
        assert!(
            ty("enabled").eq_ignore_ascii_case("boolean")
                || ty("enabled").eq_ignore_ascii_case("bool"),
            "enabled type {}",
            ty("enabled")
        );
        assert!(
            !ty("qty").to_ascii_lowercase().contains("bool"),
            "qty should stay an integer, got {}",
            ty("qty")
        );
        let info = session
            .execute(
                "SELECT name, type FROM pragma_table_info('flags') ORDER BY cid",
                10,
            )
            .await
            .unwrap();
        let pragma = info.result.expect("pragma");
        let declared = |name: &str| {
            pragma
                .rows
                .iter()
                .find_map(|row| {
                    let CellValue::Text(column) = &row[0] else {
                        return None;
                    };
                    if column != name {
                        return None;
                    }
                    Some(match &row[1] {
                        CellValue::Text(text) => text.clone(),
                        CellValue::Null => String::new(),
                    })
                })
                .unwrap_or_default()
        };
        assert!(
            declared("is_active").eq_ignore_ascii_case("boolean"),
            "declared is_active {}",
            declared("is_active")
        );
        assert!(
            declared("enabled").eq_ignore_ascii_case("bool"),
            "declared enabled {}",
            declared("enabled")
        );
        let active = set
            .columns
            .iter()
            .position(|column| column.name == "is_active")
            .unwrap();
        let values: Vec<String> = set
            .rows
            .iter()
            .map(|row| match &row[active] {
                CellValue::Null => "NULL".into(),
                CellValue::Text(text) => text.clone(),
            })
            .collect();
        assert_eq!(values, ["1", "0", "NULL"]);
    }

    #[tokio::test]
    async fn sqlite_cancel_interrupts_a_long_query() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cancel.db");
        let mut config = ConnectionConfig::sqlite("cancel", path.display().to_string());
        config.create_if_missing = true;
        let session = std::sync::Arc::new(SqliteSession::connect(&config).await.unwrap());
        let running = std::sync::Arc::clone(&session);
        let handle = tokio::spawn(async move {
            running
                .execute(
                    "WITH RECURSIVE c(x) AS (
                        SELECT 1
                        UNION ALL
                        SELECT x + 1 FROM c WHERE x < 5000000
                     )
                     SELECT max(x) FROM c",
                    10,
                )
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        session.cancel().await.unwrap();
        let err = handle.await.unwrap().expect_err("cancel should interrupt");
        let text = err.to_string().to_ascii_lowercase();
        assert!(
            text.contains("interrupt"),
            "expected an interrupt error, got {err}"
        );
    }

    #[tokio::test]
    async fn sqlite_execute_read_only_blocks_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ro.db");
        let mut config = ConnectionConfig::sqlite("ro", path.display().to_string());
        config.create_if_missing = true;
        let session = SqliteSession::connect(&config).await.unwrap();
        session
            .execute("CREATE TABLE t (id INTEGER PRIMARY KEY)", 1)
            .await
            .unwrap();
        session.execute("INSERT INTO t VALUES (1)", 1).await.unwrap();

        let err = session
            .execute_read_only("DELETE FROM t WHERE id = 1", 1)
            .await
            .expect_err("read-only must reject DELETE");
        let err_lower = err.to_string().to_ascii_lowercase();
        assert!(
            err_lower.contains("readonly") || err_lower.contains("read-only"),
            "expected readonly error, got {err}"
        );

        // Verify through `crate::connect` (OpenSession wrapper) so V3-1 cannot regress.
        let wrapped = crate::connect(&config).await.unwrap();
        let wrapped_err = wrapped
            .execute_read_only("WITH x AS (SELECT 1) DELETE FROM t WHERE id = 1", 1)
            .await
            .expect_err("OpenSession must forward execute_read_only to SQLite PRAGMA query_only");
        assert!(
            wrapped_err.to_string().to_ascii_lowercase().contains("readonly"),
            "expected SQLite readonly error via OpenSession, got {wrapped_err}"
        );

        // V3-9 defence-in-depth: multi-statement and PRAGMA query_only=OFF escapes must be rejected at driver level.
        assert!(wrapped
            .execute_read_only("PRAGMA query_only=OFF; DELETE FROM t WHERE id = 1", 1)
            .await
            .is_err());
        assert!(wrapped
            .execute_read_only("PRAGMA query_only = OFF", 1)
            .await
            .is_err());
        assert!(wrapped
            .execute_read_only("COMMIT; BEGIN; DELETE FROM t", 1)
            .await
            .is_err());
        // V5-4: ATTACH must be blocked in read-only mode.
        assert!(wrapped
            .execute_read_only(&format!("ATTACH DATABASE '{}' AS x", path.display()), 1)
            .await
            .is_err());
        // V5-2: bare `PRAGMA query_only` read is allowed, while mutating forms are rejected.
        assert!(wrapped.execute_read_only("PRAGMA query_only", 10).await.is_ok());
        assert!(wrapped.execute_read_only("PRAGMA query_only(0)", 1).await.is_err());
        assert!(wrapped.execute_read_only("PRAGMA user_version(7)", 1).await.is_err());

        // Reads still succeed and subsequent normal writes still work after query_only resets.
        let count = session
            .execute_read_only("SELECT COUNT(*) FROM t", 10)
            .await
            .unwrap();
        assert_eq!(
            count.result.unwrap().rows,
            vec![vec![CellValue::Text("1".into())]]
        );
        session.execute("INSERT INTO t VALUES (2)", 1).await.unwrap();
    }

    #[tokio::test]
    async fn sqlite_backup_captures_uncheckpointed_wal_rows() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("live.db");
        let dst = dir.path().join("backup.db");
        let mut config = ConnectionConfig::sqlite("live", src.display().to_string());
        config.create_if_missing = true;
        let session = SqliteSession::connect(&config).await.unwrap();
        session
            .execute("CREATE TABLE products (id INTEGER PRIMARY KEY, name TEXT)", 1)
            .await
            .unwrap();
        for i in 1..=5 {
            session
                .execute(&format!("INSERT INTO products VALUES ({i}, 'p{i}')"), 1)
                .await
                .unwrap();
        }
        // Keep `session` open so WAL is NOT checkpointed, then run backup_sqlite.
        let bytes = backup_sqlite(&src, &dst).await.unwrap();
        assert!(bytes > 0);

        let mut backup_cfg = ConnectionConfig::sqlite("bak", dst.display().to_string());
        backup_cfg.create_if_missing = false;
        let bak_session = SqliteSession::connect(&backup_cfg).await.unwrap();
        let count = bak_session
            .execute("SELECT COUNT(*) FROM products", 10)
            .await
            .unwrap();
        assert_eq!(
            count.result.unwrap().rows,
            vec![vec![CellValue::Text("5".into())]]
        );
    }
}
