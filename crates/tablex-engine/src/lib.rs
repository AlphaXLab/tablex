//! Background database engine.
//!
//! [`EngineHandle`] stays on the UI thread: it only enqueues jobs and polls
//! events. SQL runs on a dedicated Tokio runtime so a query cannot block
//! painting. Results come back through [`EngineHandle::drain`].

#![forbid(unsafe_code)]

mod backup;
mod import_run;

#[cfg(test)]
mod import_tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use tablex_core::{
    preview_query_sql, preview_table_sql, CellValue, ConnectionConfig, CsvOptions, DatabaseSession,
    EngineKind, ImportSourceReport, ImportSourceSpec, ImportTxn, ParsedSheet, RelationInfo,
    SchemaInfo, StatementOutcome, IMPORT_PREVIEW_ROWS,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use uuid::Uuid;

#[derive(Debug)]
pub enum EngineEvent {
    Connected {
        connection_id: Uuid,
        schemas: Vec<SchemaInfo>,
        databases: Vec<String>,
        active_database: Option<String>,
        elapsed_ms: u128,
        /// Short server version, such as `8.0.42` or `3.46.1`.
        server_version: Option<String>,
        /// TLS protocol when the session is encrypted, such as `TLSv1.3`.
        tls_version: Option<String>,
        /// Metadata statements run while opening the session, in order.
        startup_sql: Vec<String>,
    },
    DatabaseSwitched {
        connection_id: Uuid,
        database: String,
        schemas: Vec<SchemaInfo>,
        databases: Vec<String>,
        elapsed_ms: u128,
    },
    ConnectFailed {
        connection_id: Uuid,
        message: String,
    },
    /// Result of a dialog "Test" that does not keep the session open.
    TestFinished {
        connection_id: Uuid,
        ok: bool,
        message: String,
        elapsed_ms: u128,
    },
    Disconnected {
        connection_id: Uuid,
    },
    Schemas {
        connection_id: Uuid,
        schemas: Vec<SchemaInfo>,
        databases: Vec<String>,
    },
    Relations {
        connection_id: Uuid,
        schema: String,
        relations: Vec<RelationInfo>,
    },
    Failed {
        connection_id: Uuid,
        schema: Option<String>,
        message: String,
    },
    QueryFinished {
        request_id: u64,
        outcome: StatementOutcome,
        elapsed_ms: u128,
    },
    QueryFailed {
        request_id: u64,
        message: String,
    },
    ImportReady {
        request_id: u64,
        sheets: Vec<ParsedSheet>,
    },
    ImportProgress {
        request_id: u64,
        source_index: usize,
        status: tablex_core::ImportRunStatus,
        rows_read: u64,
        rows_written: u64,
        message: String,
    },
    ImportFinished {
        request_id: u64,
        statements: usize,
        elapsed_ms: u128,
        per_source: Vec<ImportSourceReport>,
    },
    ImportFailed {
        request_id: u64,
        message: String,
    },
    /// Columns of one target table, for the column-map dialog.
    TableDescribed {
        request_id: u64,
        connection_id: Uuid,
        schema: String,
        table: String,
        columns: Vec<tablex_core::ColumnInfo>,
    },
    BackupFinished {
        connection_id: Uuid,
        path: String,
        bytes: u64,
        method: String,
    },
    BackupFailed {
        connection_id: Uuid,
        message: String,
    },
    RestoreFinished {
        connection_id: Uuid,
        message: String,
    },
    RestoreFailed {
        connection_id: Uuid,
        message: String,
    },
}

enum Job {
    Connect {
        config: ConnectionConfig,
        seed_demo: bool,
    },
    TestConnect {
        config: ConnectionConfig,
    },
    Disconnect {
        connection_id: Uuid,
    },
    RefreshSchemas {
        connection_id: Uuid,
    },
    SetSchema {
        connection_id: Uuid,
        schema: String,
    },
    SwitchDatabase {
        config: ConnectionConfig,
        database: String,
    },
    ListRelations {
        connection_id: Uuid,
        schema: String,
    },
    FetchTable {
        request_id: u64,
        connection_id: Uuid,
        schema: String,
        table: String,
        limit: u64,
        offset: u64,
    },
    Execute {
        request_id: u64,
        connection_id: Uuid,
        sql: String,
        max_rows: u64,
        read_only: bool,
    },
    ExecuteTransaction {
        request_id: u64,
        connection_id: Uuid,
        statements: Vec<String>,
    },
    PreviewCsv {
        request_id: u64,
        paths: Vec<String>,
        options: CsvOptions,
    },
    PreviewSources {
        request_id: u64,
        sources: Vec<tablex_core::SourceRef>,
        options: CsvOptions,
    },
    PreviewQuery {
        request_id: u64,
        connection_id: Uuid,
        sql: String,
        label: String,
    },
    PreviewTables {
        request_id: u64,
        connection_id: Uuid,
        tables: Vec<(String, String)>,
    },
    RunScript {
        request_id: u64,
        connection_id: Uuid,
        statements: Vec<String>,
    },
    RunImport {
        job: import_run::ImportJob,
    },
    CancelImport {
        request_id: u64,
    },
    DescribeTable {
        request_id: u64,
        connection_id: Uuid,
        schema: String,
        table: String,
    },
    CancelQuery {
        connection_id: Uuid,
    },
    BackupDatabase {
        config: ConnectionConfig,
        path: std::path::PathBuf,
    },
    RestoreDatabase {
        config: ConnectionConfig,
        path: std::path::PathBuf,
    },
}

pub struct EngineHandle {
    tx: Option<UnboundedSender<Job>>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
    thread: Option<JoinHandle<()>>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
}

impl EngineHandle {
    pub fn spawn() -> Self {
        let (tx, rx) = unbounded_channel();
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_worker = Arc::clone(&events);
        let cancels = Arc::new(Mutex::new(HashMap::new()));
        let cancels_worker = Arc::clone(&cancels);
        let thread = thread::Builder::new()
            .name("tablex-db".into())
            .spawn(move || worker(rx, events_worker, cancels_worker))
            .expect("spawn tablex database thread");
        Self {
            tx: Some(tx),
            events,
            thread: Some(thread),
            cancels,
        }
    }

    pub fn connect(&self, config: ConnectionConfig) {
        self.send(Job::Connect {
            config,
            seed_demo: false,
        });
    }

    /// Open a session just long enough to prove credentials, then drop it.
    pub fn test_connect(&self, config: ConnectionConfig) {
        self.send(Job::TestConnect { config });
    }

    pub fn open_demo(&self, config: ConnectionConfig) {
        self.send(Job::Connect {
            config,
            seed_demo: true,
        });
    }

    pub fn disconnect(&self, connection_id: Uuid) {
        self.send(Job::Disconnect { connection_id });
    }

    pub fn refresh_schemas(&self, connection_id: Uuid) {
        self.send(Job::RefreshSchemas { connection_id });
    }

