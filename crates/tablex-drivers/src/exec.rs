use async_trait::async_trait;
use futures_util::TryStreamExt;
use sqlx::pool::Pool;
use sqlx::{Encode, Executor, IntoArguments, Type};
use tokio::sync::mpsc;

use tablex_core::{
    BatchCursor, CellValue, ColumnInfo, EngineKind, Error, ImportTxn, Result, ResultBatch,
    ResultSet, StatementOutcome,
};

use crate::decode;

/// sqlx 0.9 exposes `rows_affected` as an inherent method on each driver's
/// query result, not as a shared trait. This is the small adapter the generic
/// executor needs.
pub trait RowsAffected {
    fn affected_rows(&self) -> u64;
}

impl RowsAffected for sqlx::postgres::PgQueryResult {
    fn affected_rows(&self) -> u64 {
        self.rows_affected()
    }
}

impl RowsAffected for sqlx::mysql::MySqlQueryResult {
    fn affected_rows(&self) -> u64 {
        self.rows_affected()
    }
}

impl RowsAffected for sqlx::sqlite::SqliteQueryResult {
    fn affected_rows(&self) -> u64 {
        self.rows_affected()
    }
}

pub async fn run_sql<DB, F>(
    pool: &Pool<DB>,
    sql: &str,
    max_rows: u64,
    secret: &str,
    decode_row: F,
) -> Result<StatementOutcome>
where
    DB: sqlx::Database,
    for<'c> &'c Pool<DB>: Executor<'c, Database = DB>,
    DB::QueryResult: RowsAffected,
    F: Fn(&DB::Row) -> Vec<CellValue>,
{
    run_sql_on(pool, sql, max_rows, secret, decode_row).await
}

pub async fn run_sql_on<'e, DB, E, F>(
    executor: E,
    sql: &str,
    max_rows: u64,
    secret: &str,
    decode_row: F,
) -> Result<StatementOutcome>
where
    DB: sqlx::Database,
    E: Executor<'e, Database = DB>,
    DB::QueryResult: RowsAffected,
    F: Fn(&DB::Row) -> Vec<CellValue>,
{
    let mut stream = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned())).fetch_many(executor);
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    let mut affected = 0u64;
    let mut truncated = false;
    let mut in_rows = false;

    loop {
        let item = match stream.try_next().await {
            Ok(item) => item,
            Err(err) => return Err(sql_err(err, secret)),
        };
        let Some(item) = item else {
            break;
        };
        match item {
            sqlx::Either::Left(done) => {
                affected = affected.saturating_add(done.affected_rows());
                in_rows = false;
            }
            sqlx::Either::Right(row) => {
                if !in_rows {
                    columns = decode::columns_of(&row);
                    rows.clear();
                    truncated = false;
                    in_rows = true;
                }
                if rows.len() as u64 >= max_rows {
                    truncated = true;
                    break;
                }
                rows.push(decode_row(&row));
            }
        }
    }

    let produces_rows = returns_rows(sql);
    let result = if produces_rows || !rows.is_empty() || !columns.is_empty() {
        Some(ResultSet {
            columns,
            rows,
            truncated,
        })
    } else {
        None
    };
    Ok(StatementOutcome::from_parts(result, affected))
}

/// Run `prelude` and then `sql` on one pooled connection.
///
/// `SET search_path` and `USE` only stick to the connection that executed
/// them, so the follow-up statement has to share that checkout.
pub async fn run_sql_with_prelude<DB, F>(
    pool: &Pool<DB>,
    prelude: &str,
    sql: &str,
    max_rows: u64,
    secret: &str,
    decode_row: F,
) -> Result<StatementOutcome>
where
    DB: sqlx::Database,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::QueryResult: RowsAffected,
    F: Fn(&DB::Row) -> Vec<CellValue>,
{
    let mut conn = pool.acquire().await.map_err(|err| sql_err(err, secret))?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(prelude.to_owned()))
        .execute(&mut *conn)
        .await
        .map_err(|err| sql_err(err, secret))?;
    run_sql_on(&mut *conn, sql, max_rows, secret, decode_row).await
}

