//! Database sessions behind [`tablex_core::DatabaseSession`].
//!
//! Database I/O is async. Callers (the engine crate) run it on a Tokio runtime
//! that is not the UI thread.

#![forbid(unsafe_code)]

mod decode;
mod demo;
mod exec;
mod mssql;
mod mysql;
mod postgres;
mod redis_sess;
mod sqlite;
mod ssh;

use std::sync::Arc;

use async_trait::async_trait;
use tablex_core::{
    ConnectionConfig, DatabaseSession, EngineKind, RelationInfo, Result, SchemaInfo,
    StatementOutcome,
};

pub use demo::seed_demo;
pub use sqlite::backup_sqlite;
pub use redis_sess::{load_key_value, RedisKeyBody, RedisKeyValue};
pub use ssh::SshTunnel;

/// Session plus an optional SSH tunnel that must outlive the driver connection.
pub struct OpenSession {
    session: Arc<dyn DatabaseSession>,
    _tunnel: Option<SshTunnel>,
}

impl OpenSession {
    pub fn session(&self) -> Arc<dyn DatabaseSession> {
        Arc::clone(&self.session)
    }
}

#[async_trait]
impl DatabaseSession for OpenSession {
    fn engine(&self) -> EngineKind {
        self.session.engine()
    }

    async fn list_databases(&self) -> Result<Vec<String>> {
        self.session.list_databases().await
    }

    async fn list_schemas(&self) -> Result<Vec<SchemaInfo>> {
        self.session.list_schemas().await
    }

    async fn list_relations(&self, schema: &str) -> Result<Vec<RelationInfo>> {
        self.session.list_relations(schema).await
    }

    async fn fetch_table(
        &self,
        schema: &str,
        table: &str,
        limit: u64,
        offset: u64,
    ) -> Result<StatementOutcome> {
        self.session.fetch_table(schema, table, limit, offset).await
    }

    async fn execute(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        self.session.execute(sql, max_rows).await
    }

    async fn execute_read_only(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        self.session.execute_read_only(sql, max_rows).await
    }

    async fn cancel(&self) -> Result<()> {
        self.session.cancel().await
    }

    async fn set_default_schema(&self, schema: &str) -> Result<()> {
        self.session.set_default_schema(schema).await
    }

    async fn list_columns(
        &self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<tablex_core::ColumnInfo>> {
        self.session.list_columns(schema, table).await
    }

    async fn begin(&self) -> Result<Box<dyn tablex_core::ImportTxn>> {
        self.session.begin().await
    }

    fn connection_prelude(&self) -> Option<String> {
        self.session.connection_prelude()
    }

    async fn query_batches(
        &self,
        sql: &str,
        batch_rows: u64,
    ) -> Result<Box<dyn tablex_core::BatchCursor>> {
        self.session.query_batches(sql, batch_rows).await
    }
}

pub async fn connect(config: &ConnectionConfig) -> Result<Arc<dyn DatabaseSession>> {
    let opened = connect_open(config).await?;
    Ok(Arc::new(opened))
}

pub async fn connect_open(config: &ConnectionConfig) -> Result<OpenSession> {
    if config.over_ssh {
        if !config.engine.supports_ssh() {
            return Err(tablex_core::Error::msg(
                "SSH tunneling is not supported for SQLite",
            ));
        }
        let target_host = config.host.trim().to_string();
        let target_port = config.port;
        let tunnel = ssh::open_tunnel(config, &target_host, target_port).await?;
        let mut local = config.clone();
        local.host = "127.0.0.1".into();
        local.port = tunnel.local_port();
        local.over_ssh = false;
        let session = connect_direct(&local).await?;
        Ok(OpenSession {
            session,
            _tunnel: Some(tunnel),
        })
    } else {
        Ok(OpenSession {
            session: connect_direct(config).await?,
            _tunnel: None,
        })
    }
}

async fn connect_direct(config: &ConnectionConfig) -> Result<Arc<dyn DatabaseSession>> {
    match config.engine {
        EngineKind::Postgres => Ok(Arc::new(postgres::PostgresSession::connect(config).await?)),
        EngineKind::Mysql => Ok(Arc::new(mysql::MysqlSession::connect(config).await?)),
        EngineKind::Sqlite => Ok(Arc::new(sqlite::SqliteSession::connect(config).await?)),
        EngineKind::SqlServer => Ok(Arc::new(mssql::MssqlSession::connect(config).await?)),
        EngineKind::Redis => Ok(Arc::new(redis_sess::RedisSession::connect(config).await?)),
    }
}

#[cfg(test)]
mod server_tests {
    use super::*;
    use tablex_core::{format_connect_error, EngineKind, SslMode};