    /// Remember the sidebar schema and apply it to later unqualified SQL.
    pub fn set_schema(&self, connection_id: Uuid, schema: impl Into<String>) {
        self.send(Job::SetSchema {
            connection_id,
            schema: schema.into(),
        });
    }

    /// Reconnect an existing connection to a different database on the same server.
    pub fn switch_database(&self, config: ConnectionConfig, database: impl Into<String>) {
        self.send(Job::SwitchDatabase {
            config,
            database: database.into(),
        });
    }

    /// Back up a server database (PostgreSQL, MySQL/MariaDB, SQL Server) to a SQL file.
    pub fn backup_database(&self, config: ConnectionConfig, path: std::path::PathBuf) {
        self.send(Job::BackupDatabase { config, path });
    }

    /// Restore a server database (PostgreSQL, MySQL/MariaDB, SQL Server) from a SQL file.
    pub fn restore_database(&self, config: ConnectionConfig, path: std::path::PathBuf) {
        self.send(Job::RestoreDatabase { config, path });
    }

    pub fn list_relations(&self, connection_id: Uuid, schema: impl Into<String>) {
        self.send(Job::ListRelations {
            connection_id,
            schema: schema.into(),
        });
    }

    pub fn fetch_table(
        &self,
        request_id: u64,
        connection_id: Uuid,
        schema: impl Into<String>,
        table: impl Into<String>,
        limit: u64,
        offset: u64,
    ) {
        self.send(Job::FetchTable {
            request_id,
            connection_id,
            schema: schema.into(),
            table: table.into(),
            limit,
            offset,
        });
    }

    pub fn execute(
        &self,
        request_id: u64,
        connection_id: Uuid,
        sql: impl Into<String>,
        max_rows: u64,
    ) {
        self.send(Job::Execute {
            request_id,
            connection_id,
            sql: sql.into(),
            max_rows,
            read_only: false,
        });
    }

    pub fn execute_read_only(
        &self,
        request_id: u64,
        connection_id: Uuid,
        sql: impl Into<String>,
        max_rows: u64,
    ) {
        self.send(Job::Execute {
            request_id,
            connection_id,
            sql: sql.into(),
            max_rows,
            read_only: true,
        });
    }

    /// Run `statements` sequentially inside a single database transaction.
    /// Rolls back immediately on the first error; commits only if every statement succeeds.
    pub fn execute_transaction(
        &self,
        request_id: u64,
        connection_id: Uuid,
        statements: Vec<String>,
    ) {
        self.send(Job::ExecuteTransaction {
            request_id,
            connection_id,
            statements,
        });
    }

    pub fn preview_csv(
        &self,
        request_id: u64,
        paths: Vec<String>,
        delimiter: Option<u8>,
        has_header: bool,
    ) {
        let mut options = CsvOptions::default();
        options.delimiter = delimiter;
        options.has_header = has_header;
        self.preview_csv_with(request_id, paths, options);
    }

    pub fn preview_csv_with(&self, request_id: u64, paths: Vec<String>, options: CsvOptions) {
        self.send(Job::PreviewCsv {
            request_id,
            paths,
            options,
        });
    }

    pub fn preview_sources(
        &self,
        request_id: u64,
        sources: Vec<tablex_core::SourceRef>,
        options: CsvOptions,
    ) {
        self.send(Job::PreviewSources {
            request_id,
            sources,
            options,
        });
    }

    pub fn preview_query(
        &self,
        request_id: u64,
        connection_id: Uuid,
        sql: impl Into<String>,
        label: impl Into<String>,
    ) {
        self.send(Job::PreviewQuery {
            request_id,
            connection_id,
            sql: sql.into(),
            label: label.into(),
        });
    }

    pub fn preview_tables(
        &self,
        request_id: u64,
        connection_id: Uuid,
        tables: Vec<(String, String)>,
    ) {
        self.send(Job::PreviewTables {
            request_id,
            connection_id,
            tables,
        });
    }

    pub fn run_script(&self, request_id: u64, connection_id: Uuid, statements: Vec<String>) {
        self.send(Job::RunScript {
            request_id,
            connection_id,
            statements,
        });
    }

    pub fn run_import(
        &self,
        request_id: u64,
        target_connection_id: Uuid,
        schema: impl Into<String>,
        sources: Vec<ImportSourceSpec>,
        rollback_on_error: bool,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.cancels.lock() {
            guard.insert(request_id, Arc::clone(&cancel));
        }
        self.send(Job::RunImport {
            job: import_run::ImportJob {
                request_id,
                target_connection_id,
                schema: schema.into(),
                sources,
                rollback_on_error,
                cancel,
                files: None,
            },
        });
    }

    pub fn run_export_files(
        &self,
        request_id: u64,
        format: tablex_core::OutputFormat,
        directory: impl Into<String>,
        sql_engine: tablex_core::EngineKind,
        sources: Vec<ImportSourceSpec>,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.cancels.lock() {
            guard.insert(request_id, Arc::clone(&cancel));
        }
        self.send(Job::RunImport {
            job: import_run::ImportJob {
                request_id,
                target_connection_id: Uuid::nil(),
                schema: String::new(),
                sources,
                rollback_on_error: false,
                cancel,
                files: Some(import_run::FileTarget {
                    format,
                    directory: directory.into(),
                    sql_engine,
                }),
            },
        });
    }

    pub fn describe_table(
        &self,
        request_id: u64,
        connection_id: Uuid,
        schema: impl Into<String>,
        table: impl Into<String>,
    ) {
        self.send(Job::DescribeTable {
            request_id,
            connection_id,
            schema: schema.into(),
            table: table.into(),
        });
    }

    /// Stop statements the session is running. The UI drops late results itself.
    pub fn cancel_query(&self, connection_id: Uuid) {
        self.send(Job::CancelQuery { connection_id });
    }