/// Defence-in-depth guard for driver-level `execute_read_only`: rejects
/// multi-statement batches (e.g. `COMMIT; BEGIN READ WRITE; DELETE ...`) and
/// session/transaction-control statements that could escape a read-only bracket.
/// Strip SQL comments and string literals from `sql` (preserving code outside them),
/// and return whether any MySQL executable comment (`/*! ... */`) outside quotes
/// contains a write/control keyword or follows a semicolon.
fn strip_comments_and_strings(engine: EngineKind, sql: &str) -> (String, bool) {
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    let mut out = String::with_capacity(sql.len());
    let mut seen_semicolon = false;
    let mut bad_mysql_exec_comment = false;

    while i < chars.len() {
        let ch = chars[i];
        // Single-quoted literal
        if ch == '\'' {
            i += 1;
            while i < chars.len() {
                if engine == EngineKind::Mysql && chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(' ');
            continue;
        }
        // Double-quoted or backtick identifier
        if ch == '"' || ch == '`' {
            let quote = ch;
            i += 1;
            while i < chars.len() {
                if chars[i] == quote {
                    if chars.get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(' ');
            continue;
        }
        // Line comment: -- or MySQL #
        if (ch == '-' && chars.get(i + 1) == Some(&'-'))
            || (engine == EngineKind::Mysql && ch == '#')
        {
            i += if ch == '#' { 1 } else { 2 };
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            out.push(' ');
            continue;
        }
        // Block comment: /* ... */ (and MySQL /*! ... */)
        if ch == '/' && chars.get(i + 1) == Some(&'*') {
            if engine == EngineKind::Mysql && chars.get(i + 2) == Some(&'!') {
                // Collect body inside /*!digits ... */
                i += 3;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                let mut body = String::new();
                while i < chars.len() {
                    if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                        i += 2;
                        break;
                    }
                    body.push(chars[i]);
                    i += 1;
                }
                let body_head = body
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .find(|w| !w.is_empty())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let is_safe_mysql_hint = matches!(
                    body_head.as_str(),
                    "sql_no_cache"
                        | "sql_cache"
                        | "straight_join"
                        | "high_priority"
                        | "low_priority"
                        | "sql_small_result"
                        | "sql_big_result"
                        | "sql_buffer_result"
                        | "sql_calc_found_rows"
                );
                if body.contains(';')
                    || is_denied_read_only_head(&body_head)
                    || (seen_semicolon && !is_safe_mysql_hint)
                {
                    bad_mysql_exec_comment = true;
                }
                out.push(' ');
                continue;
            }
            i += 2;
            let mut depth = 1;
            while i < chars.len() && depth > 0 {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        if ch == ';' {
            seen_semicolon = true;
        }
        out.push(ch);
        i += 1;
    }

    (out, bad_mysql_exec_comment)
}

fn is_denied_read_only_head(head: &str) -> bool {
    matches!(
        head,
        "commit"
            | "rollback"
            | "begin"
            | "start"
            | "end"
            | "set"
            | "reset"
            | "attach"
            | "detach"
            | "do"
            | "call"
            | "copy"
            | "discard"
            | "vacuum"
            | "analyze"
            | "cluster"
            | "lock"
            | "refresh"
            | "xa"
            | "insert"
            | "update"
            | "delete"
            | "drop"
            | "alter"
            | "create"
            | "truncate"
            | "replace"
            | "grant"
            | "revoke"
            | "merge"
            | "reindex"
            | "exec"
            | "execute"
    )
}

pub fn check_read_only_single_statement(engine: EngineKind, sql: &str) -> Result<()> {
    let (code_only, bad_mysql_exec_comment) = strip_comments_and_strings(engine, sql);
    if bad_mysql_exec_comment {
        return Err(Error::msg(
            "Read-only mode blocks write or multi-statement MySQL executable comments.",
        ));
    }
    let parts = tablex_core::split_statements_for(sql, engine);
    if parts.len() > 1 {
        return Err(Error::msg(
            "Read-only mode only allows one statement at a time.",
        ));
    }
    let mut words = code_only
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty());
    let head = words.next().unwrap_or("").to_ascii_lowercase();
    if is_denied_read_only_head(&head) {
        return Err(Error::msg(
            "Read-only mode blocks write, transaction, and session control statements.",
        ));
    }
    if engine == EngineKind::Sqlite && head == "pragma" {
        if code_only.contains('=') {
            return Err(Error::msg(
                "Read-only mode blocks modifying SQLite PRAGMA settings.",
            ));
        }
        if code_only.contains('(') {
            let pragma_name = words.next().unwrap_or("").to_ascii_lowercase();
            let safe_call = matches!(
                pragma_name.as_str(),
                "table_info"
                    | "table_xinfo"
                    | "index_list"
                    | "index_info"
                    | "index_xinfo"
                    | "foreign_key_list"
                    | "foreign_key_check"
                    | "integrity_check"
                    | "quick_check"
            );
            if !safe_call {
                return Err(Error::msg(
                    "Read-only mode blocks modifying SQLite PRAGMA settings.",
                ));
            }
        }
    }
    Ok(())
}

/// Fast TCP reachability check before handing off to a connection pool, so a
/// closed port reports `Connection refused` immediately instead of retrying
/// until `acquire_timeout` (20 s).
pub async fn preflight_tcp(host: &str, port: u16) -> Result<()> {
    let host = host.trim();
    if host.is_empty() || host.starts_with('/') {
        return Ok(());
    }
    match tokio::time::timeout(
        std::time::Duration::from_secs(4),
        tokio::net::TcpStream::connect((host, port)),
    )
    .await
    {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(err)) => Err(Error::msg(format!(
            "Could not connect to {host}:{port}: {err}"
        ))),
        Err(_) => Err(Error::msg(format!(
            "Connection timed out to {host}:{port}"
        ))),
    }
}

/// Run `setup` statements, then `sql`, then `cleanup` statements on one pooled connection.
/// If any cleanup statement fails, the connection is closed rather than returned dirty.
pub async fn run_sql_bracketed<DB, F>(
    pool: &Pool<DB>,
    setup: &[&str],
    sql: &str,
    cleanup: &[&str],
    max_rows: u64,
    secret: &str,
    decode_row: F,
) -> Result<StatementOutcome>
where
    DB: sqlx::Database,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::QueryResult: RowsAffected,
    F: Fn(&DB::Row) -> Vec<CellValue>,
{
    let mut conn = pool.acquire().await.map_err(|err| sql_err(err, secret))?;
    for stmt in setup {
        if let Err(err) = sqlx::raw_sql(sqlx::AssertSqlSafe((*stmt).to_owned()))
            .execute(&mut *conn)
            .await
        {
            for clean in cleanup {
                let _ = sqlx::raw_sql(sqlx::AssertSqlSafe((*clean).to_owned()))
                    .execute(&mut *conn)
                    .await;
            }
            return Err(sql_err(err, secret));
        }
    }
    let result = run_sql_on(&mut *conn, sql, max_rows, secret, decode_row).await;
    let mut cleanup_failed = false;
    for clean in cleanup {
        if sqlx::raw_sql(sqlx::AssertSqlSafe((*clean).to_owned()))
            .execute(&mut *conn)
            .await
            .is_err()
        {
            cleanup_failed = true;
        }
    }
    if cleanup_failed {
        let _ = conn.close().await;
    }
    result
}

pub async fn run_page<DB, F>(
    pool: &Pool<DB>,
    sql: &str,
    fetch_limit: i64,
    offset: i64,
    keep_rows: u64,
    secret: &str,
    decode_row: F,
) -> Result<StatementOutcome>
where
    DB: sqlx::Database,
    for<'c> &'c Pool<DB>: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB>,
    F: Fn(&DB::Row) -> Vec<tablex_core::CellValue>,
{
    let fetched = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(fetch_limit)
        .bind(offset)
        .fetch_all(pool)
        .await
        .map_err(|err| sql_err(err, secret))?;

    let mut truncated = false;
    let mut rows = Vec::new();
    let mut columns = Vec::new();
    for row in fetched {
        if columns.is_empty() {
            columns = decode::columns_of(&row);
        }
        if rows.len() as u64 >= keep_rows {
            truncated = true;
            break;
        }
        rows.push(decode_row(&row));
    }
    Ok(StatementOutcome::from_parts(
        Some(ResultSet {
            columns,
            rows,
            truncated,
        }),
        0,
    ))
}

pub fn fill_columns(outcome: &mut StatementOutcome, columns: Result<Vec<ColumnInfo>>) {
    let Ok(columns) = columns else {
        return;
    };
    let Some(set) = outcome.result.as_mut() else {
        return;
    };
    if !set.columns.is_empty() || columns.is_empty() {
        return;
    }
    set.columns = columns;
    let suffix = if set.truncated { " (truncated)" } else { "" };
    outcome.message = format!(
        "{} column(s), {} row(s){suffix}",
        set.columns.len(),
        set.rows.len()
    );
}

pub fn sql_err(err: sqlx::Error, secret: &str) -> Error {
    let redacted = tablex_core::redact_secret(err.to_string(), secret);
    let display = tablex_core::format_connect_error(&redacted);
    // Prefer the cleaned detail for the engine event; the UI may re-split title/detail.
    Error::msg(display.detail)
}

fn returns_rows(sql: &str) -> bool {
    let Some(word) = first_keyword(sql) else {
        return false;
    };
    matches!(
        word.as_str(),
        "select" | "with" | "show" | "explain" | "pragma" | "values" | "table"
    )
}

fn first_keyword(sql: &str) -> Option<String> {
    let mut chars = sql.chars().peekable();
    loop {
        match chars.peek().copied() {
            None => return None,
            Some(ch) if ch.is_whitespace() => {
                chars.next();
            }
            Some('-') => {
                chars.next();
                if chars.peek() == Some(&'-') {
                    for ch in chars.by_ref() {
                        if ch == '\n' {
                            break;
                        }
                    }
                } else {
                    break;
                }
            }
            Some('/') => {
                chars.next();
                if chars.peek() == Some(&'*') {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ch == '*' && chars.peek() == Some(&'/') {
                            chars.next();
                            break;
                        }
                    }
                } else {
                    break;
                }
            }
            Some(_) => break,
        }
    }
    let mut word = String::new();
    for ch in chars {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            word.push(ch.to_ascii_lowercase());
        } else {
            break;
        }
    }
    if word.is_empty() {
        None
    } else {
        Some(word)
    }
}

