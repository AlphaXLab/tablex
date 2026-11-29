//! Microsoft SQL Server sessions via tiberius.

use std::time::Duration;

use async_trait::async_trait;
use futures_util::TryStreamExt;
use tiberius::{AuthMethod, Client, ColumnData, Config, EncryptionLevel, QueryItem, Row};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use tablex_core::{
    select_page_sql, CellValue, ColumnInfo, ConnectionConfig, DatabaseSession, EngineKind, Error,
    RelationInfo, RelationKind, Result, ResultSet, SchemaInfo, SslMode, StatementOutcome,
};

type TibClient = Client<Compat<TcpStream>>;

pub struct MssqlSession {
    client: std::sync::Arc<Mutex<TibClient>>,
    /// Held for the whole import transaction so other statements wait.
    gate: std::sync::Arc<Mutex<()>>,
    secret: String,
}

impl MssqlSession {
    pub async fn connect(config: &ConnectionConfig) -> Result<Self> {
        if config.host.trim().is_empty() {
            return Err(Error::msg("host is required"));
        }
        let mut tib = Config::new();
        tib.host(config.host.trim());
        tib.port(config.port);
        let database = if config.database.trim().is_empty() {
            "master"
        } else {
            config.database.trim()
        };
        tib.database(database);
        tib.authentication(AuthMethod::sql_server(
            config.username.trim(),
            &config.password,
        ));
        apply_tls(&mut tib, config);

        let tcp = TcpStream::connect(tib.get_addr())
            .await
            .map_err(|err| redact(err.to_string(), &config.password))?;
        tcp.set_nodelay(true)
            .map_err(|err| Error::msg(err.to_string()))?;
        let client = tokio::time::timeout(
            Duration::from_secs(20),
            Client::connect(tib, tcp.compat_write()),
        )
        .await
        .map_err(|_| Error::msg("connection timed out"))?
        .map_err(|err| redact(format!("{err}"), &config.password))?;

        Ok(Self {
            client: std::sync::Arc::new(Mutex::new(client)),
            gate: std::sync::Arc::new(Mutex::new(())),
            secret: config.password.clone(),
        })
    }

    async fn query_rows(
        &self,
        sql: &str,
        max_rows: u64,
    ) -> Result<(Vec<ColumnInfo>, Vec<Vec<CellValue>>, u64, bool)> {
        let _gate = self.gate.lock().await;
        let mut client = self.client.lock().await;
        let mut stream = client
            .simple_query(sql)
            .await
            .map_err(|err| redact(format!("{err}"), &self.secret))?;

        let mut columns = Vec::new();
        let mut rows = Vec::new();
        let mut truncated = false;

        while let Some(item) = stream
            .try_next()
            .await
            .map_err(|err| redact(format!("{err}"), &self.secret))?
        {
            match item {
                QueryItem::Row(row) => {
                    if columns.is_empty() {
                        columns = columns_of(&row);
                    }
                    if rows.len() as u64 >= max_rows {
                        truncated = true;
                        // Drain remaining items so the connection stays usable.
                        while stream.try_next().await.ok().flatten().is_some() {}
                        break;
                    }
                    rows.push(decode_row(&row));
                }
                QueryItem::Metadata(meta) => {
                    if columns.is_empty() {
                        columns = meta
                            .columns()
                            .iter()
                            .map(|col| ColumnInfo {
                                name: col.name().to_string(),
                                type_name: format!("{:?}", col.column_type()),
                            })
                            .collect();
                    }
                }
            }
        }
        Ok((columns, rows, 0, truncated))
    }