    pub fn cancel_import(&self, request_id: u64) {
        if let Ok(guard) = self.cancels.lock() {
            if let Some(flag) = guard.get(&request_id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
        self.send(Job::CancelImport { request_id });
    }

    pub fn drain(&self) -> Vec<EngineEvent> {
        let mut guard = match self.events.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        std::mem::take(&mut *guard)
    }

    fn send(&self, job: Job) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(job);
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn worker(
    mut rx: UnboundedReceiver<Job>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("tablex-tokio")
        .build()
        .expect("tokio runtime");
    let sessions: Arc<tokio::sync::Mutex<HashMap<Uuid, Arc<dyn DatabaseSession>>>> =
        Arc::new(tokio::sync::Mutex::new(HashMap::new()));
    // BEGIN/COMMIT from the SQL dump (and the editor) must share one connection.
    // Each pooled `execute` would otherwise open a different connection, so the
    // COMMIT never sees the INSERT.
    let transactions: Arc<Mutex<HashMap<Uuid, Box<dyn ImportTxn>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    runtime.block_on(async move {
        let mut conn_queues: HashMap<Uuid, UnboundedSender<Job>> = HashMap::new();
        while let Some(job) = rx.recv().await {
            let serialized_conn = match &job {
                Job::Execute { connection_id, .. }
                | Job::ExecuteTransaction { connection_id, .. }
                | Job::SetSchema { connection_id, .. }
                | Job::Disconnect { connection_id } => Some(*connection_id),
                _ => None,
            };
            let is_disconnect = matches!(job, Job::Disconnect { .. });

            if let Some(conn_id) = serialized_conn {
                let tx = conn_queues.entry(conn_id).or_insert_with(|| {
                    let (q_tx, mut q_rx) = unbounded_channel::<Job>();
                    let sessions = Arc::clone(&sessions);
                    let events = Arc::clone(&events);
                    let cancels = Arc::clone(&cancels);
                    let transactions = Arc::clone(&transactions);
                    tokio::spawn(async move {
                        while let Some(queued_job) = q_rx.recv().await {
                            dispatch(
                                queued_job,
                                Arc::clone(&sessions),
                                Arc::clone(&events),
                                Arc::clone(&cancels),
                                Arc::clone(&transactions),
                            )
                            .await;
                        }
                    });
                    q_tx
                });
                let _ = tx.send(job);
                if is_disconnect {
                    conn_queues.remove(&conn_id);
                }
            } else {
                let sessions = Arc::clone(&sessions);
                let events = Arc::clone(&events);
                let cancels = Arc::clone(&cancels);
                let transactions = Arc::clone(&transactions);
                tokio::spawn(async move {
                    dispatch(job, sessions, events, cancels, transactions).await;
                });
            }
        }
    });
}

/// Create a self-contained SQLite backup via `VACUUM INTO`, capturing all committed WAL frames.
/// If `to` ends with `.gz`, the backup is gzip-compressed.
pub fn backup_sqlite_file(from: &std::path::Path, to: &std::path::Path) -> tablex_core::Result<u64> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| tablex_core::Error::msg(format!("runtime init failed: {err}")))?;
    if to.extension().is_some_and(|e| e.eq_ignore_ascii_case("gz")) {
        let tmp = std::env::temp_dir().join(format!("tablex-sqlite-{}.bak", uuid::Uuid::new_v4()));
        let res = runtime.block_on(tablex_drivers::backup_sqlite(from, &tmp));
        let out = res.and_then(|_| backup::gzip_file(&tmp, to));
        let _ = std::fs::remove_file(&tmp);
        return out;
    }
    runtime.block_on(tablex_drivers::backup_sqlite(from, to))
}

/// Restore a SQLite backup (plain or `.gz`) to `db`.
pub fn restore_sqlite_file(from: &std::path::Path, db: &std::path::Path) -> tablex_core::Result<u64> {
    if from.extension().is_some_and(|e| e.eq_ignore_ascii_case("gz")) {
        return backup::gunzip_file(from, db);
    }
    std::fs::copy(from, db).map_err(|err| tablex_core::Error::msg(format!("{err}")))
}

pub fn schema_list_sql(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Sqlite => "PRAGMA database_list",
        EngineKind::Mysql => {
            "SELECT schema_name AS name FROM information_schema.schemata ORDER BY schema_name"
        }
        EngineKind::Postgres => {
            "SELECT schema_name AS name FROM information_schema.schemata ORDER BY schema_name"
        }
        EngineKind::SqlServer => "SELECT name FROM sys.schemas ORDER BY name",
        EngineKind::Redis => "PING",
    }
}

fn version_sql(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Sqlite => "SELECT sqlite_version()",
        EngineKind::Mysql => "SELECT VERSION()",
        EngineKind::Postgres => "SELECT current_setting('server_version')",
        EngineKind::SqlServer => "SELECT @@VERSION",
        EngineKind::Redis => "INFO server",
    }
}

fn tls_sql(engine: EngineKind) -> Option<&'static str> {
    match engine {
        EngineKind::Sqlite | EngineKind::Redis | EngineKind::SqlServer => None,
        EngineKind::Mysql => Some("SHOW STATUS LIKE 'Ssl_version'"),
        EngineKind::Postgres => {
            Some("SELECT version FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
        }
    }
}

fn effective_database(config: &ConnectionConfig) -> Option<String> {
    let trimmed = config.database.trim();
    match config.engine {
        EngineKind::Postgres => Some(if trimmed.is_empty() {
            "postgres".to_string()
        } else {
            trimmed.to_string()
        }),
        EngineKind::SqlServer => Some(if trimmed.is_empty() {
            "master".to_string()
        } else {
            trimmed.to_string()
        }),
        _ => (!trimmed.is_empty()).then(|| trimmed.to_string()),
    }
}

fn startup_statements(engine: EngineKind) -> Vec<String> {
    let mut sql = vec![
        schema_list_sql(engine).to_string(),
        version_sql(engine).to_string(),
    ];
    if let Some(tls) = tls_sql(engine) {
        sql.push(tls.to_string());
    }
    sql
}

async fn connection_banner(session: &dyn DatabaseSession) -> (Option<String>, Option<String>) {
    let version_sql = version_sql(session.engine());
    let server_version = scalar(session, version_sql)
        .await
        .map(|raw| shorten_version(&raw));
    let tls_sql = tls_sql(session.engine());
    let tls_version = match tls_sql {
        Some(sql) => scalar(session, sql).await.and_then(|raw| {
            let text = raw.trim();
            if text.is_empty()
                || text == "0"
                || text.eq_ignore_ascii_case("off")
                || text.eq_ignore_ascii_case("ssl_version")
            {
                None
            } else {
                Some(text.to_string())
            }
        }),
        None => None,
    };
    (server_version, tls_version)
}

async fn scalar(session: &dyn DatabaseSession, sql: &str) -> Option<String> {
    let outcome = session.execute(sql, 1).await.ok()?;
    let row = outcome.result?.rows.into_iter().next()?;
    row.into_iter().rev().find_map(|cell| match cell {
        CellValue::Text(text) => {
            let text = text.trim().to_string();
            if text.is_empty() {
                None
            } else {
                Some(text)
            }
        }
        CellValue::Null => None,
    })
}

fn shorten_version(raw: &str) -> String {
    let raw = raw.trim();
    raw.split(|c: char| c == '-' || c.is_whitespace())
        .next()
        .unwrap_or(raw)
        .to_string()
}

