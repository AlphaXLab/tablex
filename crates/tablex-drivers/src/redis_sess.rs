//! Redis sessions: key browser + command console.

use std::time::Duration;

use async_trait::async_trait;
use redis::aio::MultiplexedConnection;
use redis::{AsyncCommands, Client, ConnectionInfo, ProtocolVersion, RedisConnectionInfo};

use tablex_core::{
    CellValue, ColumnInfo, ConnectionConfig, DatabaseSession, EngineKind, Error, RelationInfo,
    RelationKind, Result, ResultSet, SchemaInfo, SslMode, StatementOutcome,
};

pub struct RedisSession {
    conn: MultiplexedConnection,
    secret: String,
    /// Default DB selected at connect time, and by the sidebar picker (0–15).
    default_db: std::sync::Mutex<i64>,
}

impl RedisSession {
    pub async fn connect(config: &ConnectionConfig) -> Result<Self> {
        if config.host.trim().is_empty() {
            return Err(Error::msg("host is required"));
        }
        let db = parse_db(&config.database)?;
        let info = build_info(config, db)?;
        let client = Client::open(info).map_err(|err| redact(err.to_string(), &config.password))?;
        let conn = tokio::time::timeout(
            Duration::from_secs(20),
            client.get_multiplexed_async_connection(),
        )
        .await
        .map_err(|_| Error::msg("connection timed out"))?
        .map_err(|err| redact(format!("{err}"), &config.password))?;

        Ok(Self {
            conn,
            secret: config.password.clone(),
            default_db: std::sync::Mutex::new(db),
        })
    }

    fn db(&self) -> i64 {
        *self
            .default_db
            .lock()
            .unwrap_or_else(|err| err.into_inner())
    }

    async fn select_db(&mut self, db: i64) -> Result<()> {
        redis::cmd("SELECT")
            .arg(db)
            .query_async::<()>(&mut self.conn)
            .await
            .map_err(|err| redact(format!("{err}"), &self.secret))
    }

