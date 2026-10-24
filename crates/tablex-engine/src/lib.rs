//! Background database engine.
//!
//! [`EngineHandle`] stays on the UI thread: it only enqueues jobs and polls
//! events. SQL runs on a dedicated Tokio runtime so a query cannot block
//! painting. Results come back through [`EngineHandle::drain`].

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use tablex_core::{
    qualified_name, sheet_from_cells, CellValue, ConnectionConfig, DatabaseSession, EngineKind,
    ParsedSheet, RelationInfo, SchemaInfo, StatementOutcome, IMPORT_ROW_CAP,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use uuid::Uuid;

#[derive(Debug)]
pub enum EngineEvent {
    Connected {
        connection_id: Uuid,
        schemas: Vec<SchemaInfo>,
        elapsed_ms: u128,
        /// Short server version, such as `8.0.42` or `3.46.1`.
        server_version: Option<String>,
        /// TLS protocol when the session is encrypted, such as `TLSv1.3`.
        tls_version: Option<String>,
        /// Metadata statements run while opening the session, in order.
        startup_sql: Vec<String>,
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
    ImportFinished {
        request_id: u64,
        statements: usize,
        elapsed_ms: u128,
    },
    ImportFailed {
        request_id: u64,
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
    },
    PreviewCsv {
        request_id: u64,
        paths: Vec<String>,
        delimiter: Option<u8>,
        has_header: bool,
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
}

pub struct EngineHandle {
    tx: Option<UnboundedSender<Job>>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
    thread: Option<JoinHandle<()>>,
}

impl EngineHandle {
    pub fn spawn() -> Self {
        let (tx, rx) = unbounded_channel();
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_worker = Arc::clone(&events);
        let thread = thread::Builder::new()
            .name("tablex-db".into())
            .spawn(move || worker(rx, events_worker))
            .expect("spawn tablex database thread");
        Self {
            tx: Some(tx),
            events,
            thread: Some(thread),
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
        });
    }

    pub fn preview_csv(
        &self,
        request_id: u64,
        paths: Vec<String>,
        delimiter: Option<u8>,
        has_header: bool,
    ) {
        self.send(Job::PreviewCsv {
            request_id,
            paths,
            delimiter,
            has_header,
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

fn worker(mut rx: UnboundedReceiver<Job>, events: Arc<Mutex<Vec<EngineEvent>>>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("tablex-tokio")
        .build()
        .expect("tokio runtime");
    let sessions: Arc<tokio::sync::Mutex<HashMap<Uuid, Arc<dyn DatabaseSession>>>> =
        Arc::new(tokio::sync::Mutex::new(HashMap::new()));
    runtime.block_on(async move {
        while let Some(job) = rx.recv().await {
            let sessions = Arc::clone(&sessions);
            let events = Arc::clone(&events);
            tokio::spawn(async move {
                dispatch(job, sessions, events).await;
            });
        }
    });
}

pub fn schema_list_sql(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Sqlite => "PRAGMA database_list",
        EngineKind::Mysql => {
            "SELECT schema_name AS name FROM information_schema.schemata WHERE schema_name <> 'information_schema' ORDER BY schema_name"
        }
        EngineKind::Postgres => {
            "SELECT n.nspname AS name FROM pg_namespace n WHERE n.nspname NOT LIKE 'pg_toast%' AND n.nspname NOT LIKE 'pg_temp%' AND n.nspname <> 'pg_catalog' AND n.nspname <> 'information_schema' ORDER BY n.nspname"
        }
        EngineKind::SqlServer => {
            "SELECT name FROM sys.schemas WHERE name NOT IN ('guest','INFORMATION_SCHEMA','sys') ORDER BY name"
        }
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
        EngineKind::Postgres => Some("SELECT version FROM pg_stat_ssl WHERE pid = pg_backend_pid()"),
    }
}

fn startup_statements(engine: EngineKind) -> Vec<String> {
    let mut sql = vec![schema_list_sql(engine).to_string(), version_sql(engine).to_string()];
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
) {
    match job {
        Job::Connect { config, seed_demo } => {
            let started = Instant::now();
            let connection_id = config.id;
            let opened = async {
                let session = tablex_drivers::connect(&config).await?;
                if seed_demo {
                    tablex_drivers::seed_demo(session.as_ref()).await?;
                }
                let schemas = session.list_schemas().await?;
                let (server_version, tls_version) = connection_banner(session.as_ref()).await;
                let startup_sql = startup_statements(session.engine());
                Ok::<_, tablex_core::Error>((
                    session,
                    schemas,
                    server_version,
                    tls_version,
                    startup_sql,
                ))
            }
            .await;
            match opened {
                Ok((session, schemas, server_version, tls_version, startup_sql)) => {
                    sessions.lock().await.insert(connection_id, session);
                    push(
                        &events,
                        EngineEvent::Connected {
                            connection_id,
                            schemas,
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
            sessions.lock().await.remove(&connection_id);
            push(&events, EngineEvent::Disconnected { connection_id });
        }
        Job::RefreshSchemas { connection_id } => match lookup(&sessions, connection_id).await {
            Ok(session) => match session.list_schemas().await {
                Ok(schemas) => push(
                    &events,
                    EngineEvent::Schemas {
                        connection_id,
                        schemas,
                    },
                ),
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
        } => {
            let started = Instant::now();
            match lookup(&sessions, connection_id).await {
                Ok(session) => match session.execute(&sql, max_rows).await {
                    Ok(outcome) => push_query(&events, request_id, outcome, started),
                    Err(err) => push_query_error(&events, request_id, err.to_string()),
                },
                Err(message) => push_query_error(&events, request_id, message),
            }
        }
        Job::PreviewCsv {
            request_id,
            paths,
            delimiter,
            has_header,
        } => {
            if paths.is_empty() {
                push_import_error(&events, request_id, "Add at least one CSV path".into());
                return;
            }
            let mut sheets = Vec::new();
            for path in paths {
                match tablex_core::read_delimited_file(
                    std::path::Path::new(&path),
                    delimiter,
                    has_header,
                ) {
                    Ok(sheet) => sheets.push(sheet),
                    Err(err) => {
                        push_import_error(&events, request_id, format!("{path}: {err}"));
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
            Ok(session) => match session.execute(&sql, IMPORT_ROW_CAP as u64).await {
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
            },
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
                        let sql = match qualified_name(session.engine(), &schema, &table) {
                            Ok(name) => format!("SELECT * FROM {name} LIMIT {IMPORT_ROW_CAP}"),
                            Err(err) => {
                                push_import_error(&events, request_id, err.to_string());
                                return;
                            }
                        };
                        match session.execute(&sql, IMPORT_ROW_CAP as u64).await {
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
                    for (index, statement) in statements.iter().enumerate() {
                        if let Err(err) = session.execute(statement, 1).await {
                            push_import_error(
                                &events,
                                request_id,
                                format!("Statement {} failed: {err}", index + 1),
                            );
                            return;
                        }
                    }
                    push(
                        &events,
                        EngineEvent::ImportFinished {
                            request_id,
                            statements: statements.len(),
                            elapsed_ms: started.elapsed().as_millis(),
                        },
                    );
                }
                Err(message) => push_import_error(&events, request_id, message),
            }
        }
    }
}

fn sheet_from_result(label: &str, set: tablex_core::ResultSet) -> ParsedSheet {
    let columns = set.columns.into_iter().map(|column| column.name).collect();
    let rows = set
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
    sheet_from_cells(label, columns, rows, set.truncated)
}

async fn lookup(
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

fn push(events: &Mutex<Vec<EngineEvent>>, event: EngineEvent) {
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
            action: tablex_core::ImportAction::Create,
            target_table: "cities".into(),
            columns: sheets[0].columns.clone(),
            rows: sheets[0].rows.clone(),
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