async fn dispatch(
    job: Job,
    sessions: Arc<tokio::sync::Mutex<HashMap<Uuid, Arc<dyn DatabaseSession>>>>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
    transactions: Arc<Mutex<HashMap<Uuid, Box<dyn ImportTxn>>>>,
) {
    match job {
        Job::Connect { config, seed_demo } => {
            let started = Instant::now();
            let connection_id = config.id;
            let active_database = effective_database(&config);
            let opened = async {
                let session = tablex_drivers::connect(&config).await?;
                if seed_demo {
                    tablex_drivers::seed_demo(session.as_ref()).await?;
                }
                let schemas = session.list_schemas().await?;
                let databases = session.list_databases().await.unwrap_or_default();
                let (server_version, tls_version) = connection_banner(session.as_ref()).await;
                let startup_sql = startup_statements(session.engine());
                Ok::<_, tablex_core::Error>((
                    session,
                    schemas,
                    databases,
                    server_version,
                    tls_version,
                    startup_sql,
                ))
            }
            .await;
            match opened {
                Ok((session, schemas, databases, server_version, tls_version, startup_sql)) => {
                    sessions.lock().await.insert(connection_id, session);
                    push(
                        &events,
                        EngineEvent::Connected {
                            connection_id,
                            schemas,
                            databases,
                            active_database,
                            elapsed_ms: started.elapsed().as_millis(),
                            server_version,
                            tls_version,
                            startup_sql,
                        },
                    );
                }
                Err(err) => {
                    let display = tablex_core::format_connect_error(err.to_string());
                    push(
                        &events,
                        EngineEvent::ConnectFailed {
                            connection_id,
                            message: display.detail,
                        },
                    );
                }
            }
        }
        Job::TestConnect { config } => {
            let started = Instant::now();
            let connection_id = config.id;
            let result = tablex_drivers::connect(&config).await;
            let elapsed_ms = started.elapsed().as_millis();
            match result {
                Ok(_session) => {
                    // Drop the session immediately — Test must not leave it open.
                    push(
                        &events,
                        EngineEvent::TestFinished {
                            connection_id,
                            ok: true,
                            message: format!("Connected successfully in {elapsed_ms} ms"),
                            elapsed_ms,
                        },
                    );
                }
                Err(err) => {
                    let display = tablex_core::format_connect_error(err.to_string());
                    push(
                        &events,
                        EngineEvent::TestFinished {
                            connection_id,
                            ok: false,
                            message: display.detail,
                            elapsed_ms,
                        },
                    );
                }
            }
        }
        Job::Disconnect { connection_id } => {
            if let Ok(mut open) = transactions.lock() {
                open.remove(&connection_id);
            }
            sessions.lock().await.remove(&connection_id);
            push(&events, EngineEvent::Disconnected { connection_id });
        }
        Job::RefreshSchemas { connection_id } => match lookup(&sessions, connection_id).await {
            Ok(session) => match session.list_schemas().await {
                Ok(schemas) => {
                    let databases = session.list_databases().await.unwrap_or_default();
                    push(
                        &events,
                        EngineEvent::Schemas {
                            connection_id,
                            schemas,
                            databases,
                        },
                    );
                }
                Err(err) => push(
                    &events,
                    EngineEvent::Failed {
                        connection_id,
                        schema: None,
                        message: err.to_string(),
                    },
                ),
            },
            Err(message) => push(
                &events,
                EngineEvent::Failed {
                    connection_id,
                    schema: None,
                    message,
                },
            ),
        },
        Job::SetSchema {
            connection_id,
            schema,
        } => match lookup(&sessions, connection_id).await {
            Ok(session) => {
                if let Err(err) = session.set_default_schema(&schema).await {
                    push(
                        &events,
                        EngineEvent::Failed {
                            connection_id,
                            schema: Some(schema),
                            message: err.to_string(),
                        },
                    );
                }
            }
            Err(message) => push(
                &events,
                EngineEvent::Failed {
                    connection_id,
                    schema: Some(schema),
                    message,
                },
            ),
        },
        Job::SwitchDatabase {
            mut config,
            database,
        } => {
            let started = Instant::now();
            let connection_id = config.id;
            config.database = database.clone();
            let switched = async {
                let session = tablex_drivers::connect(&config).await?;
                let schemas = session.list_schemas().await?;
                let databases = session.list_databases().await.unwrap_or_default();
                Ok::<_, tablex_core::Error>((session, schemas, databases))
            }
            .await;
            match switched {
                Ok((session, schemas, databases)) => {
                    if let Ok(mut open) = transactions.lock() {
                        open.remove(&connection_id);
                    }
                    sessions.lock().await.insert(connection_id, session);
                    push(
                        &events,
                        EngineEvent::DatabaseSwitched {
                            connection_id,
                            database,
                            schemas,
                            databases,
                            elapsed_ms: started.elapsed().as_millis(),
                        },
                    );
                }
                Err(err) => {
                    let display = tablex_core::format_connect_error(err.to_string());
                    push(
                        &events,
                        EngineEvent::Failed {
                            connection_id,
                            schema: None,
                            message: format!("Could not switch to database {database}: {}", display.detail),
                        },
                    );
                }
            }
        }
        Job::ListRelations {
            connection_id,
            schema,
        } => match lookup(&sessions, connection_id).await {
            Ok(session) => match session.list_relations(&schema).await {
                Ok(relations) => push(
                    &events,
                    EngineEvent::Relations {
                        connection_id,
                        schema,
                        relations,
                    },
                ),
                Err(err) => push(
                    &events,
                    EngineEvent::Failed {
                        connection_id,
                        schema: Some(schema),
                        message: err.to_string(),
                    },
                ),
            },
            Err(message) => push(
                &events,
                EngineEvent::Failed {
                    connection_id,
                    schema: Some(schema),
                    message,
                },
            ),
        },
        Job::FetchTable {
            request_id,
            connection_id,
            schema,
            table,
            limit,
            offset,
        } => {
            let started = Instant::now();
            match lookup(&sessions, connection_id).await {
                Ok(session) => match session.fetch_table(&schema, &table, limit, offset).await {
                    Ok(outcome) => push_query(&events, request_id, outcome, started),
                    Err(err) => push_query_error(&events, request_id, err.to_string()),
                },
                Err(message) => push_query_error(&events, request_id, message),
            }
        }
        Job::Execute {
            request_id,
            connection_id,
            sql,
            max_rows,
            read_only,
        } => {
            let started = Instant::now();
            match lookup(&sessions, connection_id).await {
                Ok(session) => {
                    match run_execute(
                        &transactions,
                        session,
                        connection_id,
                        &sql,
                        max_rows,
                        read_only,
                    )
                    .await
                    {
                        Ok(outcome) => push_query(&events, request_id, outcome, started),
                        Err(err) => push_query_error(&events, request_id, err.to_string()),
                    }
                }
                Err(message) => push_query_error(&events, request_id, message),
            }
        }
        Job::ExecuteTransaction {
            request_id,
            connection_id,
            statements,
        } => {
            let started = Instant::now();
            match lookup(&sessions, connection_id).await {
                Ok(session) => {
                    match run_execute_transaction(session, &statements).await {
                        Ok(outcome) => push_query(&events, request_id, outcome, started),
                        Err(err) => push_query_error(&events, request_id, err.to_string()),
                    }
                }
                Err(message) => push_query_error(&events, request_id, message),
            }
        }
        Job::PreviewCsv {
            request_id,
            paths,
            options,
        } => {
            if paths.is_empty() {
                push_import_error(&events, request_id, "Add at least one CSV path".into());
                return;
            }
            let mut sheets = Vec::new();
            for path in paths {
                match tablex_core::read_delimited_file_with(std::path::Path::new(&path), &options) {
                    Ok(sheet) => sheets.push(sheet),
                    Err(err) => {
                        push_import_error(&events, request_id, format!("{path}: {err}"));
                        return;
                    }
                }
            }
            push(&events, EngineEvent::ImportReady { request_id, sheets });
        }
        Job::PreviewSources {
            request_id,
            sources,
            options,
        } => {
            if sources.is_empty() {
                push_import_error(&events, request_id, "Add at least one file".into());
                return;
            }
            let mut sheets = Vec::new();
            for source in sources {
                match tablex_core::preview_source(&source, &options) {
                    Ok(sheet) => sheets.push(sheet),
                    Err(err) => {
                        let label = source.path().unwrap_or("source");
                        push_import_error(&events, request_id, format!("{label}: {err}"));
                        return;
                    }
                }
            }
            push(&events, EngineEvent::ImportReady { request_id, sheets });
        }
        Job::PreviewQuery {
            request_id,
            connection_id,
            sql,
            label,
        } => match lookup(&sessions, connection_id).await {
            Ok(session) => {
                let limited =
                    match preview_query_sql(session.engine(), &sql, IMPORT_PREVIEW_ROWS as u64 + 1)
                    {
                        Ok(sql) => sql,
                        Err(err) => {
                            push_import_error(&events, request_id, err.to_string());
                            return;
                        }
                    };
                match session
                    .execute(&limited, IMPORT_PREVIEW_ROWS as u64 + 1)
                    .await
                {
                    Ok(outcome) => match outcome.result {
                        Some(set) => {
                            let sheet = sheet_from_result(&label, set);
                            push(
                                &events,
                                EngineEvent::ImportReady {
                                    request_id,
                                    sheets: vec![sheet],
                                },
                            );
                        }
                        None => push_import_error(
                            &events,
                            request_id,
                            "That statement did not return rows".into(),
                        ),
                    },
                    Err(err) => push_import_error(&events, request_id, err.to_string()),
                }
            }
            Err(message) => push_import_error(&events, request_id, message),
        },
        Job::PreviewTables {
            request_id,
            connection_id,
            tables,
        } => {
            if tables.is_empty() {
                push_import_error(&events, request_id, "Select at least one table".into());
                return;
            }
            match lookup(&sessions, connection_id).await {
                Ok(session) => {
                    let mut sheets = Vec::new();
                    for (schema, table) in tables {
                        let sql = match preview_table_sql(
                            session.engine(),
                            &schema,
                            &table,
                            IMPORT_PREVIEW_ROWS as u64 + 1,
                        ) {
                            Ok(sql) => sql,
                            Err(err) => {
                                push_import_error(&events, request_id, err.to_string());
                                return;
                            }
                        };
                        match session.execute(&sql, IMPORT_PREVIEW_ROWS as u64 + 1).await {
                            Ok(outcome) => {
                                let Some(set) = outcome.result else {
                                    push_import_error(
                                        &events,
                                        request_id,
                                        format!("{table} did not return rows"),
                                    );
                                    return;
                                };
                                sheets.push(sheet_from_result(&table, set));
                            }
                            Err(err) => {
                                push_import_error(&events, request_id, err.to_string());
                                return;
                            }
                        }
                    }
                    push(&events, EngineEvent::ImportReady { request_id, sheets });
                }
                Err(message) => push_import_error(&events, request_id, message),
            }
        }
        Job::RunScript {
            request_id,
            connection_id,
            statements,
        } => {
            let started = Instant::now();
            if statements.is_empty() {
                push_import_error(&events, request_id, "The script is empty".into());
                return;
            }
            match lookup(&sessions, connection_id).await {
                Ok(session) => {
                    let mut txn: Option<Box<dyn ImportTxn>> = None;
                    for (index, statement) in statements.iter().enumerate() {
                        let uncommented = strip_sql_comments(statement);
                        let first_word = uncommented
                            .trim_start()
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .find(|w| !w.is_empty())
                            .unwrap_or("");
                        if first_word.eq_ignore_ascii_case("vacuum") {
                            if let Some(mut open) = txn.take() {
                                if let Err(err) = open.commit().await {
                                    push_import_error(
                                        &events,
                                        request_id,
                                        format!("Statement {} failed: {err}", index + 1),
                                    );
                                    return;
                                }
                            }
                            if let Err(err) = session.execute(statement, 1).await {
                                push_import_error(
                                    &events,
                                    request_id,
                                    format!("Statement {} failed: {err}", index + 1),
                                );
                                return;
                            }
                            continue;
                        }
                        match transaction_op(statement) {
                            Some(TxOp::Begin) => {
                                if txn.is_none() {
                                    let mut opened = match session.begin().await {
                                        Ok(t) => t,
                                        Err(err) => {
                                            push_import_error(&events, request_id, err.to_string());
                                            return;
                                        }
                                    };
                                    if let Some(prelude) = session.connection_prelude() {
                                        if let Err(err) = opened.execute(&prelude, 1).await {
                                            let _ = opened.rollback().await;
                                            push_import_error(&events, request_id, err.to_string());
                                            return;
                                        }
                                    }
                                    txn = Some(opened);
                                }
                            }
                            Some(TxOp::Commit) => {
                                if let Some(mut open) = txn.take() {
                                    if let Err(err) = open.commit().await {
                                        push_import_error(
                                            &events,
                                            request_id,
                                            format!("Statement {} failed: {err}", index + 1),
                                        );
                                        return;
                                    }
                                }
                            }
                            Some(TxOp::Rollback) => {
                                if let Some(mut open) = txn.take() {
                                    if let Err(err) = open.rollback().await {
                                        push_import_error(
                                            &events,
                                            request_id,
                                            format!("Statement {} failed: {err}", index + 1),
                                        );
                                        return;
                                    }
                                }
                            }
                            None => {
                                if txn.is_none() {
                                    let mut opened = match session.begin().await {
                                        Ok(t) => t,
                                        Err(err) => {
                                            push_import_error(&events, request_id, err.to_string());
                                            return;
                                        }
                                    };
                                    if let Some(prelude) = session.connection_prelude() {
                                        if let Err(err) = opened.execute(&prelude, 1).await {
                                            let _ = opened.rollback().await;
                                            push_import_error(&events, request_id, err.to_string());
                                            return;
                                        }
                                    }
                                    txn = Some(opened);
                                }
                                if let Err(err) = txn.as_mut().unwrap().execute(statement, 1).await {
                                    if let Some(mut open) = txn.take() {
                                        let _ = open.rollback().await;
                                    }
                                    push_import_error(
                                        &events,
                                        request_id,
                                        format!("Statement {} failed: {err}", index + 1),
                                    );
                                    return;
                                }
                            }
                        }
                    }
                    if let Some(mut open) = txn.take() {
                        if let Err(err) = open.commit().await {
                            push_import_error(&events, request_id, err.to_string());
                            return;
                        }
                    }
                    push(
                        &events,
                        EngineEvent::ImportFinished {
                            request_id,
                            statements: statements.len(),
                            elapsed_ms: started.elapsed().as_millis(),
                            per_source: Vec::new(),
                        },
                    );
                }
                Err(message) => push_import_error(&events, request_id, message),
            }
        }
        Job::RunImport { job } => {
            let request_id = job.request_id;
            import_run::run_import(job, sessions, Arc::clone(&events)).await;
            if let Ok(mut guard) = cancels.lock() {
                guard.remove(&request_id);
            }
        }
        Job::CancelImport { request_id } => {
            if let Ok(guard) = cancels.lock() {
                if let Some(flag) = guard.get(&request_id) {
                    flag.store(true, Ordering::Relaxed);
                }
            }
        }
        Job::DescribeTable {
            request_id,
            connection_id,
            schema,
            table,
        } => match lookup(&sessions, connection_id).await {
            Ok(session) => match session.list_columns(&schema, &table).await {
                Ok(columns) => push(
                    &events,
                    EngineEvent::TableDescribed {
                        request_id,
                        connection_id,
                        schema,
                        table,
                        columns,
                    },
                ),
                Err(err) => push(
                    &events,
                    EngineEvent::Failed {
                        connection_id,
                        schema: Some(schema),
                        message: err.to_string(),
                    },
                ),
            },
            Err(message) => push(
                &events,
                EngineEvent::Failed {
                    connection_id,
                    schema: Some(schema),
                    message,
                },
            ),
        },
        Job::CancelQuery { connection_id } => {
            if let Ok(session) = lookup(&sessions, connection_id).await {
                let _ = session.cancel().await;
            }
        }
        Job::BackupDatabase { config, path } => {
            let connection_id = config.id;
            let session = lookup(&sessions, connection_id).await.ok();
            let result = backup::backup_server(&config, session.as_deref(), &path).await;
            match result {
                Ok((bytes, method)) => push(
                    &events,
                    EngineEvent::BackupFinished {
                        connection_id,
                        path: path.display().to_string(),
                        bytes,
                        method,
                    },
                ),
                Err(err) => push(
                    &events,
                    EngineEvent::BackupFailed {
                        connection_id,
                        message: err.to_string(),
                    },
                ),
            }
        }
        Job::RestoreDatabase { config, path } => {
            let connection_id = config.id;
            let session = lookup(&sessions, connection_id).await.ok();
            let result = backup::restore_server(&config, session.as_deref(), &path).await;
            match result {
                Ok(message) => push(
                    &events,
                    EngineEvent::RestoreFinished {
                        connection_id,
                        message,
                    },
                ),
                Err(err) => push(
                    &events,
                    EngineEvent::RestoreFailed {
                        connection_id,
                        message: err.to_string(),
                    },
                ),
            }
        }
    }
}