    async fn scan_page(
        &mut self,
        db: i64,
        pattern: &str,
        limit: u64,
        offset: u64,
    ) -> Result<StatementOutcome> {
        self.select_db(db).await?;
        let pattern = if pattern.trim().is_empty() {
            "*"
        } else {
            pattern.trim()
        };

        // SCAN never KEYS. Walk until we have offset+limit+1 matches (or cursor 0).
        let need = offset.saturating_add(limit).saturating_add(1);
        let mut cursor: u64 = 0;
        let mut matched: Vec<String> = Vec::new();
        loop {
            let (next, batch): (u64, Vec<String>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(pattern)
                .arg("COUNT")
                .arg(200u64)
                .query_async(&mut self.conn)
                .await
                .map_err(|err| redact(format!("{err}"), &self.secret))?;
            matched.extend(batch);
            cursor = next;
            if cursor == 0 || matched.len() as u64 >= need {
                break;
            }
        }
        matched.sort();
        let truncated = matched.len() as u64 > offset.saturating_add(limit);
        let page: Vec<String> = matched
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();

        let mut rows = Vec::with_capacity(page.len());
        for key in page {
            let type_name: String = redis::cmd("TYPE")
                .arg(&key)
                .query_async(&mut self.conn)
                .await
                .map_err(|err| redact(format!("{err}"), &self.secret))?;
            let ttl: i64 = redis::cmd("TTL")
                .arg(&key)
                .query_async(&mut self.conn)
                .await
                .unwrap_or(-1);
            let (size, preview) = key_preview(&mut self.conn, &key, &type_name)
                .await
                .unwrap_or_else(|_| (0, String::new()));
            rows.push(vec![
                CellValue::Text(key),
                CellValue::Text(type_name),
                CellValue::Text(format_ttl(ttl)),
                CellValue::Text(size.to_string()),
                CellValue::Text(preview),
            ]);
        }

        Ok(StatementOutcome::from_parts(
            Some(ResultSet {
                columns: key_columns(),
                rows,
                truncated,
            }),
            0,
        ))
    }
}

fn key_columns() -> Vec<ColumnInfo> {
    vec![
        ColumnInfo {
            name: "key".into(),
            type_name: "string".into(),
        },
        ColumnInfo {
            name: "type".into(),
            type_name: "string".into(),
        },
        ColumnInfo {
            name: "ttl".into(),
            type_name: "integer".into(),
        },
        ColumnInfo {
            name: "size".into(),
            type_name: "integer".into(),
        },
        ColumnInfo {
            name: "preview".into(),
            type_name: "string".into(),
        },
    ]
}

fn format_ttl(ttl: i64) -> String {
    if ttl < 0 {
        "∞".into()
    } else {
        ttl.to_string()
    }
}

async fn key_preview(
    conn: &mut MultiplexedConnection,
    key: &str,
    type_name: &str,
) -> Result<(usize, String)> {
    match type_name {
        "string" => {
            let val: Option<Vec<u8>> = conn.get(key).await.map_err(|e| Error::msg(e.to_string()))?;
            let bytes = val.unwrap_or_default();
            let size = bytes.len();
            let preview = match String::from_utf8(bytes) {
                Ok(text) => truncate(&text, 80),
                Err(err) => crate::decode::format_bytes(err.as_bytes()),
            };
            Ok((size, preview))
        }
        "hash" => {
            let len: usize = redis::cmd("HLEN")
                .arg(key)
                .query_async(conn)
                .await
                .unwrap_or(0);
            Ok((len, format!("{len} field(s)")))
        }
        "list" => {
            let len: usize = redis::cmd("LLEN")
                .arg(key)
                .query_async(conn)
                .await
                .unwrap_or(0);
            Ok((len, format!("{len} element(s)")))
        }
        "set" => {
            let len: usize = redis::cmd("SCARD")
                .arg(key)
                .query_async(conn)
                .await
                .unwrap_or(0);
            Ok((len, format!("{len} member(s)")))
        }
        "zset" => {
            let len: usize = redis::cmd("ZCARD")
                .arg(key)
                .query_async(conn)
                .await
                .unwrap_or(0);
            Ok((len, format!("{len} member(s)")))
        }
        "stream" => {
            let len: usize = redis::cmd("XLEN")
                .arg(key)
                .query_async(conn)
                .await
                .unwrap_or(0);
            Ok((len, format!("{len} entr(y/ies)")))
        }
        other => Ok((0, other.to_string())),
    }
}

fn truncate(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn parse_db(raw: &str) -> Result<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    let db: i64 = trimmed
        .parse()
        .map_err(|_| Error::msg("Redis DB index must be an integer from 0 to 15"))?;
    if !(0..=15).contains(&db) {
        return Err(Error::msg("Redis DB index must be from 0 to 15"));
    }
    Ok(db)
}

fn build_info(config: &ConnectionConfig, db: i64) -> Result<ConnectionInfo> {
    let use_tls = matches!(
        config.ssl_mode,
        SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull
    );
    let mut info = ConnectionInfo {
        addr: redis::ConnectionAddr::Tcp(config.host.trim().to_string(), config.port),
        redis: RedisConnectionInfo {
            db,
            username: if config.username.trim().is_empty() {
                None
            } else {
                Some(config.username.trim().to_string())
            },
            password: if config.password.is_empty() {
                None
            } else {
                Some(config.password.clone())
            },
            protocol: ProtocolVersion::RESP2,
        },
    };
    if use_tls {
        info.addr = redis::ConnectionAddr::TcpTls {
            host: config.host.trim().to_string(),
            port: config.port,
            insecure: matches!(config.ssl_mode, SslMode::Require)
                || config.trust_server_certificate,
            tls_params: None,
        };
    }
    Ok(info)
}

fn redact(message: String, secret: &str) -> Error {
    Error::msg(tablex_core::redact_secret(message, secret))
}

fn schema_db(schema: &str) -> Result<i64> {
    let name = schema.trim().trim_start_matches("db");
    parse_db(name)
}

#[async_trait]
impl DatabaseSession for RedisSession {
    fn engine(&self) -> EngineKind {
        EngineKind::Redis
    }

    async fn list_schemas(&self) -> Result<Vec<SchemaInfo>> {
        // TablePlus lists DB indexes 0–15.
        Ok((0..=15)
            .map(|db| SchemaInfo {
                name: format!("db{db}"),
            })
            .collect())
    }

    async fn list_relations(&self, schema: &str) -> Result<Vec<RelationInfo>> {
        let _ = schema_db(schema)?;
        // One synthetic "keys" relation opens the key browser for this DB.
        Ok(vec![RelationInfo {
            name: "keys".into(),
            kind: RelationKind::Table,
        }])
    }

    async fn fetch_table(
        &self,
        schema: &str,
        table: &str,
        limit: u64,
        offset: u64,
    ) -> Result<StatementOutcome> {
        if table != "keys" && table != "*" {
            return Err(Error::msg(format!(
                "Redis browser expects the keys view, not {table}"
            )));
        }
        let db = schema_db(schema)?;
        let mut this = self.clone_conn().await?;
        this.scan_page(db, "*", limit.max(1), offset).await
    }

    async fn execute(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        let mut this = self.clone_conn().await?;
        this.select_db(self.db()).await?;
        this.run_command(sql, max_rows.max(1)).await
    }

