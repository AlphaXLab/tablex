//! Database backup and restore for server engines (PostgreSQL, MySQL/MariaDB, SQL Server).
//!
//! Uses native client tools (`pg_dump`/`psql`, `mysqldump`/`mysql`) when available on `PATH`
//! for direct connections so engine-specific DDL, sequences, triggers, and `COPY` streams are
//! preserved faithfully. Falls back to a pure-Rust SQL dump/restore over the active
//! [`DatabaseSession`] when client binaries are absent or the connection tunnels over SSH.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use tablex_core::{
    qualified_name, quote_ident, split_sql_dump, CellValue, ColumnInfo, ConnectionConfig,
    DatabaseSession, EngineKind, Error, RelationKind, Result, SslMode,
};

fn is_gzip_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gz"))
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn temp_sql_path(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}.sql", uuid::Uuid::new_v4()))
}

pub(crate) fn gzip_file(src: &Path, dst: &Path) -> Result<u64> {
    let mut reader = BufReader::new(
        File::open(src).map_err(|err| Error::msg(format!("Could not read {}: {err}", src.display())))?,
    );
    let out_file = File::create(dst)
        .map_err(|err| Error::msg(format!("Could not create {}: {err}", dst.display())))?;
    let mut encoder = GzEncoder::new(BufWriter::new(out_file), Compression::default());
    std::io::copy(&mut reader, &mut encoder)
        .map_err(|err| Error::msg(format!("Could not compress {}: {err}", dst.display())))?;
    let writer = encoder
        .finish()
        .map_err(|err| Error::msg(format!("Could not finish {}: {err}", dst.display())))?;
    let mut file = writer
        .into_inner()
        .map_err(|err| Error::msg(format!("Could not flush {}: {err}", dst.display())))?;
    file.flush()
        .map_err(|err| Error::msg(format!("Could not flush {}: {err}", dst.display())))?;
    Ok(std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0))
}

pub(crate) fn gunzip_file(src: &Path, dst: &Path) -> Result<u64> {
    let in_file = File::open(src)
        .map_err(|err| Error::msg(format!("Could not open {}: {err}", src.display())))?;
    let mut decoder = GzDecoder::new(BufReader::new(in_file));
    let mut writer = BufWriter::new(
        File::create(dst)
            .map_err(|err| Error::msg(format!("Could not create {}: {err}", dst.display())))?,
    );
    std::io::copy(&mut decoder, &mut writer)
        .map_err(|err| Error::msg(format!("Could not decompress {}: {err}", src.display())))?;
    writer
        .flush()
        .map_err(|err| Error::msg(format!("Could not flush {}: {err}", dst.display())))?;
    Ok(std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0))
}

/// Back up a server database to `output`, returning `(bytes_written, method)`.
pub async fn backup_server(
    config: &ConnectionConfig,
    session: Option<&dyn DatabaseSession>,
    output: &Path,
) -> Result<(u64, String)> {
    let gzip = is_gzip_path(output);
    let temp = gzip.then(|| TempFileGuard(temp_sql_path("tablex-backup")));
    let target = temp.as_ref().map(|g| g.0.as_path()).unwrap_or(output);

    let (bytes, method) = backup_server_plain(config, session, target).await?;
    if gzip {
        let compressed = gzip_file(target, output)?;
        return Ok((compressed, format!("{method} + gzip")));
    }
    Ok((bytes, method))
}

async fn backup_server_plain(
    config: &ConnectionConfig,
    session: Option<&dyn DatabaseSession>,
    output: &Path,
) -> Result<(u64, String)> {
    if !config.over_ssh {
        match config.engine {
            EngineKind::Postgres => {
                if let Some(bin) = find_binary(&["pg_dump"]) {
                    let bytes = run_pg_dump(&bin, config, output)?;
                    return Ok((bytes, "pg_dump".into()));
                }
            }
            EngineKind::Mysql => {
                if let Some(bin) = find_binary(&["mysqldump", "mariadb-dump"]) {
                    if !config.database.trim().is_empty() {
                        let bytes = run_mysqldump(&bin, config, output)?;
                        return Ok((bytes, bin));
                    }
                }
            }
            _ => {}
        }
    }

    let Some(session) = session else {
        return Err(Error::msg(
            "Connect to the database before backing up (or install pg_dump / mysqldump).",
        ));
    };
    let bytes = dump_session_to_sql(config, session, output).await?;
    Ok((bytes, "SQL dump".into()))
}

