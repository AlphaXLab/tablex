//! Shared types for TableX: saved connections, the driver contract, and result grids.
//!
//! This crate has no UI and no database drivers. The egui shell and the sqlx
//! backends both depend on it, so neither leaks into the other.

#![forbid(unsafe_code)]

mod config;
mod driver;
mod error;
mod import;
mod import_csv;
mod import_files;
mod import_out;
mod import_plan;
mod quote;
mod result;
mod secrets;
mod store;
mod url;

pub use config::{
    ConnectionConfig, EngineKind, Environment, PasswordStorage, SshAuthMethod, SslMode, StatusColor,
};
pub use driver::{BatchCursor, DatabaseSession, ImportTxn, ResultBatch};
pub use error::{format_connect_error, redact_secret, ConnectErrorDisplay, Error, Result};
pub use import::{
    detect_delimiter, parse_delimited, read_delimited_file, read_delimited_file_with, script_for,
    sheet_from_cells, split_sql_dump, split_sql_dump_for, split_statements, split_statements_for,
    ImportScript, ParsedSheet, SourceKind, SqlPiece, TableMapping,
};
pub use import_csv::{parse_csv_text, CsvReader};
pub use import_files::{excel_sheet_names, preview_source, FileCursor};
pub use import_out::{
    default_output_name, excel_export, excel_export_sheets, import_jobs_dir, load_import_job,
    output_file_name, save_import_job,
    FileSink, ImportJobDocument, OutputFormat, SavedImportSource, SavedTarget,
};
pub use import_plan::{
    action_setup_sql, create_table_sql, ddl_inside_transaction, dropped_column_message,
    implicit_commit_statement, infer_column_type, insert_sql, map_column_type, match_table_name,
    name_for_new_table, page_query_sql, page_table_sql, plan_columns, preserve_or_map,
    preview_query_sql, preview_table_sql, sql_literal, stream_table_sql, strip_sql, text_fallback,
    truncate_table_sql, ColumnMapEntry, ColumnPlan, CsvOptions, ImportAction, ImportRunStatus,
    ImportSourceReport, ImportSourceSpec, SourceRef, IMPORT_BATCH_ROWS, IMPORT_INFER_ROWS,
    IMPORT_PREVIEW_ROWS,
};
pub use quote::{qualified_name, quote_ident, select_page_sql, session_schema_sql};
pub use secrets::{delete_connection_secrets, hydrate_connection, sync_keychain};
pub use url::parse_connection_url;
pub use result::{
    CellValue, ColumnInfo, RelationInfo, RelationKind, ResultSet, SchemaInfo, StatementOutcome,
};
pub use store::{
    default_store_path, demo_database_path, ConnectionStore, SavedHistoryEntry, SavedPane,
    SavedQuery, SavedTab, SavedWorkspace, ThemePreference,
};