    async fn set_default_schema(&self, schema: &str) -> Result<()> {
        let db = schema_db(schema)?;
        *self
            .default_db
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = db;
        let mut this = self.clone_conn().await?;
        this.select_db(db).await
    }

    async fn list_columns(
        &self,
        _schema: &str,
        _table: &str,
    ) -> Result<Vec<tablex_core::ColumnInfo>> {
        Err(Error::msg("Redis has no table columns to import"))
    }

    async fn begin(&self) -> Result<Box<dyn tablex_core::ImportTxn>> {
        Err(Error::msg("Redis cannot import tables"))
    }

    async fn query_batches(
        &self,
        _sql: &str,
        _batch_rows: u64,
    ) -> Result<Box<dyn tablex_core::BatchCursor>> {
        Err(Error::msg("Redis cannot import tables"))
    }
}

impl RedisSession {
    async fn clone_conn(&self) -> Result<Self> {
        // MultiplexedConnection is cloneable.
        Ok(Self {
            conn: self.conn.clone(),
            secret: self.secret.clone(),
            default_db: std::sync::Mutex::new(self.db()),
        })
    }

    async fn run_command(&mut self, command: &str, max_rows: u64) -> Result<StatementOutcome> {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return Err(Error::msg("empty Redis command"));
        }
        let parts = split_command(trimmed);
        if parts.is_empty() {
            return Err(Error::msg("empty Redis command"));
        }
        // Reject KEYS — force SCAN.
        if parts[0].eq_ignore_ascii_case("KEYS") {
            return Err(Error::msg(
                "KEYS is disabled; use SCAN (or browse keys in the sidebar)",
            ));
        }
        let mut cmd = redis::cmd(parts[0].as_str());
        for arg in &parts[1..] {
            cmd.arg(arg.as_str());
        }
        let value: redis::Value = cmd
            .query_async(&mut self.conn)
            .await
            .map_err(|err| redact(format!("{err}"), &self.secret))?;
        Ok(value_to_outcome(value, max_rows))
    }
}

