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
