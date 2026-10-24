//! sqlx sessions behind [`tablex_core::DatabaseSession`].
//!
//! Database I/O is async. Callers (the engine crate) run it on a Tokio runtime
//! that is not the UI thread.

#![forbid(unsafe_code)]

mod decode;
mod demo;
mod exec;
mod mysql;
mod postgres;
mod sqlite;

use std::sync::Arc;

use tablex_core::{ConnectionConfig, DatabaseSession, EngineKind, Result};

pub use demo::seed_demo;

pub async fn connect(config: &ConnectionConfig) -> Result<Arc<dyn DatabaseSession>> {
    match config.engine {
        EngineKind::Postgres => Ok(Arc::new(postgres::PostgresSession::connect(config).await?)),
        EngineKind::Mysql => Ok(Arc::new(mysql::MysqlSession::connect(config).await?)),
        EngineKind::Sqlite => Ok(Arc::new(sqlite::SqliteSession::connect(config).await?)),
    }
}

#[cfg(test)]
mod server_tests {
    use super::*;
    use tablex_core::{format_connect_error, EngineKind, SslMode};

    fn server_up(message: &str) -> bool {
        let lower = message.to_ascii_lowercase();
        !(lower.contains("connection refused")
            || lower.contains("connect timed out")
            || lower.contains("network is unreachable")
            || lower.contains("no route to host"))
    }

    #[tokio::test]
    async fn postgres_accepts_good_credentials_and_formats_bad_ones() {
        let mut ok = ConnectionConfig::new("pg-ok", EngineKind::Postgres);
        ok.host = "127.0.0.1".into();
        ok.port = 5432;
        ok.username = "postgres".into();
        ok.password = std::env::var("TABLEX_PG_PASSWORD").unwrap_or_else(|_| "postgres".into());
        ok.database = "tablex_test".into();
        ok.ssl_mode = SslMode::Disable;

        match connect(&ok).await {
            Ok(_) => {}
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => panic!("expected postgres login to succeed: {err}"),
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
            display.detail.to_ascii_lowercase().contains("access denied")
                || display
                    .detail
                    .to_ascii_lowercase()
                    .contains("authentication"),
            "detail={}",
            display.detail
        );
        assert!(!display.detail.contains("at line"));
    }
}
