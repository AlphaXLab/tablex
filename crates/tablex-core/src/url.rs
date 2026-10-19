use std::path::Path;

use url::Url;

use crate::config::{ConnectionConfig, EngineKind, SslMode};
use crate::{Error, Result};

/// Parse `postgres://`, `mysql://` / `mariadb://`, `sqlite://`, or a bare SQLite path.
pub fn parse_connection_url(input: &str) -> Result<ConnectionConfig> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(Error::InvalidUrl("empty string".into()));
    }

    if let Some(path) = sqlite_without_authority(trimmed) {
        return sqlite_config(path);
    }
    if looks_like_sqlite_path(trimmed) {
        return sqlite_config(trimmed);
    }

    let parsed = Url::parse(trimmed).map_err(|err| Error::InvalidUrl(err.to_string()))?;
    match parsed.scheme() {
        "postgres" | "postgresql" => parse_server(EngineKind::Postgres, 5432, &parsed),
        "mysql" | "mariadb" => parse_server(EngineKind::Mysql, 3306, &parsed),
        "sqlite" => sqlite_config(&sqlite_path_from_url(&parsed)?),
        other => Err(Error::InvalidUrl(format!("unsupported scheme {other}"))),
    }
}

fn parse_server(engine: EngineKind, default_port: u16, parsed: &Url) -> Result<ConnectionConfig> {
    let host = parsed
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| Error::InvalidUrl("missing host".into()))?;
    let database = parsed.path().trim_matches('/').to_string();
    let mut config = ConnectionConfig::new(default_server_name(engine, &database, host), engine);
    config.host = host.to_string();
    config.port = parsed.port().unwrap_or(default_port);
    config.username = percent_decode(parsed.username());
    config.password = percent_decode(parsed.password().unwrap_or(""));
    config.database = database;
    config.ssl_mode = ssl_mode_from_query(parsed)?;
    Ok(config)
}

fn ssl_mode_from_query(parsed: &Url) -> Result<SslMode> {
    let mut mode = SslMode::Prefer;
    for (key, value) in parsed.query_pairs() {
        if !key.eq_ignore_ascii_case("sslmode") && !key.eq_ignore_ascii_case("ssl-mode") {
            continue;
        }
        mode = match value.to_ascii_lowercase().as_str() {
            "disable" | "disabled" => SslMode::Disable,
            "allow" | "prefer" | "preferred" => SslMode::Prefer,
            "require" | "required" | "verify-ca" | "verify_ca" | "verify-full" | "verify_full"
            | "verify-identity" => SslMode::Require,
            other => {
                return Err(Error::InvalidUrl(format!("unsupported sslmode {other}")));
            }
        };
    }
    Ok(mode)
}

fn sqlite_without_authority(input: &str) -> Option<&str> {
    let rest = input.strip_prefix("sqlite:")?;
    if rest.starts_with("//") {
        return None;
    }
    Some(rest)
}

fn looks_like_sqlite_path(input: &str) -> bool {
    if input.contains("://") {
        return false;
    }
    let lower = input.to_ascii_lowercase();
    let extension =
        lower.ends_with(".db") || lower.ends_with(".sqlite") || lower.ends_with(".sqlite3");
    let rooted = input.starts_with('/')
        || input.starts_with("./")
        || input.starts_with("../")
        || is_windows_path(input);
    extension || rooted
}

fn is_windows_path(input: &str) -> bool {
    let bytes = input.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn sqlite_path_from_url(parsed: &Url) -> Result<String> {
    let path = match (parsed.host_str(), parsed.path()) {
        (None | Some(""), path) => normalize_sqlite_path(path),
        (Some(host), "" | "/") => host.to_string(),
        (Some(host), path) => normalize_sqlite_path(&format!("{host}{path}")),
    };
    if path.is_empty() {
        return Err(Error::InvalidUrl(
            "sqlite url is missing a file path".into(),
        ));
    }
    Ok(path)
}

fn normalize_sqlite_path(path: &str) -> String {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[2] == b':' {
        path[1..].to_string()
    } else {
        path.to_string()
    }
}

fn sqlite_config(path: &str) -> Result<ConnectionConfig> {
    let path = path.trim();
    if path.is_empty() {
        return Err(Error::InvalidUrl(
            "sqlite url is missing a file path".into(),
        ));
    }
    let stem = Path::new(path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("SQLite");
    Ok(ConnectionConfig::sqlite(stem, path))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                decoded.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn default_server_name(engine: EngineKind, database: &str, host: &str) -> String {
    if !database.is_empty() {
        database.to_string()
    } else if !host.is_empty() {
        host.to_string()
    } else {
        engine.label().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_postgres_url() {
        let config =
            parse_connection_url("postgres://app:s3cret@db.internal:5433/shop?sslmode=require")
                .unwrap();
        assert_eq!(config.engine, EngineKind::Postgres);
        assert_eq!(config.username, "app");
        assert_eq!(config.password, "s3cret");
        assert_eq!(config.host, "db.internal");
        assert_eq!(config.port, 5433);
        assert_eq!(config.database, "shop");
        assert_eq!(config.name, "shop");
        assert_eq!(config.ssl_mode, SslMode::Require);
        let debug = format!("{config:?}");
        assert!(!debug.contains("s3cret"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn parses_mysql_defaults_and_percent_encoding() {
        let config = parse_connection_url("mysql://root:p%40ss@127.0.0.1/analytics").unwrap();
        assert_eq!(config.engine, EngineKind::Mysql);
        assert_eq!(config.port, 3306);
        assert_eq!(config.database, "analytics");
        assert_eq!(config.password, "p@ss");
        assert_eq!(config.ssl_mode, SslMode::Prefer);

        let maria = parse_connection_url("mariadb://localhost/app?sslmode=verify-full").unwrap();
        assert_eq!(maria.engine, EngineKind::Mysql);
        assert_eq!(maria.ssl_mode, SslMode::Require);
    }

    #[test]
    fn parses_sqlite_forms() {
        let absolute = parse_connection_url("sqlite:///tmp/shop.db").unwrap();
        assert_eq!(absolute.engine, EngineKind::Sqlite);
        assert_eq!(absolute.file_path, "/tmp/shop.db");
        assert_eq!(absolute.name, "shop");

        let relative = parse_connection_url("sqlite://shop.db").unwrap();
        assert_eq!(relative.file_path, "shop.db");

        let nested = parse_connection_url("sqlite://relative/shop.db").unwrap();
        assert_eq!(nested.file_path, "relative/shop.db");

        let prefixed = parse_connection_url("sqlite:./data/shop.sqlite3").unwrap();
        assert_eq!(prefixed.file_path, "./data/shop.sqlite3");

        let bare = parse_connection_url("./data/shop.sqlite").unwrap();
        assert_eq!(bare.engine, EngineKind::Sqlite);

        let windows = parse_connection_url("sqlite:///C:/data/app.db").unwrap();
        assert_eq!(windows.file_path, "C:/data/app.db");
    }

    #[test]
    fn rejects_unknown_scheme() {
        assert!(parse_connection_url("redis://localhost").is_err());
        assert!(parse_connection_url("").is_err());
        assert!(parse_connection_url("postgres://").is_err());
    }
}