/// Restore a SQL backup from `input` into a server database, returning a short status message.
pub async fn restore_server(
    config: &ConnectionConfig,
    session: Option<&dyn DatabaseSession>,
    input: &Path,
) -> Result<String> {
    if !input.is_file() {
        return Err(Error::msg(format!(
            "Backup file was not found: {}",
            input.display()
        )));
    }
    let gzip = is_gzip_path(input);
    let temp = if gzip {
        let guard = TempFileGuard(temp_sql_path("tablex-restore"));
        gunzip_file(input, &guard.0)?;
        Some(guard)
    } else {
        None
    };
    let source = temp.as_ref().map(|g| g.0.as_path()).unwrap_or(input);

    if !config.over_ssh {
        match config.engine {
            EngineKind::Postgres => {
                if let Some(bin) = find_binary(&["psql"]) {
                    run_psql_restore(&bin, config, source)?;
                    return Ok(format!("Restored {} via psql", input.display()));
                }
            }
            EngineKind::Mysql => {
                if let Some(bin) = find_binary(&["mysql", "mariadb"]) {
                    run_mysql_restore(&bin, config, source)?;
                    return Ok(format!("Restored {} via {bin}", input.display()));
                }
            }
            _ => {}
        }
    }

    let Some(session) = session else {
        return Err(Error::msg(
            "Connect to the database before restoring (or install psql / mysql).",
        ));
    };
    let count = restore_session_from_sql(session, source).await?;
    Ok(format!(
        "Restored {count} statement{} from {}",
        if count == 1 { "" } else { "s" },
        input.display()
    ))
}

fn find_binary(candidates: &[&str]) -> Option<String> {
    for name in candidates {
        if Command::new(name)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return Some((*name).to_string());
        }
    }
    None
}

fn pg_ssl_mode_env(mode: SslMode) -> &'static str {
    match mode {
        SslMode::Disable => "disable",
        SslMode::Prefer => "prefer",
        SslMode::Require => "require",
        SslMode::VerifyCa => "verify-ca",
        SslMode::VerifyFull => "verify-full",
    }
}

fn run_pg_dump(bin: &str, config: &ConnectionConfig, output: &Path) -> Result<u64> {
    let database = if config.database.trim().is_empty() {
        "postgres"
    } else {
        config.database.trim()
    };
    let mut cmd = Command::new(bin);
    cmd.arg("--no-owner")
        .arg("--no-acl")
        .arg("-h")
        .arg(config.host.trim())
        .arg("-p")
        .arg(config.port.to_string())
        .arg("-d")
        .arg(database)
        .arg("-f")
        .arg(output)
        .env("PGSSLMODE", pg_ssl_mode_env(config.ssl_mode))
        .stdin(Stdio::null());
    if !config.username.trim().is_empty() {
        cmd.arg("-U").arg(config.username.trim());
    }
    if !config.password.is_empty() {
        cmd.env("PGPASSWORD", &config.password);
    }
    let out = cmd
        .output()
        .map_err(|err| Error::msg(format!("Could not run {bin}: {err}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(Error::msg(if stderr.is_empty() {
            format!("{bin} exited with status {}", out.status)
        } else {
            stderr
        }));
    }
    let bytes = std::fs::metadata(output).map(|m| m.len()).unwrap_or(0);
    Ok(bytes)
}

fn run_psql_restore(bin: &str, config: &ConnectionConfig, input: &Path) -> Result<()> {
    let database = if config.database.trim().is_empty() {
        "postgres"
    } else {
        config.database.trim()
    };
    let mut cmd = Command::new(bin);
    cmd.arg("-v")
        .arg("ON_ERROR_STOP=1")
        .arg("-h")
        .arg(config.host.trim())
        .arg("-p")
        .arg(config.port.to_string())
        .arg("-d")
        .arg(database)
        .arg("-f")
        .arg(input)
        .env("PGSSLMODE", pg_ssl_mode_env(config.ssl_mode))
        .stdin(Stdio::null());
    if !config.username.trim().is_empty() {
        cmd.arg("-U").arg(config.username.trim());
    }
    if !config.password.is_empty() {
        cmd.env("PGPASSWORD", &config.password);
    }
    let out = cmd
        .output()
        .map_err(|err| Error::msg(format!("Could not run {bin}: {err}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(Error::msg(if stderr.is_empty() {
            format!("{bin} exited with status {}", out.status)
        } else {
            stderr
        }));
    }
    Ok(())
}