fn sheet_from_result(label: &str, set: tablex_core::ResultSet) -> ParsedSheet {
    // Keep the database's real column names. The column map matches them
    // case-insensitively, and sanitizing here would hide the source name.
    let mut columns: Vec<String> = set.columns.into_iter().map(|column| column.name).collect();
    if columns.is_empty() {
        columns.push("col_1".to_string());
    }
    let mut rows: Vec<Vec<Option<String>>> = set
        .rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|cell| match cell {
                    tablex_core::CellValue::Null => None,
                    tablex_core::CellValue::Text(text) => Some(text),
                })
                .collect()
        })
        .collect();
    let mut truncated = set.truncated;
    if rows.len() > IMPORT_PREVIEW_ROWS {
        rows.truncate(IMPORT_PREVIEW_ROWS);
        truncated = true;
    }
    ParsedSheet {
        source_label: label.to_string(),
        columns,
        rows,
        truncated,
    }
}

enum TxOp {
    Begin,
    Commit,
    Rollback,
}

/// Strip `--` line comments and `/* ... */` block comments outside quotes.
fn strip_sql_comments(sql: &str) -> String {
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    let mut out = String::with_capacity(sql.len());
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\'' || ch == '"' || ch == '`' {
            let quote = ch;
            out.push(ch);
            i += 1;
            while i < chars.len() {
                let c = chars[i];
                out.push(c);
                i += 1;
                if c == quote {
                    if chars.get(i) == Some(&quote) {
                        out.push(quote);
                        i += 1;
                        continue;
                    }
                    break;
                }
            }
            continue;
        }
        if ch == '-' && chars.get(i + 1) == Some(&'-') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            out.push(' ');
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'*') {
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
        out.push(ch);
        i += 1;
    }
    out
}

