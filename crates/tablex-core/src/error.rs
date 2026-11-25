use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
    #[error("invalid connection url: {0}")]
    InvalidUrl(String),
    #[error("invalid identifier")]
    InvalidIdent,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

impl Error {
    pub fn msg(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}

/// Replace a secret with a fixed mask so connect failures can be shown in the UI.
pub fn redact_secret(message: impl Into<String>, secret: &str) -> String {
    let message = message.into();
    if secret.is_empty() {
        return message;
    }
    // Avoid mangling identifiers when the secret is short (< 4 chars).
    if secret.len() < 4 {
        let mut out = message.clone();
        for pattern in [
            format!(":{secret}@"),
            format!("'{secret}'"),
            format!("\"{secret}\""),
            format!(" {secret} "),
        ] {
            let masked = pattern.replace(secret, "******");
            out = out.replace(&pattern, &masked);
        }
        return out;
    }

    // Avoid redacting the username/role name when it happens to match the password.
    let mut out = String::new();
    let mut rest = message.as_str();
    while let Some(idx) = rest.find(secret) {
        let prefix = &rest[..idx];
        let is_user_context = prefix.ends_with("user \"")
            || prefix.ends_with("role \"")
            || prefix.ends_with("user '")
            || prefix.ends_with("role '")
            || prefix.ends_with("user ")
            || prefix.ends_with("role ");
        if is_user_context {
            out.push_str(&rest[..idx + secret.len()]);
        } else {
            out.push_str(prefix);
            out.push_str("******");
        }
        rest = &rest[idx + secret.len()..];
    }
    out.push_str(rest);
    out
}

/// Short title plus one detail line for the connection dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectErrorDisplay {
    pub title: String,
    pub detail: String,
}

/// Turn a raw driver / sqlx error into a readable title and detail.
///
/// Strips internal source paths and trailing `at line N` / `of …` locations so
/// the dialog can show something like "Password authentication failed" instead
/// of a dump.
pub fn format_connect_error(message: impl AsRef<str>) -> ConnectErrorDisplay {
    let raw = message.as_ref().trim();
    let cleaned = clean_driver_message(raw);
    let title = connect_error_title(&cleaned);
    let detail = cleaned;
    ConnectErrorDisplay { title, detail }
}

fn clean_driver_message(message: &str) -> String {
    let mut text = message.trim().to_string();

    // sqlx often wraps: "error returned from database: …"
    for prefix in [
        "error returned from database: ",
        "error returned from database ",
        "Database error: ",
        "error communicating with database: ",
        "pool timed out while waiting for an open connection: ",
    ] {
        if let Some(rest) = text
            .strip_prefix(prefix)
            .or_else(|| text.strip_prefix(&prefix.to_ascii_lowercase()))
        {
            text = rest.trim().to_string();
            break;
        }
        let lower = text.to_ascii_lowercase();
        let pref = prefix.to_ascii_lowercase();
        if let Some(idx) = lower.find(&pref) {
            text = text[idx + prefix.len()..].trim().to_string();
            break;
        }
    }

    // Drop "at line N" / "at /path/…" / "of /path/file.rs:123" style noise.
    if let Some(idx) = find_location_noise(&text) {
        text = text[..idx].trim_end().trim_end_matches(':').trim().to_string();
    }

    // Collapse whitespace.
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        message.trim().to_string()
    } else {
        collapsed
    }
}

fn find_location_noise(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let mut best: Option<usize> = None;
    for marker in [" at line ", " at /", " of /", " in /"] {
        if let Some(idx) = lower.find(marker) {
            best = Some(best.map_or(idx, |b| b.min(idx)));
        }
    }
    // "…rs:123:" or trailing "(/path/file.rs:45)"
    if let Some(idx) = lower.rfind(".rs:") {
        if idx > 0 {
            // walk back to space or '('
            let start = text[..idx]
                .rfind(|c: char| c.is_whitespace() || c == '(')
                .map(|i| i)
                .unwrap_or(idx);
            best = Some(best.map_or(start, |b| b.min(start)));
        }
    }
    best
}