    async fn relation_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>> {
        let schema_lit = sql_quote(schema);
        let table_lit = sql_quote(table);
        let sql = format!(
            "SELECT c.name AS name, \
                CASE \
                  WHEN t.name IN (N'varchar', N'char', N'varbinary', N'binary') THEN \
                    t.name + N'(' + CASE WHEN c.max_length = -1 THEN N'max' \
                      ELSE CONVERT(nvarchar(10), c.max_length) END + N')' \
                  WHEN t.name IN (N'nvarchar', N'nchar') THEN \
                    t.name + N'(' + CASE WHEN c.max_length = -1 THEN N'max' \
                      ELSE CONVERT(nvarchar(10), c.max_length / 2) END + N')' \
                  WHEN t.name IN (N'decimal', N'numeric') THEN \
                    t.name + N'(' + CONVERT(nvarchar(10), c.precision) + N',' \
                      + CONVERT(nvarchar(10), c.scale) + N')' \
                  ELSE t.name \
                END AS type_name \
             FROM sys.columns c \
             JOIN sys.types t ON t.user_type_id = c.user_type_id \
             JOIN sys.objects o ON o.object_id = c.object_id \
             JOIN sys.schemas s ON s.schema_id = o.schema_id \
             WHERE s.name = N{schema_lit} AND o.name = N{table_lit} \
             ORDER BY c.column_id"
        );
        let (_cols, rows, _, _) = self.query_rows(&sql, 10_000).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let mut it = row.into_iter();
                let name = match it.next()? {
                    CellValue::Text(name) => name,
                    _ => return None,
                };
                let type_name = match it.next() {
                    Some(CellValue::Text(t)) => t,
                    _ => String::new(),
                };
                Some(ColumnInfo { name, type_name })
            })
            .collect())
    }
}

fn apply_tls(tib: &mut Config, config: &ConnectionConfig) {
    let encrypt = config.encrypt
        || matches!(
            config.ssl_mode,
            SslMode::Prefer | SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull
        );
    if !encrypt || matches!(config.ssl_mode, SslMode::Disable) {
        tib.encryption(EncryptionLevel::NotSupported);
        return;
    }
    tib.encryption(EncryptionLevel::Required);
    let trust = config.trust_server_certificate
        || matches!(config.ssl_mode, SslMode::Prefer | SslMode::Require);
    if trust && !matches!(config.ssl_mode, SslMode::VerifyCa | SslMode::VerifyFull) {
        tib.trust_cert();
    } else if !config.ssl_ca.trim().is_empty() {
        tib.trust_cert_ca(config.ssl_ca.trim());
    }
}

fn columns_of(row: &Row) -> Vec<ColumnInfo> {
    row.columns()
        .iter()
        .map(|col| ColumnInfo {
            name: col.name().to_string(),
            type_name: format!("{:?}", col.column_type()),
        })
        .collect()
}

fn decode_row(row: &Row) -> Vec<CellValue> {
    row.cells().map(|(_, data)| decode_data(data)).collect()
}