    fn server_up(message: &str) -> bool {
        let lower = message.to_ascii_lowercase();
        // Pool timeouts happen when nothing answers on the port (or answers too
        // slowly) — treat them like a missing local server so CI without DBs skips.
        // Windows WSAECONNREFUSED is "actively refused" / os error 10061, not the
        // Unix "Connection refused" string.
        !(lower.contains("connection refused")
            || lower.contains("actively refused")
            || lower.contains("os error 10061")
            || lower.contains("os error 1")
            || lower.contains("operation not permitted")
            || lower.contains("connect timed out")
            || lower.contains("pool timed out")
            || lower.contains("timed out")
            || lower.contains("network is unreachable")
            || lower.contains("no route to host"))
    }

    #[test]
    fn server_up_treats_windows_and_unix_refused_as_down() {
        assert!(!server_up(
            "No connection could be made because the target machine actively refused it. (os error 10061)"
        ));
        assert!(!server_up("Connection refused (os error 111)"));
        assert!(server_up("password authentication failed for user \"sa\""));
    }

    #[tokio::test]
    async fn postgres_accepts_good_credentials_and_formats_bad_ones() {
        let mut ok = ConnectionConfig::new("pg-ok", EngineKind::Postgres);
        ok.host = std::env::var("TABLEX_PG_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        ok.port = std::env::var("TABLEX_PG_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(5432);
        ok.username = std::env::var("TABLEX_PG_USER").unwrap_or_else(|_| "postgres".into());
        ok.password = std::env::var("TABLEX_PG_PASSWORD").unwrap_or_else(|_| "postgres".into());
        ok.database = std::env::var("TABLEX_PG_DB").unwrap_or_else(|_| "tablex_test".into());
        ok.ssl_mode = SslMode::Disable;

        match connect(&ok).await {
            Ok(_) => {}
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => {
                let msg = err.to_string().to_ascii_lowercase();
                if msg.contains("does not exist")
                    || msg.contains("password authentication failed")
                    || msg.contains("operation not permitted")
                {
                    eprintln!("skipping postgres login test: {err}");
                    return;
                }
                panic!("expected postgres login to succeed: {err}");
            }
        }

        let mut bad = ok.clone();
        bad.password = "wrong-password".into();
        let err = match connect(&bad).await {
            Err(err) => err,
            Ok(_) => panic!("wrong password must fail"),
        };
        let display = format_connect_error(err.to_string());
        assert_eq!(display.title, "Password authentication failed");
        assert!(
            display
                .detail
                .to_ascii_lowercase()
                .contains("password authentication failed"),
            "detail={}",
            display.detail
        );
        assert!(!display.detail.contains("at line"));
    }

    #[tokio::test]
    async fn mysql_accepts_good_credentials_and_formats_bad_ones() {
        let mut ok = ConnectionConfig::new("my-ok", EngineKind::Mysql);
        ok.host = "127.0.0.1".into();
        ok.port = 3306;
        ok.username = "tablex".into();
        ok.password = std::env::var("TABLEX_MYSQL_PASSWORD").unwrap_or_else(|_| "tablex".into());
        ok.database = "tablex_test".into();
        ok.ssl_mode = SslMode::Disable;

        match connect(&ok).await {
            Ok(_) => {}
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => panic!("expected mysql login to succeed: {err}"),
        }

        let mut bad = ok.clone();
        bad.password = "wrong-password".into();
        let err = match connect(&bad).await {
            Err(err) => err,
            Ok(_) => panic!("wrong password must fail"),
        };
        let display = format_connect_error(err.to_string());
        assert_eq!(display.title, "Password authentication failed");
        assert!(
            display
                .detail
                .to_ascii_lowercase()
                .contains("access denied")
                || display
                    .detail
                    .to_ascii_lowercase()
                    .contains("authentication"),
            "detail={}",
            display.detail
        );
        assert!(!display.detail.contains("at line"));
    }

    #[tokio::test]
    async fn redis_connects_and_rejects_bad_auth_when_available() {
        let mut ok = ConnectionConfig::new("redis-ok", EngineKind::Redis);
        ok.host = "127.0.0.1".into();
        ok.port = 6379;
        ok.database = "0".into();
        ok.ssl_mode = SslMode::Disable;

        match connect(&ok).await {
            Ok(session) => {
                let schemas = session.list_schemas().await.unwrap();
                assert_eq!(schemas.len(), 16);
                let outcome = session.execute("PING", 10).await.unwrap();
                assert!(
                    outcome.message.to_ascii_uppercase().contains("PONG")
                        || outcome
                            .result
                            .as_ref()
                            .and_then(|r| r.rows.first())
                            .is_some()
                );
            }
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => panic!("expected redis connect to succeed: {err}"),
        }
    }

    #[tokio::test]
    async fn sqlserver_formats_login_failed_when_available() {
        let mut bad = ConnectionConfig::new("ms-bad", EngineKind::SqlServer);
        bad.host = "127.0.0.1".into();
        bad.port = 1433;
        bad.username = "sa".into();
        bad.password = "WrongPassword1".into();
        bad.database = "master".into();
        bad.encrypt = true;
        bad.trust_server_certificate = true;

        match connect(&bad).await {
            Err(err) => {
                if !server_up(&err.to_string()) {
                    return;
                }
                let display = format_connect_error(err.to_string());
                assert!(
                    display.title.contains("Password")
                        || display.detail.to_ascii_lowercase().contains("login failed"),
                    "title={} detail={}",
                    display.title,
                    display.detail
                );
            }
            Ok(_) => panic!("wrong password must fail"),
        }
    }

    #[tokio::test]
    async fn sqlserver_lists_shop_customers_when_available() {
        let mut ok = ConnectionConfig::new("ms-ok", EngineKind::SqlServer);
        ok.host = "127.0.0.1".into();
        ok.port = 1433;
        ok.username = "sa".into();
        ok.password =
            std::env::var("TABLEX_MSSQL_PASSWORD").unwrap_or_else(|_| "TableX_Passw0rd!".into());
        ok.database = "shop".into();
        ok.encrypt = true;
        ok.trust_server_certificate = true;

        let session = match connect(&ok).await {
            Ok(session) => session,
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => panic!("expected sqlserver login to succeed: {err}"),
        };
        let schemas = session.list_schemas().await.unwrap();
        assert!(schemas.iter().any(|s| s.name == "dbo"));
        let relations = session.list_relations("dbo").await.unwrap();
        assert!(relations.iter().any(|r| r.name == "customers"));
        let page = session
            .fetch_table("dbo", "customers", 10, 0)
            .await
            .unwrap();
        let set = page.result.expect("rows");
        assert!(!set.rows.is_empty());
        assert!(set.columns.iter().any(|c| c.name == "name"));
    }

    #[tokio::test]
    async fn ssh_tunnel_reaches_postgres_when_bastion_available() {
        use tablex_core::SshAuthMethod;

        let key =
            std::env::var("TABLEX_SSH_KEY").unwrap_or_else(|_| "/tmp/tablex-ssh/id_ed25519".into());
        if !std::path::Path::new(&key).exists() {
            return;
        }

        let mut ok = ConnectionConfig::new("pg-ssh", EngineKind::Postgres);
        // Prefer an internal-only DB address (docker bridge). Fall back to localhost.
        ok.host = std::env::var("TABLEX_SSH_PG_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        ok.port = std::env::var("TABLEX_SSH_PG_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(5432);
        ok.username = "postgres".into();
        ok.password = "postgres".into();
        ok.database = "tablex_test".into();
        ok.ssl_mode = SslMode::Disable;
        ok.over_ssh = true;
        ok.ssh_host = "127.0.0.1".into();
        ok.ssh_port = std::env::var("TABLEX_SSH_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(2200);
        ok.ssh_user = "jump".into();
        ok.ssh_auth = SshAuthMethod::PrivateKey;
        ok.ssh_private_key = key;

        match connect(&ok).await {
            Ok(session) => {
                let schemas = session.list_schemas().await.unwrap();
                assert!(!schemas.is_empty());
            }
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) if err.to_string().to_ascii_lowercase().contains("ssh:") => {
                let display = format_connect_error(err.to_string());
                assert!(display.title.contains("SSH") || display.detail.contains("SSH"));
                return;
            }
            Err(err) => panic!("unexpected ssh/pg failure: {err}"),
        }

        let mut bad = ok.clone();
        bad.ssh_auth = SshAuthMethod::Password;
        bad.ssh_password = "not-the-password".into();
        match connect(&bad).await {
            Err(err) => {
                let display = format_connect_error(err.to_string());
                assert_eq!(display.title, "SSH authentication failed");
            }
            Ok(_) => panic!("bad ssh password must fail"),
        }

        // Password auth success path when the bastion allows it.
        let mut pass_ok = ok.clone();
        pass_ok.ssh_auth = SshAuthMethod::Password;
        pass_ok.ssh_password =
            std::env::var("TABLEX_SSH_PASSWORD").unwrap_or_else(|_| "jump-pass".into());
        match connect(&pass_ok).await {
            Ok(_) => {}
            Err(err) if err.to_string().to_ascii_lowercase().contains("ssh:") => {}
            Err(err) => panic!("ssh password auth should work: {err}"),
        }
    }

    #[tokio::test]
    async fn postgres_verify_full_fails_clearly_on_self_signed_when_available() {
        // Optional: TABLEX_PG_SSL_HOST points at a TLS Postgres with a self-signed cert.
        let Ok(host) = std::env::var("TABLEX_PG_SSL_HOST") else {
            return;
        };
        let mut cfg = ConnectionConfig::new("pg-ssl", EngineKind::Postgres);
        cfg.host = host;
        cfg.port = std::env::var("TABLEX_PG_SSL_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(5432);
        cfg.username = "postgres".into();
        cfg.password = std::env::var("TABLEX_PG_PASSWORD").unwrap_or_else(|_| "postgres".into());
        cfg.database = "tablex_test".into();
        cfg.ssl_mode = SslMode::VerifyFull;
        match connect(&cfg).await {
            Err(err) => {
                let display = format_connect_error(err.to_string());
                assert_eq!(display.title, "TLS / SSL error");
            }
            Ok(_) => panic!("verify-full against self-signed must fail without CA"),
        }
        if let Ok(ca) = std::env::var("TABLEX_PG_SSL_CA") {
            cfg.ssl_ca = ca;
            connect(&cfg)
                .await
                .expect("verify-full should succeed with CA");
        }
    }

    fn first_text(outcome: &tablex_core::StatementOutcome) -> String {
        outcome
            .result
            .as_ref()
            .and_then(|set| set.rows.first())
            .and_then(|row| row.first())
            .map(|cell| cell.display().to_string())
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn postgres_search_path_follows_the_sidebar_schema() {
        let mut ok = ConnectionConfig::new("pg-schema", EngineKind::Postgres);
        ok.host = std::env::var("TABLEX_PG_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        ok.port = std::env::var("TABLEX_PG_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(5432);
        ok.username = std::env::var("TABLEX_PG_USER").unwrap_or_else(|_| "postgres".into());
        ok.password = std::env::var("TABLEX_PG_PASSWORD").unwrap_or_else(|_| "postgres".into());
        ok.database = std::env::var("TABLEX_PG_DB").unwrap_or_else(|_| "tablex_test".into());
        ok.ssl_mode = SslMode::Disable;
        let session = match connect(&ok).await {
            Ok(session) => session,
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => {
                let msg = err.to_string().to_ascii_lowercase();
                if msg.contains("does not exist")
                    || msg.contains("password authentication failed")
                    || msg.contains("operation not permitted")
                {
                    eprintln!("skipping postgres search_path test: {err}");
                    return;
                }
                panic!("expected postgres login to succeed: {err}");
            }
        };
        let schemas = session.list_schemas().await.expect("schemas");
        assert!(
            schemas.iter().any(|schema| schema.name == "public")
                || schemas
                    .iter()
                    .any(|schema| schema.name == "information_schema"),
            "information_schema.schemata should list user or catalog schemas, got {schemas:?}"
        );
        if session
            .execute("CREATE SCHEMA IF NOT EXISTS tablex_sidebar_b", 1)
            .await
            .is_err()
        {
            return;
        }
        session
            .set_default_schema("tablex_sidebar_b")
            .await
            .expect("set search_path");
        let current = session
            .execute("SELECT current_schema()", 1)
            .await
            .expect("current_schema");
        assert_eq!(first_text(&current), "tablex_sidebar_b");
        let again = session
            .execute("SELECT current_schema()", 1)
            .await
            .expect("current_schema on a fresh pool connection");
        assert_eq!(first_text(&again), "tablex_sidebar_b");
    }

    #[tokio::test]
    async fn mysql_use_switches_the_sidebar_database() {
        let mut ok = ConnectionConfig::new("my-schema", EngineKind::Mysql);
        ok.host = "127.0.0.1".into();
        ok.port = 3306;
        ok.username = "tablex".into();
        ok.password = std::env::var("TABLEX_MYSQL_PASSWORD").unwrap_or_else(|_| "tablex".into());
        ok.database = "tablex_test".into();
        ok.ssl_mode = SslMode::Disable;
        let session = match connect(&ok).await {
            Ok(session) => session,
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => panic!("expected mysql login to succeed: {err}"),
        };
        let schemas = session.list_schemas().await.expect("databases");
        assert!(
            schemas.len() >= 2
                || schemas
                    .iter()
                    .any(|schema| schema.name == "information_schema"),
            "expected databases from information_schema.schemata, got {schemas:?}"
        );
        let created_a = session
            .execute("CREATE DATABASE IF NOT EXISTS tablex_sidebar_a", 1)
            .await;
        let created_b = session
            .execute("CREATE DATABASE IF NOT EXISTS tablex_sidebar_b", 1)
            .await;
        if created_a.is_err() || created_b.is_err() {
            return;
        }
        session
            .set_default_schema("tablex_sidebar_b")
            .await
            .expect("USE");
        let current = session
            .execute("SELECT DATABASE()", 1)
            .await
            .expect("database");
        assert_eq!(
            first_text(&current).to_ascii_lowercase(),
            "tablex_sidebar_b"
        );
        let again = session
            .execute("SELECT DATABASE()", 1)
            .await
            .expect("database on a fresh pool connection");
        assert_eq!(first_text(&again).to_ascii_lowercase(), "tablex_sidebar_b");
    }
}