fn run_mysqldump(bin: &str, config: &ConnectionConfig, output: &Path) -> Result<u64> {
    let file = File::create(output)
        .map_err(|err| Error::msg(format!("Could not create {}: {err}", output.display())))?;
    let mut cmd = Command::new(bin);
    cmd.arg("--single-transaction")
        .arg("--routines")
        .arg("--triggers")
        .arg("-h")
        .arg(config.host.trim())
        .arg("-P")
        .arg(config.port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::from(file))
        .stderr(Stdio::piped());
    if !config.username.trim().is_empty() {
        cmd.arg("-u").arg(config.username.trim());
    }
    if !config.password.is_empty() {
        cmd.env("MYSQL_PWD", &config.password);
    }
    cmd.arg(config.database.trim());
    let out = cmd
        .output()
        .map_err(|err| Error::msg(format!("Could not run {bin}: {err}")))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(output);
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(Error::msg(if stderr.is_empty() {
            format!("{bin} exited with status {}", out.status)
        } else {
            stderr
        }));
    }
    let bytes = std::fs::metadata(output).map(|m| m.len()).unwrap_or(0);
    Ok(bytes)
}

fn run_mysql_restore(bin: &str, config: &ConnectionConfig, input: &Path) -> Result<()> {
    let file = File::open(input)
        .map_err(|err| Error::msg(format!("Could not open {}: {err}", input.display())))?;
    let mut cmd = Command::new(bin);
    cmd.arg("-h")
        .arg(config.host.trim())
        .arg("-P")
        .arg(config.port.to_string())
        .stdin(Stdio::from(file))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if !config.username.trim().is_empty() {
        cmd.arg("-u").arg(config.username.trim());
    }
    if !config.password.is_empty() {
        cmd.env("MYSQL_PWD", &config.password);
    }
    if !config.database.trim().is_empty() {
        cmd.arg(config.database.trim());
    }
    let out = cmd
        .output()
        .map_err(|err| Error::msg(format!("Could not run {bin}: {err}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(Error::msg(if stderr.is_empty() {
            format!("{bin} exited with status {}", out.status)
        } else {
            stderr
        }));
    }
    Ok(())
}

fn is_system_schema(engine: EngineKind, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match engine {
        EngineKind::Postgres => lower.starts_with("pg_") || lower == "information_schema",
        EngineKind::SqlServer => matches!(lower.as_str(), "guest" | "information_schema" | "sys"),
        EngineKind::Mysql => matches!(
            lower.as_str(),
            "information_schema" | "mysql" | "performance_schema" | "sys"
        ),
        EngineKind::Sqlite => lower == "temp",
        EngineKind::Redis => false,
    }
}