fn connect_error_title(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("ssh:") || lower.starts_with("ssh ") {
        if lower.contains("auth") || lower.contains("permission denied") || lower.contains("password")
        {
            return "SSH authentication failed".into();
        }
        if lower.contains("host key") || lower.contains("unknown host") {
            return "SSH host key error".into();
        }
        if lower.contains("connection refused") || lower.contains("unreachable") {
            return "SSH host unreachable".into();
        }
        return "SSH tunnel failed".into();
    }
    if lower.contains("password authentication failed")
        || lower.contains("access denied for user")
        || lower.contains("authentication failed")
        || lower.contains("login failed for user")
        || lower.contains("wrongpass")
        || lower.contains("invalid password")
        || lower.contains("noauth")
    {
        return "Password authentication failed".into();
    }
    if lower.contains("connection refused") {
        return "Connection refused".into();
    }
    if lower.contains("timeout") || lower.contains("timed out") {
        return "Connection timed out".into();
    }
    if lower.contains("does not exist") && lower.contains("database") {
        return "Database does not exist".into();
    }
    if lower.contains("unknown database") {
        return "Database does not exist".into();
    }
    if lower.contains("cannot open database") {
        return "Database does not exist".into();
    }
    if lower.contains("role") && lower.contains("does not exist") {
        return "Role does not exist".into();
    }
    if lower.contains("certificate")
        || lower.contains("hostname")
            && (lower.contains("mismatch") || lower.contains("verify"))
        || lower.contains("ssl")
        || lower.contains("tls")
    {
        return "TLS / SSL error".into();
    }
    if lower.contains("no such file") || lower.contains("unable to open") {
        return "Database file not found".into();
    }
    if lower.contains("host is required") || lower.contains("file path is required") {
        return "Missing connection details".into();
    }

    // First sentence, capped.
    let first = detail
        .split(['.', '\n'])
        .next()
        .unwrap_or(detail)
        .trim();
    let mut title = first.chars().take(72).collect::<String>();
    if title.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        let mut chars = title.chars();
        if let Some(c) = chars.next() {
            title = c.to_ascii_uppercase().to_string() + chars.as_str();
        }
    }
    if title.is_empty() {
        "Connection failed".into()
    } else {
        title
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_only_the_secret() {
        let message = redact_secret("password hunter2 rejected", "hunter2");
        assert_eq!(message, "password ****** rejected");
        assert_eq!(redact_secret("no secret here", ""), "no secret here");

        // Does not mangle identifiers when password is short:
        assert_eq!(
            redact_secret("table qa.customers_copy1 failed", "qa"),
            "table qa.customers_copy1 failed"
        );
        assert_eq!(
            redact_secret("postgres://user:qa@localhost", "qa"),
            "postgres://user:******@localhost"
        );

        // Does not mangle user/role name when password equals username:
        assert_eq!(
            redact_secret("role \"postgres\" does not exist", "postgres"),
            "role \"postgres\" does not exist"
        );
    }

    #[test]
    fn formats_postgres_password_error() {
        let display = format_connect_error(
            "error returned from database: password authentication failed for user \"postgres\" at line 331",
        );
        assert_eq!(display.title, "Password authentication failed");
        assert_eq!(
            display.detail,
            "password authentication failed for user \"postgres\""
        );
        assert!(!display.detail.contains("at line"));
    }

    #[test]
    fn formats_mysql_access_denied() {
        let display = format_connect_error(
            "error returned from database: Access denied for user 'tablex'@'localhost' (using password: YES)",
        );
        assert_eq!(display.title, "Password authentication failed");
        assert!(display.detail.to_ascii_lowercase().contains("access denied"));
    }

    #[test]
    fn strips_source_path_noise() {
        let display = format_connect_error(
            "connection refused (os error 111) of /home/runner/work/tablex/crates/drivers/src/postgres.rs:44:",
        );
        assert_eq!(display.title, "Connection refused");
        assert!(!display.detail.contains(".rs:"));
        assert!(!display.detail.contains("/home/"));
    }

    #[test]
    fn formats_sqlserver_login_and_ssh_failures() {
        let ms = format_connect_error("Login failed for user 'sa'.");
        assert_eq!(ms.title, "Password authentication failed");

        let ssh = format_connect_error("SSH: authentication failed for user jump");
        assert_eq!(ssh.title, "SSH authentication failed");
    }
}
