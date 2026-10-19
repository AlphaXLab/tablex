//! Shared types for TableX: saved connections, the driver contract, and result grids.
//!
//! This crate has no UI and no database drivers. The egui shell and the sqlx
//! backends both depend on it, so neither leaks into the other.

#![forbid(unsafe_code)]

mod config;
mod driver;
mod error;
mod quote;
mod result;
mod store;
mod url;

pub use config::{ConnectionConfig, EngineKind, Environment, SslMode};
pub use driver::DatabaseSession;
pub use error::{redact_secret, Error, Result};
pub use quote::{qualified_name, quote_ident, select_page_sql};
pub use result::{
    CellValue, ColumnInfo, RelationInfo, RelationKind, ResultSet, SchemaInfo, StatementOutcome,
};
pub use store::{default_store_path, demo_database_path, ConnectionStore, ThemePreference};
pub use url::parse_connection_url;