/// Pure-Rust SQL dump over any SQL [`DatabaseSession`].
pub async fn dump_session_to_sql(
    config: &ConnectionConfig,
    session: &dyn DatabaseSession,
    output: &Path,
) -> Result<u64> {
    let engine = session.engine();
    let schemas = session.list_schemas().await?;
    let target_schemas: Vec<String> = schemas
        .into_iter()
        .map(|s| s.name)
        .filter(|name| {
            if is_system_schema(engine, name) {
                return false;
            }
            if engine == EngineKind::Mysql && !config.database.trim().is_empty() {
                return name == config.database.trim();
            }
            true
        })
        .collect();

    let file = File::create(output)
        .map_err(|err| Error::msg(format!("Could not create {}: {err}", output.display())))?;
    let mut writer = BufWriter::new(file);

    writeln!(writer, "-- TableX SQL Backup")
        .map_err(|err| Error::msg(format!("Write failed: {err}")))?;
    if !config.database.trim().is_empty() {
        writeln!(writer, "-- Database: {}", config.database.trim())
            .map_err(|err| Error::msg(format!("Write failed: {err}")))?;
    }
    writeln!(writer).map_err(|err| Error::msg(format!("Write failed: {err}")))?;

    for schema in &target_schemas {
        let relations = session.list_relations(schema).await?;
        for relation in relations {
            if relation.kind != RelationKind::Table {
                continue;
            }
            let columns = session.list_columns(schema, &relation.name).await?;
            if columns.is_empty() {
                continue;
            }
            let qname = qualified_name(engine, schema, &relation.name)?;

            writeln!(writer, "-- Table: {qname}")
                .map_err(|err| Error::msg(format!("Write failed: {err}")))?;

            // Emit CREATE TABLE DDL.
            if let Some(ddl) = fetch_create_table_ddl(engine, session, &qname, &columns).await {
                writeln!(writer, "{ddl};")
                    .map_err(|err| Error::msg(format!("Write failed: {err}")))?;
            }

            // Stream rows and emit INSERT statements.
            let quoted_cols: Result<Vec<String>> = columns
                .iter()
                .map(|c| quote_ident(engine, &c.name))
                .collect();
            let col_list = quoted_cols?.join(", ");
            let select_sql = format!("SELECT {col_list} FROM {qname}");
            let mut cursor = session.query_batches(&select_sql, 500).await?;
            while let Some(batch) = cursor.next_batch().await? {
                for row in &batch.rows {
                    let values = row
                        .iter()
                        .map(|cell| sql_literal(cell.as_deref()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    writeln!(writer, "INSERT INTO {qname} ({col_list}) VALUES ({values});")
                        .map_err(|err| Error::msg(format!("Write failed: {err}")))?;
                }
            }
            writeln!(writer).map_err(|err| Error::msg(format!("Write failed: {err}")))?;
        }
    }

    writer
        .flush()
        .map_err(|err| Error::msg(format!("Flush failed: {err}")))?;
    drop(writer);
    let bytes = std::fs::metadata(output).map(|m| m.len()).unwrap_or(0);
    Ok(bytes)
}

async fn fetch_create_table_ddl(
    engine: EngineKind,
    session: &dyn DatabaseSession,
    qname: &str,
    columns: &[ColumnInfo],
) -> Option<String> {
    if engine == EngineKind::Mysql {
        if let Ok(outcome) = session.execute(&format!("SHOW CREATE TABLE {qname}"), 1).await {
            if let Some(rs) = outcome.result {
                if let Some(CellValue::Text(ddl)) = rs.rows.first().and_then(|r| r.get(1)) {
                    return Some(ddl.trim_end_matches(';').to_string());
                }
            }
        }
    }
    Some(synthesize_create_table(engine, qname, columns))
}

fn synthesize_create_table(engine: EngineKind, qname: &str, columns: &[ColumnInfo]) -> String {
    let cols = columns
        .iter()
        .map(|col| {
            let name = quote_ident(engine, &col.name).unwrap_or_else(|_| col.name.clone());
            let ty = if col.type_name.trim().is_empty() {
                "TEXT"
            } else {
                col.type_name.trim()
            };
            format!("    {name} {ty}")
        })
        .collect::<Vec<_>>()
        .join(",\n");
    if engine == EngineKind::SqlServer {
        format!("CREATE TABLE {qname} (\n{cols}\n)")
    } else {
        format!("CREATE TABLE IF NOT EXISTS {qname} (\n{cols}\n)")
    }
}

fn sql_literal(value: Option<&str>) -> String {
    match value {
        None => "NULL".to_string(),
        Some(text) => format!("'{}'", text.replace('\'', "''")),
    }
}

/// Pure-Rust SQL restore over any SQL [`DatabaseSession`].
pub async fn restore_session_from_sql(
    session: &dyn DatabaseSession,
    input: &Path,
) -> Result<usize> {
    let text = std::fs::read_to_string(input)
        .map_err(|err| Error::msg(format!("Could not read {}: {err}", input.display())))?;
    let pieces = split_sql_dump(&text);
    if pieces.is_empty() {
        return Err(Error::msg("That backup file has no SQL statements."));
    }
    let has_tx = pieces.iter().any(|p| {
        let up = p.sql.trim_start().to_ascii_uppercase();
        up.starts_with("BEGIN") || up.starts_with("START TRANSACTION")
    });
    if has_tx {
        for piece in &pieces {
            session.execute(&piece.sql, 1).await?;
        }
    } else {
        let mut txn = session.begin().await?;
        for piece in &pieces {
            if let Err(err) = txn.execute(&piece.sql, 1).await {
                let _ = txn.rollback().await;
                return Err(err);
            }
        }
        txn.commit().await?;
    }
    Ok(pieces.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_literal_escapes_single_quotes_and_null() {
        assert_eq!(sql_literal(None), "NULL");
        assert_eq!(sql_literal(Some("hello")), "'hello'");
        assert_eq!(sql_literal(Some("O'Brien")), "'O''Brien'");
    }

    #[test]
    fn synthesize_create_table_formats_columns() {
        let cols = vec![
            ColumnInfo {
                name: "id".into(),
                type_name: "integer".into(),
            },
            ColumnInfo {
                name: "name".into(),
                type_name: "text".into(),
            },
        ];
        let ddl = synthesize_create_table(EngineKind::Postgres, "\"public\".\"users\"", &cols);
        assert!(ddl.starts_with("CREATE TABLE IF NOT EXISTS \"public\".\"users\" ("));
        assert!(ddl.contains("\"id\" integer"));
        assert!(ddl.contains("\"name\" text"));
    }
}
