use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// Database engines wired in TableX v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Postgres,
    Mysql,
    Sqlite,
}

impl EngineKind {
    pub fn all() -> [Self; 3] {
        [Self::Postgres, Self::Mysql, Self::Sqlite]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL / MariaDB",
            Self::Sqlite => "SQLite",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Postgres => "PG",
            Self::Mysql => "MY",
            Self::Sqlite => "SL",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::Mysql => 3306,
            Self::Sqlite => 0,
        }
    }
}

/// TLS preference for PostgreSQL and MySQL.
///
/// `verify-ca` and `verify-full` in a URL are stored as [`SslMode::Require`].
/// v1 does not pin a custom CA or check hostnames beyond what the driver does
/// for `require`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SslMode {
    Disable,
    Prefer,
    Require,
}

impl Default for SslMode {
    fn default() -> Self {
        Self::Prefer
    }
}

impl SslMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::Prefer => "prefer",
            Self::Require => "require",
        }
    }
}

/// A named connection. Passwords are part of the struct so the session can
/// log in; [`Debug`] redacts them. Persistence is a separate concern — see
/// [`crate::ConnectionStore`].
#[derive(Clone, Serialize, Deserialize)]
pub struct ConnectionConfig {
    pub id: Uuid,
    pub name: String,
    pub engine: EngineKind,
    #[serde(default = "localhost")]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub ssl_mode: SslMode,
    #[serde(default)]
    pub file_path: String,
    /// When true, a missing SQLite file is created. Server engines ignore this.
    #[serde(default)]
    pub create_if_missing: bool,
}

fn localhost() -> String {
    "localhost".to_string()
}

impl ConnectionConfig {
    pub fn new(name: impl Into<String>, engine: EngineKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            engine,
            host: "localhost".to_string(),
            port: engine.default_port(),
            username: String::new(),
            password: String::new(),
            database: String::new(),
            ssl_mode: SslMode::Prefer,
            file_path: String::new(),
            create_if_missing: false,
        }
    }

    pub fn sqlite(name: impl Into<String>, path: impl Into<String>) -> Self {
        let mut config = Self::new(name, EngineKind::Sqlite);
        config.file_path = path.into();
        config.port = 0;
        config
    }
}

impl fmt::Debug for ConnectionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("engine", &self.engine)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("database", &self.database)
            .field("ssl_mode", &self.ssl_mode)
            .field("file_path", &self.file_path)
            .field("create_if_missing", &self.create_if_missing)
            .finish()
    }
}