/// A statement that only controls a transaction, such as `BEGIN` or `COMMIT`.
fn transaction_op(sql: &str) -> Option<TxOp> {
    let cleaned = strip_sql_comments(sql);
    let trimmed = cleaned.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() || trimmed.contains(';') {
        return None;
    }
    let mut words = trimmed.split_whitespace();
    let first = words.next()?.to_ascii_uppercase();
    let second = words.next().map(|word| word.to_ascii_uppercase());
    if words.next().is_some() {
        return None;
    }
    let second_ok = |allowed: &[&str]| match second.as_deref() {
        None => true,
        Some(word) => allowed.contains(&word),
    };
    match first.as_str() {
        "BEGIN" if second_ok(&["TRANSACTION", "WORK", "IMMEDIATE", "DEFERRED", "EXCLUSIVE"]) => {
            Some(TxOp::Begin)
        }
        "START" if second.as_deref() == Some("TRANSACTION") => Some(TxOp::Begin),
        "COMMIT" | "END" if second_ok(&["TRANSACTION", "WORK"]) => Some(TxOp::Commit),
        "ROLLBACK" if second_ok(&["TRANSACTION", "WORK"]) => Some(TxOp::Rollback),
        _ => None,
    }
}

async fn run_execute_transaction(
    session: Arc<dyn DatabaseSession>,
    statements: &[String],
) -> tablex_core::Result<StatementOutcome> {
    if statements.is_empty() {
        return Ok(StatementOutcome::from_parts(None, 0));
    }
    let mut txn = session.begin().await?;
    if let Some(prelude) = session.connection_prelude() {
        if let Err(err) = txn.execute(&prelude, 1).await {
            let _ = txn.rollback().await;
            return Err(err);
        }
    }
    let mut total_rows: u64 = 0;
    for sql in statements {
        match txn.execute(sql, 1).await {
            Ok(outcome) => {
                total_rows = total_rows.saturating_add(outcome.rows_affected);
            }
            Err(err) => {
                let _ = txn.rollback().await;
                return Err(err);
            }
        }
    }
    txn.commit().await?;
    Ok(StatementOutcome::from_parts(None, total_rows))
}