fn split_command(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_double {
            match ch {
                '\\' => {
                    if let Some(next) = chars.next() {
                        match next {
                            '"' => current.push('"'),
                            '\\' => current.push('\\'),
                            'n' => current.push('\n'),
                            'r' => current.push('\r'),
                            't' => current.push('\t'),
                            other => {
                                current.push('\\');
                                current.push(other);
                            }
                        }
                    } else {
                        current.push('\\');
                    }
                }
                '"' => {
                    in_double = false;
                }
                c => current.push(c),
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' => {
                in_single = true;
                has_token = true;
            }
            '"' => {
                in_double = true;
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    parts.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        parts.push(current);
    }
    parts
}

fn value_to_outcome(value: redis::Value, max_rows: u64) -> StatementOutcome {
    match value {
        redis::Value::Nil => StatementOutcome::from_parts(None, 0),
        redis::Value::Int(n) => StatementOutcome::from_parts(
            Some(ResultSet {
                columns: vec![ColumnInfo {
                    name: "value".into(),
                    type_name: "integer".into(),
                }],
                rows: vec![vec![CellValue::Text(n.to_string())]],
                truncated: false,
            }),
            0,
        ),
        redis::Value::SimpleString(s) => StatementOutcome {
            result: None,
            rows_affected: 0,
            message: s,
        },
        redis::Value::Okay => StatementOutcome {
            result: None,
            rows_affected: 0,
            message: "OK".into(),
        },
        redis::Value::BulkString(bytes) => {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            StatementOutcome::from_parts(
                Some(ResultSet {
                    columns: vec![ColumnInfo {
                        name: "value".into(),
                        type_name: "string".into(),
                    }],
                    rows: vec![vec![CellValue::Text(text)]],
                    truncated: false,
                }),
                0,
            )
        }
        redis::Value::Array(items) => {
            let mut rows = Vec::new();
            let mut truncated = false;
            for item in items {
                if rows.len() as u64 >= max_rows {
                    truncated = true;
                    break;
                }
                rows.push(vec![CellValue::Text(format_value(&item))]);
            }
            StatementOutcome::from_parts(
                Some(ResultSet {
                    columns: vec![ColumnInfo {
                        name: "value".into(),
                        type_name: "string".into(),
                    }],
                    rows,
                    truncated,
                }),
                0,
            )
        }
        other => StatementOutcome::from_parts(
            Some(ResultSet {
                columns: vec![ColumnInfo {
                    name: "value".into(),
                    type_name: "string".into(),
                }],
                rows: vec![vec![CellValue::Text(format_value(&other))]],
                truncated: false,
            }),
            0,
        ),
    }
}

fn format_value(value: &redis::Value) -> String {
    match value {
        redis::Value::Nil => "nil".into(),
        redis::Value::Int(n) => n.to_string(),
        redis::Value::BulkString(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        redis::Value::SimpleString(s) => s.clone(),
        redis::Value::Okay => "OK".into(),
        redis::Value::Double(n) => n.to_string(),
        redis::Value::Boolean(b) => b.to_string(),
        redis::Value::Array(items) => items
            .iter()
            .map(format_value)
            .collect::<Vec<_>>()
            .join(", "),
        other => format!("{other:?}"),
    }
}

/// Fetch full value of one key for the right-pane editor.
pub async fn load_key_value(
    session: &RedisSession,
    db_schema: &str,
    key: &str,
) -> Result<RedisKeyValue> {
    let db = schema_db(db_schema)?;
    let mut this = session.clone_conn().await?;
    this.select_db(db).await?;
    let type_name: String = redis::cmd("TYPE")
        .arg(key)
        .query_async(&mut this.conn)
        .await
        .map_err(|err| redact(format!("{err}"), &this.secret))?;
    let ttl: i64 = redis::cmd("TTL")
        .arg(key)
        .query_async(&mut this.conn)
        .await
        .unwrap_or(-1);
    let body = match type_name.as_str() {
        "string" => {
            let val: String = this
                .conn
                .get(key)
                .await
                .map_err(|err| redact(format!("{err}"), &this.secret))?;
            RedisKeyBody::String(val)
        }
        "hash" => {
            let entries: Vec<(String, String)> = redis::cmd("HGETALL")
                .arg(key)
                .query_async(&mut this.conn)
                .await
                .map_err(|err| redact(format!("{err}"), &this.secret))?;
            RedisKeyBody::Hash(entries)
        }
        "list" => {
            let entries: Vec<String> = redis::cmd("LRANGE")
                .arg(key)
                .arg(0)
                .arg(-1)
                .query_async(&mut this.conn)
                .await
                .map_err(|err| redact(format!("{err}"), &this.secret))?;
            RedisKeyBody::List(entries)
        }
        "set" => {
            let entries: Vec<String> = redis::cmd("SMEMBERS")
                .arg(key)
                .query_async(&mut this.conn)
                .await
                .map_err(|err| redact(format!("{err}"), &this.secret))?;
            RedisKeyBody::Set(entries)
        }
        "zset" => {
            let flat: Vec<String> = redis::cmd("ZRANGE")
                .arg(key)
                .arg(0)
                .arg(-1)
                .arg("WITHSCORES")
                .query_async(&mut this.conn)
                .await
                .map_err(|err| redact(format!("{err}"), &this.secret))?;
            let mut pairs = Vec::new();
            let mut it = flat.into_iter();
            while let Some(member) = it.next() {
                let score = it.next().unwrap_or_default();
                pairs.push((member, score));
            }
            RedisKeyBody::ZSet(pairs)
        }
        "stream" => {
            let raw: redis::Value = redis::cmd("XRANGE")
                .arg(key)
                .arg("-")
                .arg("+")
                .arg("COUNT")
                .arg(50)
                .query_async(&mut this.conn)
                .await
                .map_err(|err| redact(format!("{err}"), &this.secret))?;
            RedisKeyBody::Stream(format_value(&raw))
        }
        other => RedisKeyBody::String(format!("(unsupported type {other})")),
    };
    Ok(RedisKeyValue {
        key: key.to_string(),
        type_name,
        ttl,
        body,
    })
}

#[derive(Debug, Clone)]
pub struct RedisKeyValue {
    pub key: String,
    pub type_name: String,
    pub ttl: i64,
    pub body: RedisKeyBody,
}

#[derive(Debug, Clone)]
pub enum RedisKeyBody {
    String(String),
    Hash(Vec<(String, String)>),
    List(Vec<String>),
    Set(Vec<String>),
    ZSet(Vec<(String, String)>),
    Stream(String),
}

#[cfg(test)]
mod tests {
    use super::split_command;

    #[test]
    fn split_command_unescapes_quotes_backslashes_and_keeps_empty_string() {
        assert_eq!(
            split_command(r#"SET "k" "say \"hi\"""#),
            vec!["SET", "k", r#"say "hi""#]
        );
        assert_eq!(
            split_command(r#"SET "k" "C:\\temp\\x""#),
            vec!["SET", "k", r"C:\temp\x"]
        );
        assert_eq!(
            split_command(r#"SET "k" """#),
            vec!["SET", "k", ""]
        );
    }
}
