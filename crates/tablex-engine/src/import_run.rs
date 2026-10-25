//! Streaming import: one transaction per target table, batched inserts, cancel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tablex_core::{
    action_setup_sql, ddl_inside_transaction, dropped_column_message, implicit_commit_statement,
    infer_column_type, insert_sql, map_column_type, match_table_name, name_for_new_table,
    output_file_name, page_query_sql, plan_columns, preserve_or_map, stream_table_sql,
    text_fallback, BatchCursor, ColumnInfo, ColumnPlan, DatabaseSession, EngineKind, FileCursor,
    FileSink, ImportAction, ImportRunStatus, ImportSourceReport, ImportSourceSpec, ImportTxn,
    OutputFormat, RelationKind, ResultBatch, SourceRef, IMPORT_BATCH_ROWS, IMPORT_INFER_ROWS,
};
use uuid::Uuid;

use crate::{lookup, push, EngineEvent};

pub struct ImportJob {
    pub request_id: u64,
    pub target_connection_id: Uuid,
    pub schema: String,
    pub sources: Vec<ImportSourceSpec>,
    pub rollback_on_error: bool,
    pub cancel: Arc<AtomicBool>,
    /// When set, each source is written to a file in this folder instead of a table.
    pub files: Option<FileTarget>,
}

pub struct FileTarget {
    pub format: OutputFormat,
    pub directory: String,
    pub sql_engine: EngineKind,
}

pub async fn run_import(
    job: ImportJob,
    sessions: Arc<tokio::sync::Mutex<std::collections::HashMap<Uuid, Arc<dyn DatabaseSession>>>>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
) {
    if job.files.is_some() {
        run_file_export(job, sessions, events).await;
        return;
    }
    let started = Instant::now();
    let target = match lookup(&sessions, job.target_connection_id).await {
        Ok(session) => session,
        Err(message) => {
            push_failed(&events, job.request_id, message);
            return;
        }
    };
    if target.engine() == EngineKind::Redis {
        push_failed(
            &events,
            job.request_id,
            "Redis cannot be an import target".into(),
        );
        return;
    }

    for index in 0..job.sources.len() {
        emit(
            &events,
            job.request_id,
            index,
            ImportRunStatus::Queued,
            0,
            0,
            "",
        );
    }

    let mut reports = Vec::with_capacity(job.sources.len());
    for (index, source) in job.sources.iter().enumerate() {
        if cancelled(&job.cancel) {
            cancel_rest(&job, index, &events, &mut reports);
            break;
        }
        let source_started = Instant::now();
        emit(
            &events,
            job.request_id,
            index,
            ImportRunStatus::Running,
            0,
            0,
            "",
        );
        let outcome = import_one(&job, index, source, &target, &sessions, &events).await;
        let elapsed_ms = source_started.elapsed().as_millis();
        let (status, rows_written, message, halt) = match outcome {
            OneOutcome::Done { rows, message } => (ImportRunStatus::Done, rows, message, false),
            OneOutcome::Failed { rows, message } => (ImportRunStatus::Error, rows, message, false),
            OneOutcome::Cancelled => (ImportRunStatus::Cancelled, 0, "Cancelled".into(), true),
        };
        emit(
            &events,
            job.request_id,
            index,
            status,
            rows_written,
            rows_written,
            &message,
        );
        reports.push(ImportSourceReport {
            rows_written,
            elapsed_ms,
            status,
            message,
        });
        if halt {
            cancel_rest(&job, index + 1, &events, &mut reports);
            break;
        }
    }

    push(
        &events,
        EngineEvent::ImportFinished {
            request_id: job.request_id,
            statements: 0,
            elapsed_ms: started.elapsed().as_millis(),
            per_source: reports,
        },
    );
}

fn cancel_rest(
    job: &ImportJob,
    from: usize,
    events: &Mutex<Vec<EngineEvent>>,
    reports: &mut Vec<ImportSourceReport>,
) {
    for index in from..job.sources.len() {
        emit(
            events,
            job.request_id,
            index,
            ImportRunStatus::Cancelled,
            0,
            0,
            "Cancelled",
        );
        reports.push(ImportSourceReport {
            rows_written: 0,
            elapsed_ms: 0,
            status: ImportRunStatus::Cancelled,
            message: "Cancelled".into(),
        });
    }
}

enum OneOutcome {
    Done { rows: u64, message: String },
    Failed { rows: u64, message: String },
    Cancelled,
}

