use std::path::Path;

use url::Url;

use crate::config::{ConnectionConfig, EngineKind, SslMode};
use crate::{Error, Result};

/// Parse `postgres://`, `mysql://` / `mariadb://`, `sqlserver://` / `mssql://`,
/// `redis://` / `rediss://`, `sqlite://`, or a bare SQLite path, as well as
/// quoted strings, DSNs (`host=... user=...`), JDBC URLs, and env assignments (`DATABASE_URL=...`).
pub fn parse_connection_url(input: &str) -> Result<ConnectionConfig> {
    let cleaned = clean_input(input);
    if cleaned.is_empty() {
        return Err(Error::InvalidUrl("empty string".into()));
    }

    if let Some(path) = sqlite_without_authority(&cleaned) {
        return sqlite_config(path);
    }
    if looks_like_sqlite_path(&cleaned) {
        return sqlite_config(&cleaned);
    }
    if looks_like_key_value_dsn(&cleaned) {
        return parse_key_value_dsn(&cleaned);
    }

    let sanitized = sanitize_url_input(&cleaned);
    let parsed = Url::parse(&sanitized).map_err(|err| Error::InvalidUrl(err.to_string()))?;
    match parsed.scheme() {
        "postgres" | "postgresql" => parse_server(EngineKind::Postgres, 5432, &parsed),
        "mysql" | "mariadb" => parse_server(EngineKind::Mysql, 3306, &parsed),
        "sqlserver" | "mssql" => parse_server(EngineKind::SqlServer, 1433, &parsed),
        "redis" | "rediss" => parse_redis(&parsed),
        "sqlite" => sqlite_config(&sqlite_path_from_url(&parsed)?),
        other => Err(Error::InvalidUrl(format!("unsupported scheme {other}"))),
    }
}

fn clean_input(input: &str) -> String {
    let mut s = input.trim();
    s = strip_quotes(s);
    if let Some(rest) = s.strip_prefix("export ") {
        s = rest.trim();
    }
    for prefix in &["DATABASE_URL=", "DATABASE_URI=", "DB_URL=", "URI=", "URL="] {
        if let Some(idx) = s.find(prefix) {
            s = &s[idx + prefix.len()..].trim();
            s = strip_quotes(s);
            break;
        }
    }
    if let Some(rest) = s.strip_prefix("psql") {
        let mut rest = rest.trim();
        if let Some(d_rest) = rest.strip_prefix("-d") {
            rest = d_rest.trim();
        }
        s = strip_quotes(rest);
    }
    if let Some(rest) = s.strip_prefix("jdbc:") {
        s = rest.trim();
    }
    s.to_string()
}

fn strip_quotes(input: &str) -> &str {
    let s = input.trim();
    if (s.starts_with('"') && s.ends_with('"'))
        || (s.starts_with('\'') && s.ends_with('\''))
        || (s.starts_with('`') && s.ends_with('`'))
    {
        if s.len() >= 2 {
            &s[1..s.len() - 1].trim()
        } else {
            s
        }
    } else {
        s
    }
}

fn looks_like_key_value_dsn(input: &str) -> bool {
    if input.contains("://") {
        return false;
    }
    let lower = input.to_ascii_lowercase();
    (lower.contains("host=") || lower.contains("server=") || lower.contains("data source="))
        && (lower.contains("dbname=")
            || lower.contains("database=")
            || lower.contains("user=")
            || lower.contains("uid=")
            || lower.contains("port="))
}

