use async_trait::async_trait;
use futures_util::TryStreamExt;
use sqlx::pool::Pool;
use sqlx::{Encode, Executor, IntoArguments, Type};
use tokio::sync::mpsc;

use tablex_core::{
    BatchCursor, CellValue, ColumnInfo, Error, ImportTxn, Result, ResultBatch, ResultSet,
    StatementOutcome,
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