async fn import_one(
    job: &ImportJob,
    index: usize,
    spec: &ImportSourceSpec,
    target: &Arc<dyn DatabaseSession>,
    sessions: &tokio::sync::Mutex<std::collections::HashMap<Uuid, Arc<dyn DatabaseSession>>>,
    events: &Mutex<Vec<EngineEvent>>,
) -> OneOutcome {
    let engine = target.engine();
    let relations = match target.list_relations(&job.schema).await {
        Ok(relations) => relations,
        Err(err) => {
            return OneOutcome::Failed {
                rows: 0,
                message: err.to_string(),
            }
        }
    };
    let existing: Vec<String> = relations
        .into_iter()
        .filter(|relation| relation.kind == RelationKind::Table)
        .map(|relation| relation.name)
        .collect();
    let matched = match_table_name(&spec.target_table, &existing).map(str::to_string);
    if matched.is_none() && spec.action == ImportAction::Append {
        return OneOutcome::Failed {
            rows: 0,
            message: format!("Table {} not found", spec.target_table.trim()),
        };
    }
    let table_name = match (&matched, spec.action) {
        (Some(real), _) => real.clone(),
        (None, _) => name_for_new_table(&spec.target_table),
    };
    let rebuild = spec.action == ImportAction::DropCreate || matched.is_none();

    if cancelled(&job.cancel) {
        return OneOutcome::Cancelled;
    }

    let mut prepared = match prepare_source(spec, sessions, job).await {
        Ok(prepared) => prepared,
        Err(message) => return OneOutcome::Failed { rows: 0, message },
    };
    if cancelled(&job.cancel) {
        return OneOutcome::Cancelled;
    }

    let existing_columns = if rebuild {
        Vec::new()
    } else {
        match target.list_columns(&job.schema, &table_name).await {
            Ok(columns) => columns,
            Err(err) => {
                return OneOutcome::Failed {
                    rows: 0,
                    message: err.to_string(),
                }
            }
        }
    };
    let plan = plan_columns(
        &prepared.source_names,
        &existing_columns,
        spec.column_map.as_deref(),
    );
    if plan.is_empty() {
        return OneOutcome::Failed {
            rows: 0,
            message: format!("no columns in common with {table_name}"),
        };
    }
    let source_types = column_types(&prepared, engine, spec.csv.infer_types);
    let create_pairs: Vec<(String, String)> = plan
        .source_indexes
        .iter()
        .zip(plan.target_columns.iter())
        .map(|(source_index, name)| {
            let ty = source_types
                .get(*source_index)
                .cloned()
                .unwrap_or_else(|| text_fallback(engine).to_string());
            (name.clone(), ty)
        })
        .collect();
    let insert_types: Vec<String> = if rebuild {
        create_pairs.iter().map(|(_, ty)| ty.clone()).collect()
    } else {
        plan.target_columns
            .iter()
            .map(|name| {
                existing_columns
                    .iter()
                    .find(|column| column.name.eq_ignore_ascii_case(name))
                    .map(|column| column.type_name.clone())
                    .filter(|ty| !ty.is_empty())
                    .unwrap_or_else(|| text_fallback(engine).to_string())
            })
            .collect()
    };

    let setup = match action_setup_sql(
        engine,
        &job.schema,
        &table_name,
        spec.action,
        &create_pairs,
        matched.is_some(),
    ) {
        Ok(setup) => setup,
        Err(err) => {
            return OneOutcome::Failed {
                rows: 0,
                message: err.to_string(),
            }
        }
    };

    // DDL that auto-commits (MySQL CREATE/DROP/TRUNCATE) runs before BEGIN.
    // DELETE, including MySQL "truncate and import", runs inside the transaction.
    let (outside, inside) = split_setup(engine, setup);
    if let Err(message) = exec_on_session(target, &outside).await {
        return OneOutcome::Failed { rows: 0, message };
    }
    let mut txn = match target.begin().await {
        Ok(txn) => txn,
        Err(err) => {
            return OneOutcome::Failed {
                rows: 0,
                message: err.to_string(),
            }
        }
    };
    if let Err(message) = exec_on_txn(&mut txn, &inside).await {
        let _ = txn.rollback().await;
        return OneOutcome::Failed { rows: 0, message };
    }
    let mut txn = txn;

    let mut note = prepared.warning.clone().unwrap_or_default();
    if let Some(dropped) = dropped_column_message(&table_name, &plan.dropped) {
        note = if note.is_empty() {
            dropped
        } else {
            format!("{note}; {dropped}")
        };
    }
    let mut rows_read = prepared.pending.len() as u64;
    let mut rows_written = 0u64;
    let mut last_emit = Instant::now();
    emit(
        events,
        job.request_id,
        index,
        ImportRunStatus::Running,
        rows_read,
        rows_written,
        &note,
    );

    loop {
        if cancelled(&job.cancel) {
            let _ = txn.rollback().await;
            return OneOutcome::Cancelled;
        }
        let chunk = if !prepared.pending.is_empty() {
            let take = prepared.pending.len().min(IMPORT_BATCH_ROWS);
            prepared.pending.drain(..take).collect::<Vec<_>>()
        } else {
            match pull_more(&mut prepared, Some(&mut txn)).await {
                Ok(Some(rows)) => {
                    rows_read = rows_read.saturating_add(rows.len() as u64);
                    rows
                }
                Ok(None) => break,
                Err(message) => {
                    let _ = txn.rollback().await;
                    return OneOutcome::Failed { rows: 0, message };
                }
            }
        };
        if chunk.is_empty() {
            break;
        }
        let projected = project_rows(&chunk, &plan);
        match write_batch(
            &mut txn,
            engine,
            &job.schema,
            &table_name,
            &plan.target_columns,
            &insert_types,
            &projected,
            rows_written,
            &job.cancel,
        )
        .await
        {
            Ok(written) => {
                rows_written = rows_written.saturating_add(written);
                if last_emit.elapsed() >= Duration::from_millis(250) {
                    emit(
                        events,
                        job.request_id,
                        index,
                        ImportRunStatus::Running,
                        rows_read,
                        rows_written,
                        "",
                    );
                    last_emit = Instant::now();
                }
            }
            Err(WriteError::Cancelled) => {
                let _ = txn.rollback().await;
                return OneOutcome::Cancelled;
            }
            Err(WriteError::Row { number, message }) => {
                let detail = format!("row {number}: {message}");
                if job.rollback_on_error {
                    let _ = txn.rollback().await;
                    return OneOutcome::Failed {
                        rows: 0,
                        message: detail,
                    };
                }
                let _ = txn.commit().await;
                return OneOutcome::Failed {
                    rows: rows_written,
                    message: detail,
                };
            }
        }
    }

    if let Err(err) = txn.commit().await {
        let _ = txn.rollback().await;
        return OneOutcome::Failed {
            rows: 0,
            message: err.to_string(),
        };
    }
    let mut message = if rows_written == 1 {
        "1 row".to_string()
    } else {
        format!("{rows_written} rows")
    };
    if !note.is_empty() {
        message = format!("{message}; {note}");
    }
    OneOutcome::Done {
        rows: rows_written,
        message,
    }
}