fn parse_key_value_dsn(input: &str) -> Result<ConnectionConfig> {
    let mut host = String::new();
    let mut port = 0u16;
    let mut user = String::new();
    let mut password = String::new();
    let mut database = String::new();
    let mut ssl_mode = SslMode::Prefer;
    let mut engine = EngineKind::Postgres;
    let mut encrypt = false;
    let mut trust_server_certificate = false;

    let delimiter = if input.contains(';') { ';' } else { ' ' };
    for part in input.split(delimiter) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let value = strip_quotes(v.trim());
        match key.as_str() {
            "host" | "server" | "data source" | "addr" | "address" => host = value.to_string(),
            "port" => port = value.parse().unwrap_or(0),
            "dbname" | "database" | "initial catalog" | "db" => database = value.to_string(),
            "user" | "username" | "uid" | "user id" => user = value.to_string(),
            "password" | "pwd" => password = value.to_string(),
            "sslmode" | "ssl-mode" | "ssl" => {
                ssl_mode = match value.to_ascii_lowercase().as_str() {
                    "disable" | "disabled" | "false" | "0" => SslMode::Disable,
                    "allow" | "prefer" | "preferred" => SslMode::Prefer,
                    "require" | "required" | "true" | "1" => SslMode::Require,
                    "verify-ca" | "verify_ca" => SslMode::VerifyCa,
                    "verify-full" | "verify_full" => SslMode::VerifyFull,
                    _ => SslMode::Prefer,
                };
            }
            "encrypt" => {
                encrypt = matches!(
                    value.to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes" | "require"
                );
            }
            "trustservercertificate" | "trust_server_certificate" => {
                trust_server_certificate = matches!(
                    value.to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes"
                );
            }
            "driver" | "engine" => {
                let v_lower = value.to_ascii_lowercase();
                if v_lower.contains("mysql") || v_lower.contains("maria") {
                    engine = EngineKind::Mysql;
                } else if v_lower.contains("sql server") || v_lower.contains("mssql") {
                    engine = EngineKind::SqlServer;
                } else if v_lower.contains("postgres") {
                    engine = EngineKind::Postgres;
                } else if v_lower.contains("redis") {
                    engine = EngineKind::Redis;
                } else if v_lower.contains("sqlite") {
                    engine = EngineKind::Sqlite;
                }
            }
            _ => {}
        }
    }

    if host.is_empty() {
        return Err(Error::InvalidUrl("missing host or server in connection string".into()));
    }

    if port == 0 {
        port = engine.default_port();
    } else if engine == EngineKind::Postgres {
        if port == 3306 {
            engine = EngineKind::Mysql;
        } else if port == 1433 {
            engine = EngineKind::SqlServer;
        } else if port == 6379 {
            engine = EngineKind::Redis;
        }
    }

    let mut config = ConnectionConfig::new(default_server_name(engine, &database, &host), engine);
    config.host = host;
    config.port = port;
    config.username = user;
    config.password = password;
    config.database = database;
    config.ssl_mode = ssl_mode;
    config.encrypt = encrypt;
    config.trust_server_certificate = trust_server_certificate;
    Ok(config)
}

fn sanitize_url_input(input: &str) -> String {
    let with_scheme = if !input.contains("://") && (input.contains('@') || input.contains(':')) {
        format!("postgres://{input}")
    } else {
        input.to_string()
    };

    let Some(scheme_idx) = with_scheme.find("://") else {
        return with_scheme;
    };
    let scheme = &with_scheme[..scheme_idx];
    let rest = &with_scheme[scheme_idx + 3..];

    let path_start = rest.find('/').or_else(|| rest.find('?')).unwrap_or(rest.len());
    let authority = &rest[..path_start];
    let path_and_query = &rest[path_start..];

    let Some(last_at) = authority.rfind('@') else {
        return with_scheme;
    };

    let userinfo = &authority[..last_at];
    let host_and_port = &authority[last_at + 1..];

    let encoded_userinfo = if let Some(colon) = userinfo.find(':') {
        let user = &userinfo[..colon];
        let pass = &userinfo[colon + 1..];
        format!("{}:{}", encode_userinfo_component(user), encode_userinfo_component(pass))
    } else {
        encode_userinfo_component(userinfo)
    };

    format!("{scheme}://{encoded_userinfo}@{host_and_port}{path_and_query}")
}