fn decode_data(data: &ColumnData<'_>) -> CellValue {
    match data {
        ColumnData::U8(None)
        | ColumnData::I16(None)
        | ColumnData::I32(None)
        | ColumnData::I64(None)
        | ColumnData::F32(None)
        | ColumnData::F64(None)
        | ColumnData::Bit(None)
        | ColumnData::String(None)
        | ColumnData::Guid(None)
        | ColumnData::Binary(None)
        | ColumnData::Numeric(None)
        | ColumnData::Xml(None)
        | ColumnData::DateTime(None)
        | ColumnData::SmallDateTime(None) => CellValue::Null,
        ColumnData::U8(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::I16(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::I32(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::I64(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::F32(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::F64(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::Bit(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::String(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::Guid(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::Binary(Some(v)) => CellValue::Text(format!("\\x{}", encode_hex(v))),
        ColumnData::Numeric(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::Xml(Some(v)) => CellValue::Text(v.to_string()),
        ColumnData::DateTime(Some(v)) => CellValue::Text(format!("{v:?}")),
        ColumnData::SmallDateTime(Some(v)) => CellValue::Text(format!("{v:?}")),
        other => {
            let text = format!("{other:?}");
            if text.contains("(None)") {
                CellValue::Null
            } else {
                CellValue::Text(text)
            }
        }
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().min(64) * 2);
    for byte in bytes.iter().take(64) {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    if bytes.len() > 64 {
        out.push('…');
    }
    out
}

fn redact(message: String, secret: &str) -> Error {
    Error::msg(tablex_core::redact_secret(message, secret))
}

#[async_trait]
impl DatabaseSession for MssqlSession {
    fn engine(&self) -> EngineKind {
        EngineKind::SqlServer
    }

    async fn list_databases(&self) -> Result<Vec<String>> {
        let sql = "SELECT name FROM sys.databases WHERE state = 0 ORDER BY name";
        let (_cols, rows, _, _) = self.query_rows(sql, 10_000).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| row.into_iter().next())
            .filter_map(|cell| match cell {
                CellValue::Text(name) if !name.is_empty() => Some(name),
                _ => None,
            })
            .collect())
    }

    async fn list_schemas(&self) -> Result<Vec<SchemaInfo>> {
        let sql = "SELECT name FROM sys.schemas ORDER BY name";
        let (_cols, rows, _, _) = self.query_rows(sql, 10_000).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| row.into_iter().next())
            .filter_map(|cell| match cell {
                CellValue::Text(name) if !name.is_empty() => Some(SchemaInfo { name }),
                _ => None,
            })
            .collect())
    }

    async fn list_relations(&self, schema: &str) -> Result<Vec<RelationInfo>> {
        let schema_lit = sql_quote(schema);
        let sql = format!(
            "SELECT o.name AS name, \
                CASE o.type WHEN 'V' THEN 'view' WHEN 'FN' THEN 'function' \
                     WHEN 'IF' THEN 'function' WHEN 'TF' THEN 'function' \
                     WHEN 'P' THEN 'function' ELSE 'table' END AS kind \
             FROM sys.objects o \
             JOIN sys.schemas s ON s.schema_id = o.schema_id \
             WHERE s.name = N{schema_lit} \
               AND o.type IN ('U','V','FN','IF','TF','P') \
             ORDER BY o.name"
        );
        let (_cols, rows, _, _) = self.query_rows(&sql, 50_000).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let mut it = row.into_iter();
                let name = match it.next()? {
                    CellValue::Text(name) => name,
                    _ => return None,
                };
                let kind = match it.next() {
                    Some(CellValue::Text(kind)) => RelationKind::parse(&kind),
                    _ => RelationKind::Table,
                };
                Some(RelationInfo { name, kind })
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
        let sql = select_page_sql(EngineKind::SqlServer, schema, table)?;
        let sql = sql
            .replace("@P1", &offset.to_string())
            .replace("@P2", &limit.saturating_add(1).to_string());
        let (mut columns, mut rows, _, _) = self.query_rows(&sql, limit.saturating_add(1)).await?;
        let truncated = rows.len() as u64 > limit;
        if truncated {
            rows.truncate(limit as usize);
        }
        if let Ok(catalog) = self.relation_columns(schema, table).await {
            if !catalog.is_empty() && (columns.is_empty() || catalog.len() == columns.len()) {
                columns = catalog;
            }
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

    async fn execute(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        let (columns, rows, affected, truncated) = self.query_rows(sql, max_rows.max(1)).await?;
        let produces = returns_rows(sql) || !rows.is_empty() || !columns.is_empty();
        let result = if produces {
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

    async fn list_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>> {
        self.relation_columns(schema, table).await
    }

    async fn begin(&self) -> Result<Box<dyn tablex_core::ImportTxn>> {
        let gate = self.gate.clone().lock_owned().await;
        {
            let mut client = self.client.lock().await;
            run_simple(&mut client, "BEGIN TRANSACTION", &self.secret).await?;
        }
        Ok(Box::new(MssqlTxn {
            client: std::sync::Arc::clone(&self.client),
            _gate: Some(gate),
            secret: self.secret.clone(),
            open: true,
        }))
    }

    async fn query_batches(
        &self,
        sql: &str,
        batch_rows: u64,
    ) -> Result<Box<dyn tablex_core::BatchCursor>> {
        Ok(Box::new(MssqlPager {
            client: std::sync::Arc::clone(&self.client),
            gate: std::sync::Arc::clone(&self.gate),
            secret: self.secret.clone(),
            sql: sql.to_string(),
            batch: batch_rows.max(1),
            offset: 0,
            done: false,
            order_count: None,
        }))
    }
}

struct MssqlTxn {
    client: std::sync::Arc<Mutex<TibClient>>,
    _gate: Option<tokio::sync::OwnedMutexGuard<()>>,
    secret: String,
    open: bool,
}

#[async_trait]
impl tablex_core::ImportTxn for MssqlTxn {
    async fn execute(&mut self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        let mut client = self.client.lock().await;
        let (columns, rows, affected, truncated) =
            read_query(&mut client, sql, max_rows.max(1), &self.secret).await?;
        let produces = returns_rows(sql) || !rows.is_empty() || !columns.is_empty();
        let result = if produces {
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

    async fn commit(&mut self) -> Result<()> {
        if self.open {
            let mut client = self.client.lock().await;
            run_simple(&mut client, "COMMIT TRANSACTION", &self.secret).await?;
            self.open = false;
        }
        self._gate.take();
        Ok(())
    }

    async fn rollback(&mut self) -> Result<()> {
        if self.open {
            let mut client = self.client.lock().await;
            run_simple(&mut client, "ROLLBACK TRANSACTION", &self.secret).await?;
            self.open = false;
        }
        self._gate.take();
        Ok(())
    }
}

impl Drop for MssqlTxn {
    fn drop(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        let client = std::sync::Arc::clone(&self.client);
        let secret = self.secret.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let _ = std::thread::spawn(move || {
                handle.block_on(async move {
                    let mut client = client.lock().await;
                    let _ = run_simple(
                        &mut client,
                        "IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION",
                        &secret,
                    )
                    .await;
                });
            })
            .join();
        }
    }
}

struct MssqlPager {
    client: std::sync::Arc<Mutex<TibClient>>,
    gate: std::sync::Arc<Mutex<()>>,
    secret: String,
    sql: String,
    batch: u64,
    offset: u64,
    done: bool,
    order_count: Option<usize>,
}

#[async_trait]
impl tablex_core::BatchCursor for MssqlPager {
    async fn next_batch(&mut self) -> Result<Option<tablex_core::ResultBatch>> {
        if self.done {
            return Ok(None);
        }
        let _gate = self.gate.lock().await;
        let mut client = self.client.lock().await;
        if self.order_count.is_none() {
            let meta = format!(
                "SELECT TOP (0) * FROM ({}) AS _tx_src",
                strip_statement(&self.sql)
            );
            let (columns, _, _, _) = read_query(&mut client, &meta, 1, &self.secret).await?;
            self.order_count = Some(columns.len());
            if columns.is_empty() {
                self.done = true;
                return Ok(None);
            }
        }
        let count = self.order_count.unwrap_or(0);
        let order = if count == 0 {
            "(SELECT NULL)".to_string()
        } else {
            (1..=count)
                .map(|index| index.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let page = format!(
            "SELECT * FROM ({}) AS _tx_src ORDER BY {order} OFFSET {} ROWS FETCH NEXT {} ROWS ONLY",
            strip_statement(&self.sql),
            self.offset,
            self.batch
        );
        let (columns, rows, _, _) =
            read_query(&mut client, &page, self.batch, &self.secret).await?;
        if rows.is_empty() {
            self.done = true;
            return Ok(None);
        }
        let full = rows.len() as u64 == self.batch;
        self.offset = self.offset.saturating_add(rows.len() as u64);
        if !full {
            self.done = true;
        }
        let rows = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|cell| match cell {
                        CellValue::Null => None,
                        CellValue::Text(text) => Some(text),
                    })
                    .collect()
            })
            .collect();
        Ok(Some(tablex_core::ResultBatch { columns, rows }))
    }
}

async fn run_simple(client: &mut TibClient, sql: &str, secret: &str) -> Result<()> {
    let mut stream = client
        .simple_query(sql)
        .await
        .map_err(|err| redact(format!("{err}"), secret))?;
    while stream
        .try_next()
        .await
        .map_err(|err| redact(format!("{err}"), secret))?
        .is_some()
    {}
    Ok(())
}

async fn read_query(
    client: &mut TibClient,
    sql: &str,
    max_rows: u64,
    secret: &str,
) -> Result<(Vec<ColumnInfo>, Vec<Vec<CellValue>>, u64, bool)> {
    let mut stream = client
        .simple_query(sql)
        .await
        .map_err(|err| redact(format!("{err}"), secret))?;
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    let mut truncated = false;
    while let Some(item) = stream
        .try_next()
        .await
        .map_err(|err| redact(format!("{err}"), secret))?
    {
        match item {
            QueryItem::Row(row) => {
                if columns.is_empty() {
                    columns = columns_of(&row);
                }
                if rows.len() as u64 >= max_rows {
                    truncated = true;
                    while stream.try_next().await.ok().flatten().is_some() {}
                    break;
                }
                rows.push(decode_row(&row));
            }
            QueryItem::Metadata(meta) => {
                if columns.is_empty() {
                    columns = meta
                        .columns()
                        .iter()
                        .map(|col| ColumnInfo {
                            name: col.name().to_string(),
                            type_name: format!("{:?}", col.column_type()),
                        })
                        .collect();
                }
            }
        }
    }
    Ok((columns, rows, 0, truncated))
}

fn strip_statement(sql: &str) -> String {
    sql.trim().trim_end_matches(';').trim().to_string()
}

fn sql_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn returns_rows(sql: &str) -> bool {
    let trimmed = sql.trim_start();
    let head = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        head.as_str(),
        "select" | "with" | "show" | "explain" | "describe" | "desc" | "values"
    )
}