fn column_types(prepared: &PreparedSource, engine: EngineKind, infer: bool) -> Vec<String> {
    if prepared.from_database {
        return prepared
            .source_names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                if let Some(column) = prepared
                    .catalog
                    .iter()
                    .find(|column| column.name.eq_ignore_ascii_case(name))
                {
                    preserve_or_map(prepared.source_engine, engine, &column.type_name)
                } else {
                    prepared
                        .driver_types
                        .get(index)
                        .map(|ty| map_column_type(engine, ty))
                        .unwrap_or_else(|| text_fallback(engine).to_string())
                }
            })
            .collect();
    }
    prepared
        .source_names
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let samples = prepared.pending.iter().filter_map(|row| {
                row.get(index)
                    .and_then(|cell| cell.as_deref())
                    .filter(|text| !text.is_empty())
            });
            infer_column_type(engine, infer, samples)
        })
        .collect()
}

struct PreparedSource {
    source_engine: EngineKind,
    source_names: Vec<String>,
    catalog: Vec<ColumnInfo>,
    driver_types: Vec<String>,
    from_database: bool,
    pending: Vec<Vec<Option<String>>>,
    file: Option<FileCursor>,
    cursor: Option<Box<dyn BatchCursor>>,
    mssql_sql: Option<String>,
    mssql_offset: u64,
    mssql_order: Vec<String>,
    warning: Option<String>,
}