fn encode_userinfo_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push(bytes[i + 1] as char);
            out.push(bytes[i + 2] as char);
            i += 3;
            continue;
        }
        match b {
            b'@' | b':' | b'#' | b'?' | b'/' | b'%' | b' ' | b'[' | b']' | b'\\' | b'^' => {
                out.push_str(&format!("%{:02X}", b));
            }
            _ => out.push(b as char),
        }
        i += 1;
    }
    out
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
    if engine == EngineKind::SqlServer {
        apply_mssql_ssl_flags(&mut config, parsed);
    }
    Ok(config)
}

fn parse_redis(parsed: &Url) -> Result<ConnectionConfig> {
    let host = parsed
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| Error::InvalidUrl("missing host".into()))?;
    let mut config = ConnectionConfig::new(
        default_server_name(EngineKind::Redis, "", host),
        EngineKind::Redis,
    );
    config.host = host.to_string();
    config.port = parsed.port().unwrap_or(6379);
    config.username = percent_decode(parsed.username());
    config.password = percent_decode(parsed.password().unwrap_or(""));
    let db = parsed.path().trim_matches('/');
    config.database = if db.is_empty() {
        "0".into()
    } else {
        db.to_string()
    };
    if parsed.scheme() == "rediss" {
        config.ssl_mode = SslMode::Require;
    } else {
        config.ssl_mode = ssl_mode_from_query(parsed).unwrap_or(SslMode::Disable);
        if config.ssl_mode == SslMode::Prefer {
            // Prefer is a no-op for Redis; plain TCP unless rediss/require.
            config.ssl_mode = SslMode::Disable;
        }
    }
    Ok(config)
}

