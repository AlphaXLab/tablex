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

use tablex_core::{ConnectionConfig, DatabaseSession, RelationInfo, SchemaInfo, StatementOutcome};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use uuid::Uuid;

#[derive(Debug)]
pub enum EngineEvent {
    Connected {
        connection_id: Uuid,
        schemas: Vec<SchemaInfo>,
        elapsed_ms: u128,
    },
    ConnectFailed {
        connection_id: Uuid,
        message: String,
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
}

enum Job {
    Connect {
        config: ConnectionConfig,
        seed_demo: bool,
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
                Ok::<_, tablex_core::Error>((session, schemas))
            }
            .await;
            match opened {
                Ok((session, schemas)) => {
                    sessions.lock().await.insert(connection_id, session);
                    push(
                        &events,
                        EngineEvent::Connected {
                            connection_id,
                            schemas,
                            elapsed_ms: started.elapsed().as_millis(),
                        },
                    );
                }
                Err(err) => push(
                    &events,
                    EngineEvent::ConnectFailed {
                        connection_id,
                        message: err.to_string(),
                    },
                ),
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
    }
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
}