pub fn bind_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub fn cells_to_options(cells: Vec<CellValue>) -> Vec<Option<String>> {
    cells
        .into_iter()
        .map(|cell| match cell {
            CellValue::Null => None,
            CellValue::Text(text) => Some(text),
        })
        .collect()
}

struct ChannelCursor {
    rx: mpsc::Receiver<Result<Option<ResultBatch>>>,
}

#[async_trait]
impl BatchCursor for ChannelCursor {
    async fn next_batch(&mut self) -> Result<Option<ResultBatch>> {
        match self.rx.recv().await {
            Some(item) => item,
            None => Ok(None),
        }
    }
}

/// Stream `sql` from a dedicated pool connection. Dropping the cursor stops the read.
pub fn spawn_stream<DB, F>(
    pool: Pool<DB>,
    sql: String,
    batch_rows: usize,
    secret: String,
    decode_row: F,
) -> Box<dyn BatchCursor>
where
    DB: sqlx::Database + Send + 'static,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    F: Fn(&DB::Row) -> Vec<CellValue> + Send + Sync + 'static,
{
    let (tx, rx) = mpsc::channel(1);
    let batch_rows = batch_rows.max(1);
    tokio::spawn(async move {
        let result = stream_loop(&pool, &sql, batch_rows, &secret, &decode_row, &tx).await;
        if let Err(err) = result {
            let _ = tx.send(Err(err)).await;
        }
    });
    Box::new(ChannelCursor { rx })
}