fn apply_mssql_ssl_flags(config: &mut ConnectionConfig, parsed: &Url) {
    for (key, value) in parsed.query_pairs() {
        if key.eq_ignore_ascii_case("encrypt") {
            config.encrypt = matches!(
                value.to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "require"
            );
        }
        if key.eq_ignore_ascii_case("trustservercertificate")
            || key.eq_ignore_ascii_case("trust_server_certificate")
        {
            config.trust_server_certificate = matches!(
                value.to_ascii_lowercase().as_str(),
                "true" | "1" | "yes"
            );
        }
    }
    match config.ssl_mode {
        SslMode::Disable => {
            config.encrypt = false;
        }
        SslMode::Prefer | SslMode::Require => {
            config.encrypt = true;
            if !parsed
                .query_pairs()
                .any(|(k, _)| k.eq_ignore_ascii_case("trustservercertificate"))
            {
                config.trust_server_certificate = true;
            }
        }
        SslMode::VerifyCa | SslMode::VerifyFull => {
            config.encrypt = true;
            config.trust_server_certificate = false;
        }
    }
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
            "require" | "required" => SslMode::Require,
            "verify-ca" | "verify_ca" => SslMode::VerifyCa,
            "verify-full" | "verify_full" | "verify-identity" | "verify_identity" => {
                SslMode::VerifyFull
            }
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
    fn parses_verify_modes_without_collapsing_to_require() {
        let maria = parse_connection_url("mariadb://localhost/app?sslmode=verify-full").unwrap();
        assert_eq!(maria.engine, EngineKind::Mysql);
        assert_eq!(maria.ssl_mode, SslMode::VerifyFull);

        let pg = parse_connection_url("postgres://localhost/app?sslmode=verify-ca").unwrap();
        assert_eq!(pg.ssl_mode, SslMode::VerifyCa);
    }

    #[test]
    fn parses_mysql_defaults_and_percent_encoding() {
        let config = parse_connection_url("mysql://root:p%40ss@127.0.0.1/analytics").unwrap();
        assert_eq!(config.engine, EngineKind::Mysql);
        assert_eq!(config.port, 3306);
        assert_eq!(config.database, "analytics");
        assert_eq!(config.password, "p@ss");
        assert_eq!(config.ssl_mode, SslMode::Prefer);
    }

    #[test]
    fn parses_sqlserver_and_redis_urls() {
        let ms = parse_connection_url(
            "sqlserver://sa:Secret@db:1433/shop?encrypt=true&trustServerCertificate=true",
        )
        .unwrap();
        assert_eq!(ms.engine, EngineKind::SqlServer);
        assert_eq!(ms.port, 1433);
        assert!(ms.encrypt);
        assert!(ms.trust_server_certificate);

        let redis = parse_connection_url("redis://:pass@127.0.0.1:6379/2").unwrap();
        assert_eq!(redis.engine, EngineKind::Redis);
        assert_eq!(redis.database, "2");
        assert_eq!(redis.password, "pass");
        assert_eq!(redis.ssl_mode, SslMode::Disable);

        let rediss = parse_connection_url("rediss://127.0.0.1/0").unwrap();
        assert_eq!(rediss.ssl_mode, SslMode::Require);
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
        assert!(parse_connection_url("oracle://localhost").is_err());
        assert!(parse_connection_url("").is_err());
        assert!(parse_connection_url("postgres://").is_err());
    }

    #[test]
    fn parses_quoted_and_prefixed_urls() {
        let quoted = parse_connection_url("\"postgres://user:pass@localhost:5432/mydb\"").unwrap();
        assert_eq!(quoted.host, "localhost");
        assert_eq!(quoted.database, "mydb");
        assert_eq!(quoted.username, "user");
        assert_eq!(quoted.password, "pass");

        let env_url = parse_connection_url(
            "DATABASE_URL=\"postgresql://postgres:secret@db.host.com:5432/production?sslmode=require\"",
        )
        .unwrap();
        assert_eq!(env_url.host, "db.host.com");
        assert_eq!(env_url.ssl_mode, SslMode::Require);

        let psql_cmd = parse_connection_url("psql 'postgresql://admin:123@10.0.0.1:5432/app'").unwrap();
        assert_eq!(psql_cmd.host, "10.0.0.1");
        assert_eq!(psql_cmd.username, "admin");

        let jdbc = parse_connection_url("jdbc:postgresql://localhost:5432/analytics").unwrap();
        assert_eq!(jdbc.engine, EngineKind::Postgres);
        assert_eq!(jdbc.database, "analytics");
    }

    #[test]
    fn parses_passwords_with_special_characters_and_dotted_users() {
        let config = parse_connection_url(
            "postgresql://postgres.gcfngwgtelvpukrgsjdb:p@ss#word!123@aws-0-us-west-1.pooler.supabase.com:6543/postgres?sslmode=require",
        )
        .unwrap();
        assert_eq!(config.engine, EngineKind::Postgres);
        assert_eq!(config.username, "postgres.gcfngwgtelvpukrgsjdb");
        assert_eq!(config.password, "p@ss#word!123");
        assert_eq!(config.host, "aws-0-us-west-1.pooler.supabase.com");
        assert_eq!(config.port, 6543);
        assert_eq!(config.database, "postgres");
        assert_eq!(config.ssl_mode, SslMode::Require);
    }

    #[test]
    fn parses_key_value_dsn_strings() {
        let dsn = parse_connection_url(
            "host=db.example.com port=5432 dbname=shop user=postgres password=mysecret sslmode=require",
        )
        .unwrap();
        assert_eq!(dsn.engine, EngineKind::Postgres);
        assert_eq!(dsn.host, "db.example.com");
        assert_eq!(dsn.port, 5432);
        assert_eq!(dsn.database, "shop");
        assert_eq!(dsn.username, "postgres");
        assert_eq!(dsn.password, "mysecret");
        assert_eq!(dsn.ssl_mode, SslMode::Require);

        let semi = parse_connection_url(
            "Host=127.0.0.1;Port=3306;Database=analytics;Username=root;Password=rootpass;driver=mysql;",
        )
        .unwrap();
        assert_eq!(semi.engine, EngineKind::Mysql);
        assert_eq!(semi.host, "127.0.0.1");
        assert_eq!(semi.port, 3306);
        assert_eq!(semi.database, "analytics");
        assert_eq!(semi.username, "root");
        assert_eq!(semi.password, "rootpass");
    }
}