async fn prepare_source(
    spec: &ImportSourceSpec,
    sessions: &tokio::sync::Mutex<std::collections::HashMap<Uuid, Arc<dyn DatabaseSession>>>,
    job: &ImportJob,
) -> Result<PreparedSource, String> {
    match &spec.source {
        SourceRef::Csv { .. }
        | SourceRef::JsonLines { .. }
        | SourceRef::Json { .. }
        | SourceRef::Excel { .. }
        | SourceRef::Xml { .. } => open_file(spec),
        SourceRef::Table {
            connection_id,
            schema,
            name,
        } => {
            let source = lookup_source(sessions, *connection_id).await?;
            let catalog = source
                .list_columns(schema, name)
                .await
                .map_err(|err| err.to_string())?;
            let names: Vec<String> = catalog.iter().map(|column| column.name.clone()).collect();
            let order = names.clone();
            let sql = stream_table_sql(source.engine(), schema, name, &order)
                .map_err(|err| err.to_string())?;
            open_db(
                source,
                job.files.is_none() && *connection_id == job.target_connection_id,
                sql,
                names,
                catalog,
                order,
            )
            .await
        }
        SourceRef::Query { connection_id, sql } => {
            let source = lookup_source(sessions, *connection_id).await?;
            let sql = tablex_core::strip_sql(sql);
            if sql.is_empty() {
                return Err("The query is empty".into());
            }
            open_db(
                source,
                job.files.is_none() && *connection_id == job.target_connection_id,
                sql,
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
            .await
        }
    }
}

async fn open_db(
    source: Arc<dyn DatabaseSession>,
    same: bool,
    sql: String,
    names: Vec<String>,
    catalog: Vec<ColumnInfo>,
    order: Vec<String>,
) -> Result<PreparedSource, String> {
    let source_engine = source.engine();
    if same && source_engine == EngineKind::SqlServer {
        let names = if names.is_empty() {
            let meta = format!("SELECT TOP (0) * FROM ({sql}) AS _tx_src");
            let outcome = source
                .execute(&meta, 1)
                .await
                .map_err(|err| err.to_string())?;
            outcome
                .result
                .map(|set| set.columns.into_iter().map(|column| column.name).collect())
                .unwrap_or_default()
        } else {
            names
        };
        if names.is_empty() {
            return Err("That source did not return columns".into());
        }
        return Ok(PreparedSource {
            source_engine,
            source_names: names,
            catalog,
            driver_types: Vec::new(),
            from_database: true,
            pending: Vec::new(),
            file: None,
            cursor: None,
            mssql_sql: Some(sql),
            mssql_offset: 0,
            mssql_order: order,
            warning: None,
        });
    }
    let mut cursor = source
        .query_batches(&sql, IMPORT_BATCH_ROWS as u64)
        .await
        .map_err(|err| err.to_string())?;
    let first = cursor.next_batch().await.map_err(|err| err.to_string())?;
    let (names, driver_types, pending) = match first {
        Some(batch) => split_batch(batch, names),
        None => (names, Vec::new(), Vec::new()),
    };
    if names.is_empty() {
        return Err("That source did not return columns".into());
    }
    Ok(PreparedSource {
        source_engine,
        source_names: names,
        catalog,
        driver_types,
        from_database: true,
        pending,
        file: None,
        cursor: Some(cursor),
        mssql_sql: None,
        mssql_offset: 0,
        mssql_order: order,
        warning: None,
    })
}

fn split_batch(
    batch: ResultBatch,
    known_names: Vec<String>,
) -> (Vec<String>, Vec<String>, Vec<Vec<Option<String>>>) {
    let names = if known_names.is_empty() {
        batch
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect()
    } else {
        known_names
    };
    let types = batch
        .columns
        .iter()
        .map(|column| column.type_name.clone())
        .collect();
    (names, types, batch.rows)
}

fn open_file(spec: &ImportSourceSpec) -> Result<PreparedSource, String> {
    let mut cursor = FileCursor::open(&spec.source, &spec.csv).map_err(|err| err.to_string())?;
    let mut pending = Vec::new();
    while pending.len() < IMPORT_INFER_ROWS {
        let batch = cursor
            .next_batch(IMPORT_INFER_ROWS - pending.len())
            .map_err(|err| err.to_string())?;
        if batch.is_empty() {
            break;
        }
        pending.extend(batch);
    }
    let names = cursor.columns().to_vec();
    if names.is_empty() {
        return Err(format!("{} has no columns", spec.label));
    }
    let warning = cursor.warning();
    Ok(PreparedSource {
        source_engine: EngineKind::Sqlite,
        source_names: names,
        catalog: Vec::new(),
        driver_types: Vec::new(),
        from_database: false,
        pending,
        file: Some(cursor),
        cursor: None,
        mssql_sql: None,
        mssql_offset: 0,
        mssql_order: Vec::new(),
        warning,
    })
}

async fn pull_more(
    prepared: &mut PreparedSource,
    mut txn: Option<&mut Box<dyn ImportTxn>>,
) -> Result<Option<Vec<Vec<Option<String>>>>, String> {
    if let Some(reader) = prepared.file.as_mut() {
        let batch = reader
            .next_batch(IMPORT_BATCH_ROWS)
            .map_err(|err| err.to_string())?;
        prepared.warning = reader.warning();
        return Ok(if batch.is_empty() { None } else { Some(batch) });
    }
    if let Some(sql) = prepared.mssql_sql.clone() {
        let page = if prepared.mssql_order.is_empty() {
            page_query_sql(
                EngineKind::SqlServer,
                &sql,
                IMPORT_BATCH_ROWS as u64,
                prepared.mssql_offset,
            )
            .map_err(|err| err.to_string())?
        } else {
            // `sql` already has ORDER BY the source columns. Append the page
            // rather than selecting the target table.
            format!(
                "{sql} OFFSET {} ROWS FETCH NEXT {} ROWS ONLY",
                prepared.mssql_offset, IMPORT_BATCH_ROWS
            )
        };
        let Some(txn) = txn.as_mut() else {
            return Err("SQL Server paging needs a database target".into());
        };
        let outcome = txn
            .execute(&page, IMPORT_BATCH_ROWS as u64)
            .await
            .map_err(|err| err.to_string())?;
        let Some(set) = outcome.result else {
            return Ok(None);
        };
        if prepared.source_names.is_empty() {
            prepared.source_names = set
                .columns
                .iter()
                .map(|column| column.name.clone())
                .collect();
        }
        let rows = set
            .rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|cell| match cell {
                        tablex_core::CellValue::Null => None,
                        tablex_core::CellValue::Text(text) => Some(text),
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Ok(None);
        }
        prepared.mssql_offset = prepared.mssql_offset.saturating_add(rows.len() as u64);
        return Ok(Some(rows));
    }
    if let Some(cursor) = prepared.cursor.as_mut() {
        match cursor.next_batch().await.map_err(|err| err.to_string())? {
            Some(batch) => Ok(if batch.rows.is_empty() {
                None
            } else {
                Some(batch.rows)
            }),
            None => Ok(None),
        }
    } else {
        Ok(None)
    }
}

fn project_rows(rows: &[Vec<Option<String>>], plan: &ColumnPlan) -> Vec<Vec<Option<String>>> {
    rows.iter()
        .map(|row| {
            plan.source_indexes
                .iter()
                .map(|index| row.get(*index).cloned().unwrap_or(None))
                .collect()
        })
        .collect()
}

enum WriteError {
    Cancelled,
    Row { number: u64, message: String },
}

async fn write_batch(
    txn: &mut Box<dyn ImportTxn>,
    engine: EngineKind,
    schema: &str,
    table: &str,
    columns: &[String],
    types: &[String],
    rows: &[Vec<Option<String>>],
    already_written: u64,
    cancel: &AtomicBool,
) -> Result<u64, WriteError> {
    if rows.is_empty() {
        return Ok(0);
    }
    let _ = savepoint(txn, engine, "tx_batch").await;
    let sql =
        insert_sql(engine, schema, table, columns, types, rows).map_err(|err| WriteError::Row {
            number: already_written + 1,
            message: err.to_string(),
        })?;
    match txn.execute(&sql, 1).await {
        Ok(_) => {
            let _ = release_savepoint(txn, engine, "tx_batch").await;
            return Ok(rows.len() as u64);
        }
        Err(_) => {
            let _ = rollback_savepoint(txn, engine, "tx_batch").await;
        }
    }
    let mut written = 0u64;
    for (offset, row) in rows.iter().enumerate() {
        if cancelled(cancel) {
            return Err(WriteError::Cancelled);
        }
        let number = already_written + offset as u64 + 1;
        let _ = savepoint(txn, engine, "tx_row").await;
        let one = insert_sql(
            engine,
            schema,
            table,
            columns,
            types,
            std::slice::from_ref(row),
        )
        .map_err(|err| WriteError::Row {
            number,
            message: err.to_string(),
        })?;
        match txn.execute(&one, 1).await {
            Ok(_) => {
                let _ = release_savepoint(txn, engine, "tx_row").await;
                written += 1;
            }
            Err(err) => {
                let _ = rollback_savepoint(txn, engine, "tx_row").await;
                return Err(WriteError::Row {
                    number,
                    message: err.to_string(),
                });
            }
        }
    }
    Ok(written)
}

async fn savepoint(
    txn: &mut Box<dyn ImportTxn>,
    engine: EngineKind,
    name: &str,
) -> Result<(), String> {
    let sql = match engine {
        EngineKind::SqlServer => format!("SAVE TRANSACTION {name}"),
        _ => format!("SAVEPOINT {name}"),
    };
    txn.execute(&sql, 1)
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
}

async fn release_savepoint(
    txn: &mut Box<dyn ImportTxn>,
    engine: EngineKind,
    name: &str,
) -> Result<(), String> {
    if engine == EngineKind::SqlServer {
        return Ok(());
    }
    txn.execute(&format!("RELEASE SAVEPOINT {name}"), 1)
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
}

async fn rollback_savepoint(
    txn: &mut Box<dyn ImportTxn>,
    engine: EngineKind,
    name: &str,
) -> Result<(), String> {
    let sql = match engine {
        EngineKind::SqlServer => format!("ROLLBACK TRANSACTION {name}"),
        _ => format!("ROLLBACK TO SAVEPOINT {name}"),
    };
    txn.execute(&sql, 1)
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
}

fn split_setup(engine: EngineKind, setup: Vec<String>) -> (Vec<String>, Vec<String>) {
    if ddl_inside_transaction(engine) {
        return (Vec::new(), setup);
    }
    let mut outside = Vec::new();
    let mut inside = Vec::new();
    for statement in setup {
        if implicit_commit_statement(&statement) {
            outside.push(statement);
        } else {
            inside.push(statement);
        }
    }
    (outside, inside)
}

async fn exec_on_session(
    session: &Arc<dyn DatabaseSession>,
    statements: &[String],
) -> Result<(), String> {
    for statement in statements {
        session
            .execute(statement, 1)
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

async fn exec_on_txn(txn: &mut Box<dyn ImportTxn>, statements: &[String]) -> Result<(), String> {
    for statement in statements {
        txn.execute(statement, 1)
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

async fn lookup_source(
    sessions: &tokio::sync::Mutex<std::collections::HashMap<Uuid, Arc<dyn DatabaseSession>>>,
    id: Uuid,
) -> Result<Arc<dyn DatabaseSession>, String> {
    sessions
        .lock()
        .await
        .get(&id)
        .cloned()
        .ok_or_else(|| "source is not connected".to_string())
}

fn cancelled(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

fn emit(
    events: &Mutex<Vec<EngineEvent>>,
    request_id: u64,
    source_index: usize,
    status: ImportRunStatus,
    rows_read: u64,
    rows_written: u64,
    message: &str,
) {
    push(
        events,
        EngineEvent::ImportProgress {
            request_id,
            source_index,
            status,
            rows_read,
            rows_written,
            message: message.to_string(),
        },
    );
}

async fn run_file_export(
    job: ImportJob,
    sessions: Arc<tokio::sync::Mutex<std::collections::HashMap<Uuid, Arc<dyn DatabaseSession>>>>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
) {
    let started = Instant::now();
    let Some(target) = job.files.as_ref() else {
        push_failed(&events, job.request_id, "No output folder was set".into());
        return;
    };
    let directory = std::path::PathBuf::from(&target.directory);
    if target.directory.trim().is_empty() {
        push_failed(&events, job.request_id, "Choose an output folder".into());
        return;
    }
    if let Err(err) = std::fs::create_dir_all(&directory) {
        push_failed(
            &events,
            job.request_id,
            format!("Could not create the output folder: {err}"),
        );
        return;
    }
    let format = target.format;
    let sql_engine = target.sql_engine;
    for index in 0..job.sources.len() {
        emit(
            &events,
            job.request_id,
            index,
            ImportRunStatus::Queued,
            0,
            0,
            "",
        );
    }
    let mut reports = Vec::with_capacity(job.sources.len());
    for (index, source) in job.sources.iter().enumerate() {
        if cancelled(&job.cancel) {
            cancel_rest(&job, index, &events, &mut reports);
            break;
        }
        let source_started = Instant::now();
        emit(
            &events,
            job.request_id,
            index,
            ImportRunStatus::Running,
            0,
            0,
            "",
        );
        let outcome = export_one(
            &job, index, source, &directory, format, sql_engine, &sessions, &events,
        )
        .await;
        let elapsed_ms = source_started.elapsed().as_millis();
        let (status, rows_written, message, halt) = match outcome {
            OneOutcome::Done { rows, message } => (ImportRunStatus::Done, rows, message, false),
            OneOutcome::Failed { rows, message } => (ImportRunStatus::Error, rows, message, false),
            OneOutcome::Cancelled => (ImportRunStatus::Cancelled, 0, "Cancelled".into(), true),
        };
        emit(
            &events,
            job.request_id,
            index,
            status,
            rows_written,
            rows_written,
            &message,
        );
        reports.push(ImportSourceReport {
            rows_written,
            elapsed_ms,
            status,
            message,
        });
        if halt {
            cancel_rest(&job, index + 1, &events, &mut reports);
            break;
        }
    }
    push(
        &events,
        EngineEvent::ImportFinished {
            request_id: job.request_id,
            statements: 0,
            elapsed_ms: started.elapsed().as_millis(),
            per_source: reports,
        },
    );
}

async fn export_one(
    job: &ImportJob,
    index: usize,
    spec: &ImportSourceSpec,
    directory: &std::path::Path,
    format: OutputFormat,
    sql_engine: EngineKind,
    sessions: &tokio::sync::Mutex<std::collections::HashMap<Uuid, Arc<dyn DatabaseSession>>>,
    events: &Mutex<Vec<EngineEvent>>,
) -> OneOutcome {
    let mut prepared = match prepare_source(spec, sessions, job).await {
        Ok(prepared) => prepared,
        Err(message) => return OneOutcome::Failed { rows: 0, message },
    };
    let plan = plan_columns(&prepared.source_names, &[], spec.column_map.as_deref());
    if plan.is_empty() {
        return OneOutcome::Failed {
            rows: 0,
            message: format!("{} has no columns to write", spec.label),
        };
    }
    let file_name = output_file_name(&spec.target_table, format);
    let mut sink = match FileSink::create(
        directory,
        &file_name,
        format,
        &plan.target_columns,
        sql_engine,
    ) {
        Ok(sink) => sink,
        Err(err) => {
            return OneOutcome::Failed {
                rows: 0,
                message: err.to_string(),
            }
        }
    };
    let mut rows_written = 0u64;
    let mut rows_read = 0u64;
    let mut last_emit = Instant::now();
    loop {
        if cancelled(&job.cancel) {
            return OneOutcome::Cancelled;
        }
        let chunk = if !prepared.pending.is_empty() {
            let take = prepared.pending.len().min(IMPORT_BATCH_ROWS);
            prepared.pending.drain(..take).collect::<Vec<_>>()
        } else {
            match pull_more(&mut prepared, None).await {
                Ok(Some(rows)) => rows,
                Ok(None) => break,
                Err(message) => {
                    return OneOutcome::Failed {
                        rows: rows_written,
                        message,
                    }
                }
            }
        };
        if chunk.is_empty() {
            break;
        }
        rows_read = rows_read.saturating_add(chunk.len() as u64);
        let projected = project_rows(&chunk, &plan);
        if let Err(err) = sink.write_batch(&projected) {
            return OneOutcome::Failed {
                rows: rows_written,
                message: err.to_string(),
            };
        }
        rows_written = rows_written.saturating_add(projected.len() as u64);
        if last_emit.elapsed() >= Duration::from_millis(250) {
            emit(
                events,
                job.request_id,
                index,
                ImportRunStatus::Running,
                rows_read,
                rows_written,
                "",
            );
            last_emit = Instant::now();
        }
    }
    let path = match sink.finish() {
        Ok(path) => path,
        Err(err) => {
            return OneOutcome::Failed {
                rows: rows_written,
                message: err.to_string(),
            }
        }
    };
    OneOutcome::Done {
        rows: rows_written,
        message: format!("Created {}", path.display()),
    }
}

fn push_failed(events: &Mutex<Vec<EngineEvent>>, request_id: u64, message: String) {
    push(
        events,
        EngineEvent::ImportFailed {
            request_id,
            message,
        },
    );
}
