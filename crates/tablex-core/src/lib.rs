//! Shared types for TableX: saved connections, the driver contract, and result grids.
//!
//! This crate has no UI and no database drivers. The egui shell and the sqlx
//! backends both depend on it, so neither leaks into the other.

#![forbid(unsafe_code)]

mod config;
mod driver;
mod error;
mod import;
mod quote;
mod result;
mod store;
mod url;

pub use config::{
    ConnectionConfig, EngineKind, Environment, PasswordStorage, SshAuthMethod, SslMode,
    StatusColor,
};
pub use driver::DatabaseSession;
pub use error::{format_connect_error, redact_secret, ConnectErrorDisplay, Error, Result};
pub use import::{
    detect_delimiter, parse_delimited, read_delimited_file, script_for, sheet_from_cells,
    split_sql_dump, split_statements, ImportAction, ImportScript, ParsedSheet, SourceKind, SqlPiece,
    TableMapping, IMPORT_ROW_CAP,
};
pub use quote::{qualified_name, quote_ident, select_page_sql};
pub use result::{
    CellValue, ColumnInfo, RelationInfo, RelationKind, ResultSet, SchemaInfo, StatementOutcome,
};
pub use store::{default_store_path, demo_database_path, ConnectionStore, ThemePreference};
pub use url::parse_connection_url;