async fn stream_loop<DB, F>(
    pool: &Pool<DB>,
    sql: &str,
    batch_rows: usize,
    secret: &str,
    decode_row: &F,
    tx: &mpsc::Sender<Result<Option<ResultBatch>>>,
) -> Result<()>
where
    DB: sqlx::Database,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    F: Fn(&DB::Row) -> Vec<CellValue> + Send + Sync,
{
    let mut conn = pool.acquire().await.map_err(|err| sql_err(err, secret))?;
    let mut stream = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned())).fetch(&mut *conn);
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    loop {
        let item = match stream.try_next().await {
            Ok(item) => item,
            Err(err) => return Err(sql_err(err, secret)),
        };
        let Some(row) = item else {
            break;
        };
        if columns.is_empty() {
            columns = crate::decode::columns_of(&row);
        }
        rows.push(cells_to_options(decode_row(&row)));
        if rows.len() >= batch_rows {
            let batch = ResultBatch {
                columns: columns.clone(),
                rows: std::mem::take(&mut rows),
            };
            if tx.send(Ok(Some(batch))).await.is_err() {
                return Ok(());
            }
        }
    }
    if !rows.is_empty() {
        let batch = ResultBatch { columns, rows };
        if tx.send(Ok(Some(batch))).await.is_err() {
            return Ok(());
        }
    }
    let _ = tx.send(Ok(None)).await;
    Ok(())
}

struct SqlxTxn<DB, F>
where
    DB: sqlx::Database,
{
    tx: Option<sqlx::Transaction<'static, DB>>,
    secret: String,
    decode_row: F,
}

