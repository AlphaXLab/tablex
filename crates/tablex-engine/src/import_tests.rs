//! Acceptance tests for the streaming import.
//!
//! SQLite always runs. Postgres and MySQL run when a local server answers.
//! SQL Server is skipped when nothing is listening; the dialect SQL is covered
//! in `tablex-core`'s planner tests.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tablex_core::{
    CellValue, ColumnMapEntry, ConnectionConfig, CsvOptions, EngineKind, ImportAction,
    ImportRunStatus, ImportSourceSpec, RelationKind, SourceRef, SslMode,
};
use uuid::Uuid;

use crate::{EngineEvent, EngineHandle};

fn heavy() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn uniq(prefix: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{}_{n}", std::process::id())
}

fn port_open(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

struct Live {
    engine: EngineHandle,
    id: Uuid,
    kind: EngineKind,
    schema: String,
}

fn connect_sqlite(path: &Path) -> Live {
    let mut config = ConnectionConfig::sqlite("import", path.display().to_string());
    config.create_if_missing = true;
    open_live(config, "main")
}

fn try_postgres() -> Option<Live> {
    if !port_open(5432) {
        return None;
    }
    let mut config = ConnectionConfig::new("pg", EngineKind::Postgres);
    config.host = "127.0.0.1".into();
    config.port = 5432;
    config.username = "postgres".into();
    config.password = std::env::var("TABLEX_PG_PASSWORD").unwrap_or_else(|_| "postgres".into());
    config.database = "tablex_test".into();
    config.ssl_mode = SslMode::Disable;
    Some(open_live(config, "public"))
}

fn try_mysql() -> Option<Live> {
    if !port_open(3306) {
        return None;
    }
    let mut config = ConnectionConfig::new("my", EngineKind::Mysql);
    config.host = "127.0.0.1".into();
    config.port = 3306;
    config.username = "tablex".into();
    config.password = std::env::var("TABLEX_MYSQL_PASSWORD").unwrap_or_else(|_| "tablex".into());
    config.database = "tablex_test".into();
    config.ssl_mode = SslMode::Disable;
    Some(open_live(config, "tablex_test"))
}

fn try_sqlserver() -> Option<Live> {
    if !port_open(1433) {
        return None;
    }
    let mut config = ConnectionConfig::new("ms", EngineKind::SqlServer);
    config.host = "127.0.0.1".into();
    config.port = 1433;
    config.username = "sa".into();
    config.password =
        std::env::var("TABLEX_MSSQL_PASSWORD").unwrap_or_else(|_| "TableX_Passw0rd!".into());
    config.database = "shop".into();
    config.encrypt = true;
    config.trust_server_certificate = true;
    Some(open_live(config, "dbo"))
}

fn open_live(config: ConnectionConfig, schema: &str) -> Live {
    let id = config.id;
    let kind = config.engine;
    let engine = EngineHandle::spawn();
    engine.connect(config);
    let started = Instant::now();
    loop {
        for event in engine.drain() {
            match event {
                EngineEvent::Connected { connection_id, .. } if connection_id == id => {
                    return Live {
                        engine,
                        id,
                        kind,
                        schema: schema.to_string(),
                    };
                }
                EngineEvent::ConnectFailed {
                    connection_id,
                    message,
                } if connection_id == id => {
                    panic!("connect failed: {message}");
                }
                _ => {}
            }
        }
        if started.elapsed() > Duration::from_secs(30) {
            panic!("timed out connecting");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn exec(live: &Live, request_id: u64, sql: &str) {
    live.engine
        .execute(request_id, live.id, sql.to_string(), 100);
    let started = Instant::now();
    loop {
        for event in live.engine.drain() {
            match event {
                EngineEvent::QueryFinished { request_id: id, .. } if id == request_id => return,
                EngineEvent::QueryFailed {
                    request_id: id,
                    message,
                } if id == request_id => {
                    panic!("SQL failed: {sql}\n{message}");
                }
                _ => {}
            }
        }
        if started.elapsed() > Duration::from_secs(30) {
            panic!("timed out executing {sql}");
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn scalar(live: &Live, request_id: u64, sql: &str) -> String {
    live.engine
        .execute(request_id, live.id, sql.to_string(), 20);
    let started = Instant::now();
    loop {
        for event in live.engine.drain() {
            match event {
                EngineEvent::QueryFinished {
                    request_id: id,
                    outcome,
                    ..
                } if id == request_id => {
                    let cell = outcome
                        .result
                        .and_then(|set| set.rows.into_iter().next())
                        .and_then(|row| row.into_iter().next());
                    return match cell {
                        Some(CellValue::Text(text)) => text,
                        Some(CellValue::Null) | None => String::new(),
                    };
                }
                EngineEvent::QueryFailed {
                    request_id: id,
                    message,
                } if id == request_id => {
                    panic!("SQL failed: {sql}\n{message}");
                }
                _ => {}
            }
        }
        if started.elapsed() > Duration::from_secs(60) {
            panic!("timed out querying {sql}");
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn csv_source(path: &Path, table: &str, action: ImportAction, csv: CsvOptions) -> ImportSourceSpec {
    ImportSourceSpec {
        label: table.to_string(),
        source: SourceRef::Csv {
            path: path.display().to_string(),
        },
        target_table: table.to_string(),
        action,
        column_map: None,
        csv,
    }
}

fn write_csv(path: &Path, header: &str, rows: &[&str]) {
    let mut file = File::create(path).unwrap();
    writeln!(file, "{header}").unwrap();
    for row in rows {
        writeln!(file, "{row}").unwrap();
    }
}

/// About 100 bytes per data row, streamed to disk.
fn write_bulk(path: &Path, rows: u64, bad_at: Option<u64>) {
    let file = File::create(path).unwrap();
    let mut out = BufWriter::with_capacity(1 << 20, file);
    writeln!(out, "id,name").unwrap();
    let pad = "x".repeat(80);
    for id in 1..=rows {
        if bad_at == Some(id) {
            writeln!(out, "not-a-number,{pad}").unwrap();
        } else {
            writeln!(out, "{id},{pad}").unwrap();
        }
    }
    out.flush().unwrap();
}

fn rss_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .unwrap_or("0")
                .parse()
                .unwrap_or(0);
        }
    }
    0
}

struct Finished {
    events: Vec<EngineEvent>,
}

fn run_import(
    live: &Live,
    request_id: u64,
    sources: Vec<ImportSourceSpec>,
    rollback: bool,
) -> Finished {
    live.engine
        .run_import(request_id, live.id, live.schema.clone(), sources, rollback);
    let started = Instant::now();
    let mut events = Vec::new();
    let mut peak = rss_kb();
    loop {
        peak = peak.max(rss_kb());
        for event in live.engine.drain() {
            let done = matches!(
                &event,
                EngineEvent::ImportFinished { request_id: id, .. } if *id == request_id
            ) || matches!(
                &event,
                EngineEvent::ImportFailed { request_id: id, .. } if *id == request_id
            );
            events.push(event);
            if done {
                events.push(EngineEvent::QueryFailed {
                    request_id: peak,
                    message: "rss-peak-kb".into(),
                });
                return Finished { events };
            }
        }
        if started.elapsed() > Duration::from_secs(600) {
            panic!("import timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn peak_rss(finished: &Finished) -> u64 {
    finished
        .events
        .iter()
        .find_map(|event| match event {
            EngineEvent::QueryFailed {
                request_id,
                message,
            } if message == "rss-peak-kb" => Some(*request_id),
            _ => None,
        })
        .unwrap_or(0)
}

fn finished_reports(finished: &Finished) -> Vec<tablex_core::ImportSourceReport> {
    for event in &finished.events {
        if let EngineEvent::ImportFinished { per_source, .. } = event {
            return per_source.clone();
        }
        if let EngineEvent::ImportFailed { message, .. } = event {
            panic!("import failed: {message}");
        }
    }
    panic!("no import result");
}

fn quote_table(kind: EngineKind, schema: &str, table: &str) -> String {
    tablex_core::qualified_name(kind, schema, table).unwrap()
}

fn count_sql(live: &Live, table: &str) -> String {
    let name = quote_table(live.kind, &live.schema, table);
    // MySQL's driver decodes a bare integer as a bool when the value fits one,
    // so the count is cast to text before it comes back.
    match live.kind {
        EngineKind::Mysql => format!("SELECT CAST(COUNT(*) AS CHAR) FROM {name}"),
        EngineKind::SqlServer => {
            format!("SELECT CAST(COUNT(*) AS NVARCHAR(40)) FROM {name}")
        }
        _ => format!("SELECT COUNT(*) FROM {name}"),
    }
}

#[test]
fn sqlite_four_actions_names_columns_and_options() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("dest.db");
    let live = connect_sqlite(&db);
    let mut req = 1u64;

    let people = uniq("people");
    let csv = dir.path().join("people.csv");
    write_csv(&csv, "id,name", &["1,Ada", "2,Grace"]);
    let reports = finished_reports(&run_import(
        &live,
        req,
        vec![csv_source(
            &csv,
            &people,
            ImportAction::CreateOrAppend,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].status, ImportRunStatus::Done);
    assert_eq!(reports[0].rows_written, 2);
    assert_eq!(scalar(&live, req, &count_sql(&live, &people)), "2");
    req += 1;

    let more = dir.path().join("more.csv");
    write_csv(&more, "id,name", &["3,Edsger"]);
    let reports = finished_reports(&run_import(
        &live,
        req,
        vec![csv_source(
            &more,
            &people,
            ImportAction::CreateOrAppend,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].rows_written, 1);
    assert_eq!(scalar(&live, req, &count_sql(&live, &people)), "3");
    req += 1;

    let missing = uniq("missing");
    let reports = finished_reports(&run_import(
        &live,
        req,
        vec![csv_source(
            &more,
            &missing,
            ImportAction::Append,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].status, ImportRunStatus::Error);
    assert!(
        reports[0]
            .message
            .to_ascii_lowercase()
            .contains("not found"),
        "{}",
        reports[0].message
    );

    let fresh = dir.path().join("fresh.csv");
    write_csv(&fresh, "id,name", &["9,Only"]);
    let reports = finished_reports(&run_import(
        &live,
        req,
        vec![csv_source(
            &fresh,
            &people,
            ImportAction::TruncateImport,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].status, ImportRunStatus::Done);
    assert_eq!(scalar(&live, req, &count_sql(&live, &people)), "1");
    req += 1;
    assert_eq!(
        scalar(
            &live,
            req,
            &format!(
                "SELECT name FROM {} WHERE id = 9",
                quote_table(live.kind, &live.schema, &people)
            )
        ),
        "Only"
    );
    req += 1;

    exec(
        &live,
        req,
        &format!(
            "ALTER TABLE {} ADD COLUMN legacy TEXT",
            quote_table(live.kind, &live.schema, &people)
        ),
    );
    req += 1;
    let replaced = dir.path().join("replaced.csv");
    write_csv(&replaced, "id,name", &["4,New"]);
    let reports = finished_reports(&run_import(
        &live,
        req,
        vec![csv_source(
            &replaced,
            &people,
            ImportAction::DropCreate,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].status, ImportRunStatus::Done);
    let info = scalar(
        &live,
        req,
        &format!(
            "SELECT group_concat(name, ',') FROM pragma_table_info('{}')",
            people
        ),
    );
    assert!(info.contains("id") && info.contains("name"), "{info}");
    assert!(!info.contains("legacy"), "{info}");

    // Mixed-case existing table keeps its real name.
    exec(
        &live,
        req + 1,
        "CREATE TABLE \"Users\" (id INTEGER, name TEXT)",
    );
    exec(
        &live,
        req + 2,
        "INSERT INTO \"Users\" (id, name) VALUES (1, 'kept')",
    );
    let users_csv = dir.path().join("users.csv");
    write_csv(&users_csv, "id,name", &["2,added"]);
    let reports = finished_reports(&run_import(
        &live,
        req + 3,
        vec![csv_source(
            &users_csv,
            "users",
            ImportAction::Append,
            CsvOptions::default(),
        )],
        true,
    ));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(
        scalar(&live, req + 4, "SELECT COUNT(*) FROM \"Users\""),
        "2"
    );

    // Source column missing from the target is skipped and named in the log.
    let wide = dir.path().join("wide.csv");
    write_csv(&wide, "id,name,extra", &["5,Skip,nope"]);
    let reports = finished_reports(&run_import(
        &live,
        req + 5,
        vec![csv_source(
            &wide,
            "Users",
            ImportAction::Append,
            CsvOptions::default(),
        )],
        true,
    ));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert!(
        reports[0].message.contains("skipped columns") && reports[0].message.contains("extra"),
        "{}",
        reports[0].message
    );
    assert_eq!(
        scalar(&live, req + 6, "SELECT COUNT(*) FROM \"Users\""),
        "3"
    );

    // Empty-as-NULL and trim are optional. Inference off stores text.
    let blanks = dir.path().join("blanks.csv");
    write_csv(&blanks, "id,name", &[" 7 ,"]);
    let mut options = CsvOptions::default();
    options.trim = true;
    options.empty_as_null = true;
    options.infer_types = false;
    let text_table = uniq("texty");
    let reports = finished_reports(&run_import(
        &live,
        req + 7,
        vec![csv_source(
            &blanks,
            &text_table,
            ImportAction::CreateOrAppend,
            options,
        )],
        true,
    ));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    let ty = scalar(
        &live,
        req + 8,
        &format!("SELECT type FROM pragma_table_info('{text_table}') WHERE name = 'id'"),
    );
    assert_eq!(ty, "TEXT");
    assert_eq!(
        scalar(
            &live,
            req + 9,
            &format!(
                "SELECT id FROM {}",
                quote_table(live.kind, &live.schema, &text_table)
            )
        ),
        "7"
    );
    assert_eq!(
        scalar(
            &live,
            req + 10,
            &format!(
                "SELECT COUNT(*) FROM {} WHERE name IS NULL",
                quote_table(live.kind, &live.schema, &text_table)
            )
        ),
        "1"
    );
}

#[test]
fn sqlite_bad_row_rolls_back_and_the_next_source_still_runs() {
    let _guard = heavy();
    let dir = tempfile::tempdir().unwrap();
    let live = connect_sqlite(&dir.path().join("bad.db"));
    let nums = uniq("nums");
    exec(
        &live,
        1,
        &format!("CREATE TABLE {nums} (id INTEGER, name TEXT) STRICT"),
    );
    let bad = dir.path().join("bad.csv");
    write_bulk(&bad, 150_000, Some(150_000));
    let ok = dir.path().join("ok.csv");
    write_csv(&ok, "id,name", &["1,still"]);
    let other = uniq("other");
    let reports = finished_reports(&run_import(
        &live,
        2,
        vec![
            csv_source(&bad, &nums, ImportAction::Append, CsvOptions::default()),
            csv_source(
                &ok,
                &other,
                ImportAction::CreateOrAppend,
                CsvOptions::default(),
            ),
        ],
        true,
    ));
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].status, ImportRunStatus::Error);
    assert_eq!(reports[0].rows_written, 0);
    assert!(
        reports[0].message.contains("row 150000"),
        "{}",
        reports[0].message
    );
    assert_eq!(scalar(&live, 3, &count_sql(&live, &nums)), "0");
    assert_eq!(reports[1].status, ImportRunStatus::Done);
    assert_eq!(reports[1].rows_written, 1);
    assert_eq!(scalar(&live, 4, &count_sql(&live, &other)), "1");
}

#[test]
fn sqlite_cancel_stops_quickly_and_rolls_back() {
    let _guard = heavy();
    let dir = tempfile::tempdir().unwrap();
    let live = connect_sqlite(&dir.path().join("cancel.db"));
    let big = dir.path().join("big.csv");
    write_bulk(&big, 400_000, None);
    let small = dir.path().join("small.csv");
    write_csv(&small, "id,name", &["1,later"]);
    let target = uniq("cancel");
    let later = uniq("later");
    exec(
        &live,
        10,
        &format!("CREATE TABLE {target} (id INTEGER, name TEXT)"),
    );
    let request_id = 11u64;
    live.engine.run_import(
        request_id,
        live.id,
        live.schema.clone(),
        vec![
            csv_source(&big, &target, ImportAction::Append, CsvOptions::default()),
            csv_source(
                &small,
                &later,
                ImportAction::CreateOrAppend,
                CsvOptions::default(),
            ),
        ],
        true,
    );
    let started = Instant::now();
    let mut saw_progress = false;
    let mut cancel_at: Option<Instant> = None;
    let mut events = Vec::new();
    loop {
        for event in live.engine.drain() {
            if let EngineEvent::ImportProgress {
                request_id: id,
                status,
                rows_written,
                ..
            } = &event
            {
                if *id == request_id && *status == ImportRunStatus::Running && *rows_written > 0 {
                    saw_progress = true;
                    if cancel_at.is_none() {
                        live.engine.cancel_import(request_id);
                        cancel_at = Some(Instant::now());
                    }
                }
            }
            let done = matches!(
                &event,
                EngineEvent::ImportFinished { request_id: id, .. } if *id == request_id
            );
            events.push(event);
            if done {
                let stopped = cancel_at.expect("cancel was sent").elapsed();
                assert!(saw_progress);
                assert!(
                    stopped < Duration::from_secs(1),
                    "cancel took {}ms",
                    stopped.as_millis()
                );
                let reports = finished_reports(&Finished { events });
                assert_eq!(reports[0].status, ImportRunStatus::Cancelled);
                assert_eq!(reports[1].status, ImportRunStatus::Cancelled);
                assert_eq!(scalar(&live, 12, &count_sql(&live, &target)), "0");
                assert!(started.elapsed() < Duration::from_secs(120));
                return;
            }
        }
        if started.elapsed() > Duration::from_secs(180) {
            panic!("cancel test timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn sqlite_million_rows_stream_with_bounded_memory() {
    let _guard = heavy();
    let dir = tempfile::tempdir().unwrap();
    let live = connect_sqlite(&dir.path().join("million.db"));
    let path = dir.path().join("million.csv");
    write_bulk(&path, 1_000_000, None);
    let table = uniq("million");
    let baseline = rss_kb();
    let finished = run_import(
        &live,
        1,
        vec![csv_source(
            &path,
            &table,
            ImportAction::CreateOrAppend,
            CsvOptions::default(),
        )],
        true,
    );
    let reports = finished_reports(&finished);
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(reports[0].rows_written, 1_000_000);
    assert_eq!(scalar(&live, 2, &count_sql(&live, &table)), "1000000");
    let running: Vec<u64> = finished
        .events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::ImportProgress {
                status: ImportRunStatus::Running,
                rows_written,
                ..
            } => Some(*rows_written),
            _ => None,
        })
        .collect();
    assert!(
        running.iter().any(|rows| *rows > 0),
        "expected live progress, saw {running:?}"
    );
    let mut previous = 0u64;
    for rows in &running {
        assert!(
            *rows >= previous,
            "rows_written went backwards: {running:?}"
        );
        previous = *rows;
    }
    let growth_kb = peak_rss(&finished).saturating_sub(baseline);
    assert!(
        growth_kb < 100 * 1024,
        "RSS grew by {growth_kb} KiB during the import"
    );
}

fn server_actions(live: &Live) {
    let mut req = 100u64;
    let table = uniq("srv");
    let csv = std::env::temp_dir().join(format!("{table}.csv"));
    write_csv(&csv, "id,name", &["1,Ada", "2,Grace"]);
    let reports = finished_reports(&run_import(
        live,
        req,
        vec![csv_source(
            &csv,
            &table,
            ImportAction::CreateOrAppend,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(scalar(live, req, &count_sql(live, &table)), "2");
    req += 1;

    let extra = std::env::temp_dir().join(format!("{table}_more.csv"));
    write_csv(&extra, "id,name", &["3,Grace"]);
    let reports = finished_reports(&run_import(
        live,
        req,
        vec![csv_source(
            &extra,
            &table,
            ImportAction::CreateOrAppend,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].rows_written, 1);
    assert_eq!(scalar(live, req, &count_sql(live, &table)), "3");
    req += 1;

    let missing = uniq("absent");
    let reports = finished_reports(&run_import(
        live,
        req,
        vec![csv_source(
            &extra,
            &missing,
            ImportAction::Append,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].status, ImportRunStatus::Error);
    assert!(
        reports[0].message.contains("not found"),
        "{}",
        reports[0].message
    );

    let only = std::env::temp_dir().join(format!("{table}_only.csv"));
    write_csv(&only, "id,name", &["8,Only"]);
    let reports = finished_reports(&run_import(
        live,
        req,
        vec![csv_source(
            &only,
            &table,
            ImportAction::TruncateImport,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(scalar(live, req, &count_sql(live, &table)), "1");
    req += 1;

    let replaced = std::env::temp_dir().join(format!("{table}_drop.csv"));
    write_csv(&replaced, "id,name", &["4,New"]);
    let reports = finished_reports(&run_import(
        live,
        req,
        vec![csv_source(
            &replaced,
            &table,
            ImportAction::DropCreate,
            CsvOptions::default(),
        )],
        true,
    ));
    req += 1;
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(scalar(live, req, &count_sql(live, &table)), "1");
    req += 1;

    let _ = std::fs::remove_file(&csv);
    let _ = std::fs::remove_file(&extra);
    let _ = std::fs::remove_file(&only);
    let _ = std::fs::remove_file(&replaced);
    let _ = req;
}

fn server_million(live: &Live) {
    let path = std::env::temp_dir().join(format!("tablex_million_{}.csv", std::process::id()));
    if !path.exists() {
        write_bulk(&path, 1_000_000, None);
    }
    let table = uniq("million");
    let baseline = rss_kb();
    let finished = run_import(
        live,
        7,
        vec![csv_source(
            &path,
            &table,
            ImportAction::CreateOrAppend,
            CsvOptions::default(),
        )],
        true,
    );
    let reports = finished_reports(&finished);
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(reports[0].rows_written, 1_000_000);
    assert_eq!(scalar(live, 8, &count_sql(live, &table)), "1000000");
    let growth_kb = peak_rss(&finished).saturating_sub(baseline);
    assert!(
        growth_kb < 100 * 1024,
        "{:?} RSS grew by {growth_kb} KiB",
        live.kind
    );
    exec(
        live,
        9,
        &format!(
            "DROP TABLE {}",
            quote_table(live.kind, &live.schema, &table)
        ),
    );
}

#[test]
fn postgres_actions_mixed_case_types_and_million_rows() {
    let Some(live) = try_postgres() else {
        eprintln!("postgres is not listening; skipping");
        return;
    };
    let _guard = heavy();
    server_actions(&live);

    exec(&live, 20, "DROP TABLE IF EXISTS \"Users\"");
    exec(&live, 21, "CREATE TABLE \"Users\" (id BIGINT, name TEXT)");
    exec(
        &live,
        22,
        "INSERT INTO \"Users\" (id, name) VALUES (1, 'kept')",
    );
    let csv = std::env::temp_dir().join("tablex_users.csv");
    write_csv(&csv, "id,name,extra", &["2,added,skip-me"]);
    let reports = finished_reports(&run_import(
        &live,
        23,
        vec![csv_source(
            &csv,
            "users",
            ImportAction::Append,
            CsvOptions::default(),
        )],
        true,
    ));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert!(
        reports[0].message.contains("extra"),
        "{}",
        reports[0].message
    );
    assert_eq!(scalar(&live, 24, "SELECT COUNT(*) FROM \"Users\""), "2");
    exec(&live, 25, "DROP TABLE IF EXISTS \"Users\"");

    let src = uniq("src");
    let dest = uniq("dest");
    exec(
        &live,
        26,
        &format!(
            "CREATE TABLE {} (id BIGINT, note character varying(40))",
            quote_table(live.kind, &live.schema, &src)
        ),
    );
    exec(
        &live,
        27,
        &format!(
            "INSERT INTO {} (id, note) VALUES (1, 'hello')",
            quote_table(live.kind, &live.schema, &src)
        ),
    );
    let reports = finished_reports(&run_import(
        &live,
        28,
        vec![ImportSourceSpec {
            label: dest.clone(),
            source: SourceRef::Table {
                connection_id: live.id,
                schema: live.schema.clone(),
                name: src.clone(),
            },
            target_table: dest.clone(),
            action: ImportAction::CreateOrAppend,
            column_map: None,
            csv: CsvOptions::default(),
        }],
        true,
    ));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(reports[0].rows_written, 1);
    let kind = scalar(
        &live,
        29,
        &format!(
            "SELECT format_type(a.atttypid, a.atttypmod) FROM pg_attribute a \
             JOIN pg_class c ON c.oid = a.attrelid \
             WHERE c.relname = '{dest}' AND a.attname = 'note' AND a.attnum > 0"
        ),
    );
    assert_eq!(kind, "character varying(40)", "{kind}");
    exec(
        &live,
        30,
        &format!("DROP TABLE {}", quote_table(live.kind, &live.schema, &src)),
    );
    exec(
        &live,
        31,
        &format!("DROP TABLE {}", quote_table(live.kind, &live.schema, &dest)),
    );

    server_million(&live);
}

#[test]
fn mysql_actions_preserved_types_and_million_rows() {
    let Some(live) = try_mysql() else {
        eprintln!("mysql is not listening; skipping");
        return;
    };
    let _guard = heavy();
    server_actions(&live);

    let src = uniq("src");
    let dest = uniq("dest");
    exec(
        &live,
        40,
        &format!(
            "CREATE TABLE {} (id BIGINT, note VARCHAR(40))",
            quote_table(live.kind, &live.schema, &src)
        ),
    );
    exec(
        &live,
        41,
        &format!(
            "INSERT INTO {} (id, note) VALUES (1, 'hello')",
            quote_table(live.kind, &live.schema, &src)
        ),
    );
    let reports = finished_reports(&run_import(
        &live,
        42,
        vec![ImportSourceSpec {
            label: dest.clone(),
            source: SourceRef::Table {
                connection_id: live.id,
                schema: live.schema.clone(),
                name: src.clone(),
            },
            target_table: dest.clone(),
            action: ImportAction::CreateOrAppend,
            column_map: None,
            csv: CsvOptions::default(),
        }],
        true,
    ));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    let kind = scalar(
        &live,
        43,
        &format!(
            "SELECT COLUMN_TYPE FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = 'tablex_test' AND TABLE_NAME = '{dest}' AND COLUMN_NAME = 'note'"
        ),
    );
    assert!(
        kind.eq_ignore_ascii_case("varchar(40)"),
        "preserved type was {kind}"
    );
    exec(
        &live,
        44,
        &format!("DROP TABLE {}", quote_table(live.kind, &live.schema, &src)),
    );
    exec(
        &live,
        45,
        &format!("DROP TABLE {}", quote_table(live.kind, &live.schema, &dest)),
    );

    server_million(&live);
}

#[test]
fn mysql_truncate_failure_restores_the_original_rows() {
    let Some(live) = try_mysql() else {
        eprintln!("mysql is not listening; skipping");
        return;
    };
    let table = uniq("keep");
    exec(
        &live,
        1,
        &format!(
            "CREATE TABLE {} (id BIGINT, name VARCHAR(40))",
            quote_table(live.kind, &live.schema, &table)
        ),
    );
    exec(
        &live,
        2,
        &format!(
            "INSERT INTO {} (id, name) VALUES (1, 'kept')",
            quote_table(live.kind, &live.schema, &table)
        ),
    );
    let path = std::env::temp_dir().join(format!("{table}.csv"));
    write_csv(&path, "id,name", &["not-a-number,replacement"]);
    let reports = finished_reports(&run_import(
        &live,
        3,
        vec![csv_source(
            &path,
            &table,
            ImportAction::TruncateImport,
            CsvOptions::default(),
        )],
        true,
    ));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Error,
        "{}",
        reports[0].message
    );
    assert!(
        reports[0].message.contains("row 1"),
        "{}",
        reports[0].message
    );
    assert_eq!(scalar(&live, 4, &count_sql(&live, &table)), "1");
    assert_eq!(
        scalar(
            &live,
            5,
            &format!(
                "SELECT name FROM {}",
                quote_table(live.kind, &live.schema, &table)
            )
        ),
        "kept"
    );
    exec(
        &live,
        6,
        &format!(
            "DROP TABLE {}",
            quote_table(live.kind, &live.schema, &table)
        ),
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn sqlserver_imports_when_the_server_is_up() {
    let Some(live) = try_sqlserver() else {
        eprintln!("sql server is not listening on 1433; generated SQL is tested in tablex-core");
        return;
    };
    let _guard = heavy();
    server_actions(&live);
    let table = uniq("preview");
    exec(
        &live,
        50,
        &format!(
            "CREATE TABLE {} (id BIGINT, name NVARCHAR(40))",
            quote_table(live.kind, &live.schema, &table)
        ),
    );
    exec(
        &live,
        51,
        &format!(
            "INSERT INTO {} (id, name) VALUES (1, N'Ada')",
            quote_table(live.kind, &live.schema, &table)
        ),
    );
    live.engine
        .preview_tables(52, live.id, vec![(live.schema.clone(), table.clone())]);
    let started = Instant::now();
    loop {
        for event in live.engine.drain() {
            match event {
                EngineEvent::ImportReady { request_id, sheets } if request_id == 52 => {
                    assert!(!sheets.is_empty());
                    assert!(!sheets[0].rows.is_empty());
                    server_million(&live);
                    return;
                }
                EngineEvent::ImportFailed {
                    request_id,
                    message,
                } if request_id == 52 => {
                    panic!("sql server preview failed: {message}");
                }
                _ => {}
            }
        }
        if started.elapsed() > Duration::from_secs(30) {
            panic!("sql server preview timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn sqlite_unchecked_column_is_not_inserted() {
    let dir = tempfile::tempdir().unwrap();
    let live = connect_sqlite(&dir.path().join("dest.db"));
    let table = uniq("partial");
    let csv = dir.path().join("partial.csv");
    write_csv(&csv, "id,name,city", &["1,Ada,London", "2,Grace,Paris"]);
    let mut spec = csv_source(
        &csv,
        &table,
        ImportAction::CreateOrAppend,
        CsvOptions::default(),
    );
    spec.column_map = Some(vec![
        ColumnMapEntry {
            source: "id".into(),
            target: "id".into(),
            include: true,
        },
        ColumnMapEntry {
            source: "name".into(),
            target: "name".into(),
            include: true,
        },
        ColumnMapEntry {
            source: "city".into(),
            target: "city".into(),
            include: false,
        },
    ]);
    let reports = finished_reports(&run_import(&live, 1, vec![spec], true));
    assert_eq!(reports[0].status, ImportRunStatus::Done);
    assert_eq!(reports[0].rows_written, 2);
    assert_eq!(scalar(&live, 2, &count_sql(&live, &table)), "2");
    let info = format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = 'city'");
    assert_eq!(
        scalar(&live, 3, &info),
        "0",
        "unchecked city column was created"
    );
    let name = format!(
        "SELECT name FROM {} ORDER BY id",
        quote_table(live.kind, &live.schema, &table)
    );
    assert_eq!(scalar(&live, 4, &name), "Ada");
}

#[test]
fn postgres_view_is_listed_and_imports() {
    let Some(live) = try_postgres() else {
        eprintln!("postgres is not listening on 5432; view import skipped");
        return;
    };
    let base = uniq("view_base");
    let view = uniq("view_src");
    let dest = uniq("view_dest");
    let base_name = quote_table(live.kind, &live.schema, &base);
    let view_name = quote_table(live.kind, &live.schema, &view);
    let dest_name = quote_table(live.kind, &live.schema, &dest);
    exec(
        &live,
        1,
        &format!("CREATE TABLE {base_name} (id BIGINT, name TEXT)"),
    );
    exec(
        &live,
        2,
        &format!("INSERT INTO {base_name} (id, name) VALUES (1, 'ada')"),
    );
    exec(
        &live,
        3,
        &format!("CREATE VIEW {view_name} AS SELECT id, name FROM {base_name}"),
    );

    live.engine.list_relations(live.id, live.schema.clone());
    let started = Instant::now();
    loop {
        let mut found = false;
        for event in live.engine.drain() {
            if let EngineEvent::Relations {
                connection_id,
                relations,
                ..
            } = event
            {
                if connection_id == live.id
                    && relations.iter().any(|relation| {
                        relation.name == view && relation.kind == RelationKind::View
                    })
                {
                    found = true;
                }
            }
        }
        if found {
            break;
        }
        if started.elapsed() > Duration::from_secs(20) {
            panic!("postgres did not list {view} as a view");
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let spec = ImportSourceSpec {
        label: view.clone(),
        source: SourceRef::Table {
            connection_id: live.id,
            schema: live.schema.clone(),
            name: view.clone(),
        },
        target_table: dest.clone(),
        action: ImportAction::CreateOrAppend,
        column_map: None,
        csv: CsvOptions::default(),
    };
    let reports = finished_reports(&run_import(&live, 4, vec![spec], true));
    assert_eq!(
        reports[0].status,
        ImportRunStatus::Done,
        "{}",
        reports[0].message
    );
    assert_eq!(scalar(&live, 5, &count_sql(&live, &dest)), "1");
    assert_eq!(
        scalar(&live, 6, &format!("SELECT name FROM {dest_name}")),
        "ada"
    );
    exec(&live, 7, &format!("DROP TABLE {dest_name}"));
    exec(&live, 8, &format!("DROP VIEW {view_name}"));
    exec(&live, 9, &format!("DROP TABLE {base_name}"));
}

#[test]
fn json_excel_xml_import_and_five_csv_files() {
    let dir = tempfile::tempdir().unwrap();
    let live = connect_sqlite(&dir.path().join("dest.db"));
    let mut req = 10u64;

    let jsonl = dir.path().join("people.jsonl");
    std::fs::write(
        &jsonl,
        "{\"name\":\"Ada\",\"city\":\"London\"}\n{\"name\":\"Grace\",\"note\":{\"role\":\"admiral\"}}\n",
    )
    .unwrap();
    let people = uniq("people");
    let spec = ImportSourceSpec {
        label: "people".into(),
        source: SourceRef::JsonLines {
            path: jsonl.display().to_string(),
        },
        target_table: people.clone(),
        action: ImportAction::CreateOrAppend,
        column_map: None,
        csv: CsvOptions::default(),
    };
    let document = tablex_core::ImportJobDocument {
        version: 1,
        source_kind: tablex_core::SourceKind::JsonLines,
        delimiter: None,
        has_header: true,
        empty_as_null: false,
        trim_fields: false,
        infer_types: true,
        rollback_on_error: true,
        json_root: String::new(),
        excel_skip_rows: 0,
        xml_item: "row".into(),
        target: tablex_core::SavedTarget::Database {
            connection_id: Some(live.id),
            schema: live.schema.clone(),
        },
        sources: vec![tablex_core::SavedImportSource {
            label: spec.label.clone(),
            target_table: spec.target_table.clone(),
            action: spec.action,
            included: true,
            origin: spec.source.clone(),
            columns: vec!["name".into(), "city".into(), "note".into()],
            column_map: spec.column_map.clone(),
        }],
    };
    let job_path = dir.path().join("people.tablex-import");
    tablex_core::save_import_job(&job_path, &document).unwrap();
    let loaded = tablex_core::load_import_job(&job_path).unwrap();
    assert_eq!(loaded.sources[0].origin, spec.source);
    assert_eq!(loaded.sources[0].column_map, spec.column_map);
    let reports = finished_reports(&run_import(&live, req, vec![spec], true));
    req += 1;
    assert_eq!(reports[0].rows_written, 2, "{}", reports[0].message);
    assert_eq!(scalar(&live, req, &count_sql(&live, &people)), "2");
    req += 1;
    let note = scalar(
        &live,
        req,
        &format!(
            "SELECT note FROM {} WHERE name = 'Grace'",
            quote_table(live.kind, &live.schema, &people)
        ),
    );
    req += 1;
    assert!(note.contains("admiral"), "{note}");

    let wrapped = dir.path().join("wrapped.json");
    std::fs::write(
        &wrapped,
        "{\"meta\":1,\"items\":[{\"id\":1},{\"id\":2,\"city\":\"Paris\"}]}",
    )
    .unwrap();
    let items = uniq("items");
    let reports = finished_reports(&run_import(
        &live,
        req,
        vec![ImportSourceSpec {
            label: "items".into(),
            source: SourceRef::Json {
                path: wrapped.display().to_string(),
                root: "items".into(),
            },
            target_table: items.clone(),
            action: ImportAction::CreateOrAppend,
            column_map: None,
            csv: CsvOptions::default(),
        }],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].rows_written, 2, "{}", reports[0].message);

    let xml = dir.path().join("rows.xml");
    std::fs::write(
        &xml,
        "<root><row><name>Ada</name></row><row><name>Grace</name><city>NY</city></row></root>",
    )
    .unwrap();
    let xml_table = uniq("xml_people");
    let reports = finished_reports(&run_import(
        &live,
        req,
        vec![ImportSourceSpec {
            label: "rows".into(),
            source: SourceRef::Xml {
                path: xml.display().to_string(),
                item: "row".into(),
            },
            target_table: xml_table.clone(),
            action: ImportAction::CreateOrAppend,
            column_map: None,
            csv: CsvOptions::default(),
        }],
        true,
    ));
    req += 1;
    assert_eq!(reports[0].rows_written, 2, "{}", reports[0].message);

    let book_path = dir.path().join("book.xlsx");
    let mut book = rust_xlsxwriter::Workbook::new();
    let counts = [("Jan", 2u32), ("Feb", 3u32), ("Mar", 1u32)];
    for (name, count) in counts {
        let sheet = book.add_worksheet().set_name(name).unwrap();
        sheet.write_string(0, 0, "skip").unwrap();
        sheet.write_string(1, 0, "name").unwrap();
        sheet.write_string(1, 1, "qty").unwrap();
        for row in 0..count {
            sheet.write_string(2 + row, 0, &format!("n{row}")).unwrap();
            sheet.write_number(2 + row, 1, f64::from(row + 1)).unwrap();
        }
    }
    book.save(&book_path).unwrap();
    let mut sources = Vec::new();
    let mut tables = Vec::new();
    for (name, count) in counts {
        let table = uniq(&name.to_ascii_lowercase());
        tables.push((table.clone(), count));
        sources.push(ImportSourceSpec {
            label: name.into(),
            source: SourceRef::Excel {
                path: book_path.display().to_string(),
                sheet: name.into(),
                skip_rows: 1,
            },
            target_table: table,
            action: ImportAction::CreateOrAppend,
            column_map: None,
            csv: CsvOptions::default(),
        });
    }
    let reports = finished_reports(&run_import(&live, req, sources, true));
    req += 1;
    assert_eq!(reports.len(), 3);
    for (report, (_, count)) in reports.iter().zip(tables.iter()) {
        assert_eq!(report.rows_written, u64::from(*count), "{}", report.message);
    }
    for (table, count) in &tables {
        assert_eq!(
            scalar(&live, req, &count_sql(&live, table)),
            count.to_string()
        );
        req += 1;
    }

    let mut export_sources = Vec::new();
    let mut expected = Vec::new();
    for index in 1u32..=5 {
        let table = uniq(&format!("out{index}"));
        let quoted = quote_table(live.kind, &live.schema, &table);
        exec(
            &live,
            req,
            &format!("CREATE TABLE {quoted} (id INTEGER, name TEXT)"),
        );
        req += 1;
        for row in 1..=index {
            exec(
                &live,
                req,
                &format!("INSERT INTO {quoted} (id, name) VALUES ({row}, 'n{row}')"),
            );
            req += 1;
        }
        expected.push((format!("{table}.csv"), index));
        export_sources.push(ImportSourceSpec {
            label: table.clone(),
            source: SourceRef::Table {
                connection_id: live.id,
                schema: live.schema.clone(),
                name: table.clone(),
            },
            target_table: format!("{table}.csv"),
            action: ImportAction::CreateOrAppend,
            column_map: None,
            csv: CsvOptions::default(),
        });
    }
    let folder = dir.path().join("csv-out");
    live.engine.run_export_files(
        req,
        tablex_core::OutputFormat::Csv,
        folder.display().to_string(),
        EngineKind::Sqlite,
        export_sources,
    );
    let finished = run_import_wait(&live, req);
    let reports = finished_reports(&finished);
    assert_eq!(reports.len(), 5);
    for (report, (file, count)) in reports.iter().zip(expected.iter()) {
        assert_eq!(report.status, ImportRunStatus::Done, "{}", report.message);
        assert_eq!(report.rows_written, u64::from(*count), "{}", report.message);
        let text = std::fs::read_to_string(folder.join(file)).unwrap();
        let lines = text.lines().filter(|line| !line.is_empty()).count();
        assert_eq!(lines, *count as usize + 1, "{file}");
    }
}

fn run_import_wait(live: &Live, request_id: u64) -> Finished {
    let started = Instant::now();
    let mut events = Vec::new();
    loop {
        for event in live.engine.drain() {
            let done = matches!(
                &event,
                EngineEvent::ImportFinished { request_id: id, .. } if *id == request_id
            ) || matches!(
                &event,
                EngineEvent::ImportFailed { request_id: id, .. } if *id == request_id
            );
            events.push(event);
            if done {
                return Finished { events };
            }
        }
        if started.elapsed() > Duration::from_secs(60) {
            panic!("import timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