/// Run one statement. Transaction control stays on the connection `begin` opened
/// so a later `COMMIT` applies to the statements in between.
async fn run_execute(
    transactions: &Mutex<HashMap<Uuid, Box<dyn ImportTxn>>>,
    session: Arc<dyn DatabaseSession>,
    connection_id: Uuid,
    sql: &str,
    max_rows: u64,
    read_only: bool,
) -> tablex_core::Result<StatementOutcome> {
    if read_only {
        return session.execute_read_only(sql, max_rows).await;
    }
    match transaction_op(sql) {
        Some(TxOp::Begin) => {
            let already = transactions
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .contains_key(&connection_id);
            if already {
                return Err(tablex_core::Error::msg(
                    "A transaction is already open on this connection.",
                ));
            }
            let mut txn = session.begin().await?;
            if let Some(prelude) = session.connection_prelude() {
                txn.execute(&prelude, 1).await?;
            }
            transactions
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .insert(connection_id, txn);
            Ok(StatementOutcome::from_parts(None, 0))
        }
        Some(TxOp::Commit) => {
            let open = transactions
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .remove(&connection_id);
            if let Some(mut txn) = open {
                txn.commit().await?;
                Ok(StatementOutcome::from_parts(None, 0))
            } else {
                session.execute(sql, max_rows).await
            }
        }
        Some(TxOp::Rollback) => {
            let open = transactions
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .remove(&connection_id);
            if let Some(mut txn) = open {
                txn.rollback().await?;
                Ok(StatementOutcome::from_parts(None, 0))
            } else {
                session.execute(sql, max_rows).await
            }
        }
        None => {
            let open = transactions
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .remove(&connection_id);
            if let Some(mut txn) = open {
                let outcome = txn.execute(sql, max_rows).await;
                transactions
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .insert(connection_id, txn);
                outcome
            } else {
                session.execute(sql, max_rows).await
            }
        }
    }
}

pub(crate) async fn lookup(
    sessions: &tokio::sync::Mutex<HashMap<Uuid, Arc<dyn DatabaseSession>>>,
    connection_id: Uuid,
) -> std::result::Result<Arc<dyn DatabaseSession>, String> {
    sessions
        .lock()
        .await
        .get(&connection_id)
        .cloned()
        .ok_or_else(|| "not connected".to_string())
}

pub(crate) fn push(events: &Mutex<Vec<EngineEvent>>, event: EngineEvent) {
    let mut guard = match events.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.push(event);
}

fn push_query(
    events: &Mutex<Vec<EngineEvent>>,
    request_id: u64,
    outcome: StatementOutcome,
    started: Instant,
) {
    push(
        events,
        EngineEvent::QueryFinished {
            request_id,
            outcome,
            elapsed_ms: started.elapsed().as_millis(),
        },
    );
}

fn push_query_error(events: &Mutex<Vec<EngineEvent>>, request_id: u64, message: String) {
    push(
        events,
        EngineEvent::QueryFailed {
            request_id,
            message,
        },
    );
}