pub async fn begin_sqlx<DB, F>(
    pool: &Pool<DB>,
    secret: &str,
    decode_row: F,
) -> Result<Box<dyn ImportTxn>>
where
    DB: sqlx::Database + Send + 'static,
    DB::QueryResult: RowsAffected + Send + 'static,
    // sqlx 0.9 does not implement Executor for Transaction. Queries run on the
    // connection the transaction derefs to, which is the same pooled connection.
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    F: Fn(&DB::Row) -> Vec<CellValue> + Send + Sync + 'static,
{
    let tx = pool.begin().await.map_err(|err| sql_err(err, secret))?;
    Ok(Box::new(SqlxTxn {
        tx: Some(tx),
        secret: secret.to_string(),
        decode_row,
    }))
}

#[async_trait]
impl<DB, F> ImportTxn for SqlxTxn<DB, F>
where
    DB: sqlx::Database + Send + 'static,
    DB::QueryResult: RowsAffected + Send + 'static,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    F: Fn(&DB::Row) -> Vec<CellValue> + Send + Sync + 'static,
{
    async fn execute(&mut self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        let Some(tx) = self.tx.as_mut() else {
            return Err(Error::msg("transaction already finished"));
        };
        let secret = self.secret.clone();
        // `&mut **tx` is `&mut Connection`. The transaction wrapper itself is
        // not an Executor in sqlx 0.9.
        run_sql_on(&mut **tx, sql, max_rows, &secret, &self.decode_row).await
    }

    async fn commit(&mut self) -> Result<()> {
        if let Some(tx) = self.tx.take() {
            tx.commit()
                .await
                .map_err(|err| sql_err(err, &self.secret))?;
        }
        Ok(())
    }

    async fn rollback(&mut self) -> Result<()> {
        if let Some(tx) = self.tx.take() {
            tx.rollback()
                .await
                .map_err(|err| sql_err(err, &self.secret))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::check_read_only_single_statement;
    use tablex_core::EngineKind;

    #[test]
    fn read_only_checker_handles_v6_edge_cases() {
        // V6-2: MySQL hints & string literals allowed; write/multi-stmt executable comments blocked.
        assert!(check_read_only_single_statement(
            EngineKind::Mysql,
            "SELECT /*!40001 SQL_NO_CACHE */ 1"
        )
        .is_ok());
        assert!(check_read_only_single_statement(
            EngineKind::Mysql,
            "SELECT 1; /*!40001 SQL_NO_CACHE */"
        )
        .is_ok());
        assert!(
            check_read_only_single_statement(EngineKind::Mysql, "SELECT '/*! DELETE */'").is_ok()
        );
        assert!(check_read_only_single_statement(
            EngineKind::Mysql,
            "/*! DELETE FROM victim WHERE id=3 */"
        )
        .is_err());
        assert!(check_read_only_single_statement(
            EngineKind::Mysql,
            "SELECT 1; /*! DELETE FROM victim */"
        )
        .is_err());
        assert!(check_read_only_single_statement(
            EngineKind::Mysql,
            "/*!40001 SQL_NO_CACHE; DELETE FROM victim WHERE id=6 */"
        )
        .is_err());

        // V6-3: ANALYZE, CLUSTER, LOCK, REFRESH blocked at driver level.
        assert!(
            check_read_only_single_statement(EngineKind::Postgres, "ANALYZE victim").is_err()
        );
        assert!(
            check_read_only_single_statement(EngineKind::Postgres, "CLUSTER victim").is_err()
        );
        assert!(
            check_read_only_single_statement(EngineKind::Postgres, "LOCK TABLE victim").is_err()
        );
        assert!(check_read_only_single_statement(
            EngineKind::Postgres,
            "REFRESH MATERIALIZED VIEW v"
        )
        .is_err());

        // V6-4: trailing comments containing `=` must not reject safe SQLite PRAGMA reads.
        assert!(check_read_only_single_statement(
            EngineKind::Sqlite,
            "PRAGMA query_only -- foo=bar"
        )
        .is_ok());
        assert!(check_read_only_single_statement(
            EngineKind::Sqlite,
            "PRAGMA table_info('t') -- a=b"
        )
        .is_ok());
        assert!(check_read_only_single_statement(
            EngineKind::Sqlite,
            "PRAGMA query_only = OFF"
        )
        .is_err());
    }
}