fn push_import_error(events: &Mutex<Vec<EngineEvent>>, request_id: u64, message: String) {
    push(
        events,
        EngineEvent::ImportFailed {
            request_id,
            message,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tablex_core::{CellValue, RelationKind};

    fn wait_until(
        engine: &EngineHandle,
        timeout: Duration,
        mut pred: impl FnMut(&EngineEvent) -> bool,
    ) -> EngineEvent {
        let started = Instant::now();
        let mut seen = Vec::new();
        loop {
            for event in engine.drain() {
                if pred(&event) {
                    return event;
                }
                seen.push(format!("{event:?}"));
            }
            if started.elapsed() > timeout {
                panic!("timed out waiting for an engine event; saw {seen:?}");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn schema_catalog_sql_lists_the_whole_catalog() {
        let postgres = schema_list_sql(EngineKind::Postgres);
        assert!(postgres.contains("information_schema.schemata"));
        assert!(!postgres.to_ascii_lowercase().contains("where"));
        let mysql = schema_list_sql(EngineKind::Mysql);
        assert!(mysql.contains("information_schema.schemata"));
        assert!(!mysql.to_ascii_lowercase().contains("where"));
        let sqlserver = schema_list_sql(EngineKind::SqlServer);
        assert!(sqlserver.contains("sys.schemas"));
        assert!(!sqlserver.contains("NOT IN"));
    }

    #[test]
    fn demo_sqlite_runs_off_the_caller_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.db");
        let mut config = ConnectionConfig::sqlite("demo", path.display().to_string());
        config.create_if_missing = true;
        let id = config.id;
        let engine = EngineHandle::spawn();
        engine.open_demo(config);

        let connected = wait_until(
            &engine,
            Duration::from_secs(20),
            |event| matches!(event, EngineEvent::Connected { connection_id, .. } if *connection_id == id),
        );
        let EngineEvent::Connected { schemas, .. } = connected else {
            unreachable!();
        };
        assert!(schemas.iter().any(|schema| schema.name == "main"));

        engine.list_relations(id, "main");
        let relations = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::Relations { connection_id, .. } if *connection_id == id),
        );
        let EngineEvent::Relations { relations, .. } = relations else {
            unreachable!();
        };
        assert!(relations.iter().any(|relation| {
            relation.name == "customers" && relation.kind == RelationKind::Table
        }));
        assert!(relations
            .iter()
            .any(|relation| relation.name == "customer_orders"
                && relation.kind == RelationKind::View));

        engine.execute(
            7,
            id,
            "SELECT name, city FROM customers ORDER BY id LIMIT 1",
            10,
        );
        let finished = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id, .. } if *request_id == 7),
        );
        let EngineEvent::QueryFinished { outcome, .. } = finished else {
            unreachable!();
        };
        let row = &outcome.result.unwrap().rows[0];
        assert_eq!(row[0], CellValue::Text("Ada Lovelace".into()));
        assert_eq!(row[1], CellValue::Text("London".into()));

        engine.execute(8, id, "SELECT * FROM missing_table", 10);
        let failed = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFailed { request_id, .. } if *request_id == 8),
        );
        let EngineEvent::QueryFailed { message, .. } = failed else {
            unreachable!();
        };
        assert!(!message.is_empty());

        engine.disconnect(id);
        let _ = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::Disconnected { connection_id } if *connection_id == id),
        );
        engine.execute(9, id, "SELECT 1", 10);
        let failed = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFailed { request_id, .. } if *request_id == 9),
        );
        let EngineEvent::QueryFailed { message, .. } = failed else {
            unreachable!();
        };
        assert!(message.contains("not connected"));
    }

    #[test]
    fn begin_commit_uses_one_sqlite_connection() {
        let dir = tempfile::tempdir().unwrap();
        let mut config =
            ConnectionConfig::sqlite("tx", dir.path().join("tx.db").display().to_string());
        config.create_if_missing = true;
        let id = config.id;
        let engine = EngineHandle::spawn();
        engine.connect(config);
        let _ = wait_until(
            &engine,
            Duration::from_secs(20),
            |event| matches!(event, EngineEvent::Connected { connection_id, .. } if *connection_id == id),
        );

        for (request_id, sql) in [
            (1u64, "BEGIN"),
            (
                2,
                "CREATE TABLE tx_pin (id INTEGER PRIMARY KEY, name TEXT)",
            ),
            (3, "INSERT INTO tx_pin (id, name) VALUES (1, 'from-sql')"),
            (4, "COMMIT"),
        ] {
            engine.execute(request_id, id, sql, 1);
            let _ = wait_until(
                &engine,
                Duration::from_secs(10),
                |event| matches!(event, EngineEvent::QueryFinished { request_id: seen, .. } if *seen == request_id),
            );
        }

        engine.execute(5, id, "SELECT name FROM tx_pin", 10);
        let finished = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id, .. } if *request_id == 5),
        );
        let EngineEvent::QueryFinished { outcome, .. } = finished else {
            unreachable!();
        };
        assert_eq!(
            outcome.result.unwrap().rows,
            vec![vec![CellValue::Text("from-sql".into())]]
        );
    }

    #[test]
    fn concurrent_begin_dml_commit_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let mut config =
            ConnectionConfig::sqlite("tx-burst", dir.path().join("burst.db").display().to_string());
        config.create_if_missing = true;
        let id = config.id;
        let engine = EngineHandle::spawn();
        engine.connect(config);
        let _ = wait_until(
            &engine,
            Duration::from_secs(20),
            |event| matches!(event, EngineEvent::Connected { connection_id, .. } if *connection_id == id),
        );

        engine.execute(1, id, "CREATE TABLE burst (id INTEGER PRIMARY KEY, v TEXT)", 1);
        let _ = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id: 1, .. }),
        );

        // Fire BEGIN, 10 INSERTs, and COMMIT back-to-back WITHOUT waiting between them.
        engine.execute(10, id, "BEGIN", 1);
        for i in 1..=10u64 {
            engine.execute(
                10 + i,
                id,
                format!("INSERT INTO burst (id, v) VALUES ({i}, 'row-{i}')"),
                1,
            );
        }
        engine.execute(21, id, "COMMIT", 1);
        let _ = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id: 21, .. }),
        );

        engine.execute(22, id, "SELECT COUNT(*) FROM burst", 10);
        let finished = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id: 22, .. }),
        );
        let EngineEvent::QueryFinished { outcome, .. } = finished else {
            unreachable!();
        };
        assert_eq!(
            outcome.result.unwrap().rows,
            vec![vec![CellValue::Text("10".into())]]
        );
    }

    #[test]
    fn execute_transaction_is_atomic_and_rolls_back_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut config =
            ConnectionConfig::sqlite("tx-atomic", dir.path().join("atomic.db").display().to_string());
        config.create_if_missing = true;
        let id = config.id;
        let engine = EngineHandle::spawn();
        engine.connect(config);
        let _ = wait_until(
            &engine,
            Duration::from_secs(20),
            |event| matches!(event, EngineEvent::Connected { connection_id, .. } if *connection_id == id),
        );

        engine.execute(1, id, "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)", 1);
        let _ = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id: 1, .. }),
        );

        // Second statement violates PRIMARY KEY -> entire batch must roll back.
        engine.execute_transaction(
            2,
            id,
            vec![
                "INSERT INTO items (id, name) VALUES (1, 'first')".into(),
                "INSERT INTO items (id, name) VALUES (1, 'duplicate')".into(),
                "INSERT INTO items (id, name) VALUES (2, 'third')".into(),
            ],
        );
        let _ = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFailed { request_id: 2, .. }),
        );

        engine.execute(3, id, "SELECT COUNT(*) FROM items", 10);
        let finished = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id: 3, .. }),
        );
        let EngineEvent::QueryFinished { outcome, .. } = finished else {
            unreachable!();
        };
        assert_eq!(
            outcome.result.unwrap().rows,
            vec![vec![CellValue::Text("0".into())]]
        );

        // Valid batch commits all rows atomically.
        engine.execute_transaction(
            4,
            id,
            vec![
                "INSERT INTO items (id, name) VALUES (1, 'a')".into(),
                "INSERT INTO items (id, name) VALUES (2, 'b')".into(),
            ],
        );
        let _ = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id: 4, .. }),
        );

        engine.execute(5, id, "SELECT COUNT(*) FROM items", 10);
        let finished = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id: 5, .. }),
        );
        let EngineEvent::QueryFinished { outcome, .. } = finished else {
            unreachable!();
        };
        assert_eq!(
            outcome.result.unwrap().rows,
            vec![vec![CellValue::Text("2".into())]]
        );
    }

    #[test]
    fn strip_sql_comments_and_transaction_op_ignore_leading_comments() {
        assert!(matches!(transaction_op("/* c */ COMMIT"), Some(TxOp::Commit)));
        assert!(matches!(transaction_op("-- note\nBEGIN;"), Some(TxOp::Begin)));
        assert!(matches!(transaction_op("/* a */ ROLLBACK /* b */"), Some(TxOp::Rollback)));
        let uncommented = strip_sql_comments("-- vacuum\nINSERT INTO t VALUES (1)");
        let first = uncommented
            .trim_start()
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .find(|w| !w.is_empty())
            .unwrap_or("");
        assert_eq!(first, "INSERT");
    }

    #[test]
    fn csv_import_lands_in_sqlite() {
        let dir = tempfile::tempdir().unwrap();
        let csv_path = dir.path().join("cities.csv");
        std::fs::write(&csv_path, "name,city\nAda,London\nGrace,New York\n").unwrap();
        let mut config =
            ConnectionConfig::sqlite("import", dir.path().join("dest.db").display().to_string());
        config.create_if_missing = true;
        let id = config.id;
        let engine = EngineHandle::spawn();
        engine.connect(config);
        let _ = wait_until(
            &engine,
            Duration::from_secs(20),
            |event| matches!(event, EngineEvent::Connected { connection_id, .. } if *connection_id == id),
        );

        engine.preview_csv(1, vec![csv_path.display().to_string()], None, true);
        let ready = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::ImportReady { request_id, .. } if *request_id == 1),
        );
        let EngineEvent::ImportReady { sheets, .. } = ready else {
            unreachable!();
        };
        assert_eq!(
            sheets[0].columns,
            vec!["name".to_string(), "city".to_string()]
        );
        let mapping = tablex_core::TableMapping {
            source_label: sheets[0].source_label.clone(),
            action: tablex_core::ImportAction::CreateOrAppend,
            target_table: "cities".into(),
            columns: sheets[0].columns.clone(),
            rows: sheets[0].rows.clone(),
            infer_types: true,
            truncated: false,
        };
        let script =
            tablex_core::script_for(tablex_core::EngineKind::Sqlite, "main", &[mapping]).unwrap();
        engine.run_script(2, id, script.statements);
        let _ = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::ImportFinished { request_id, .. } if *request_id == 2),
        );
        engine.execute(3, id, "SELECT city FROM cities WHERE name = 'Grace'", 10);
        let finished = wait_until(
            &engine,
            Duration::from_secs(10),
            |event| matches!(event, EngineEvent::QueryFinished { request_id, .. } if *request_id == 3),
        );
        let EngineEvent::QueryFinished { outcome, .. } = finished else {
            unreachable!();
        };
        assert_eq!(
            outcome.result.unwrap().rows[0][0],
            CellValue::Text("New York".into())
        );
    }
}
