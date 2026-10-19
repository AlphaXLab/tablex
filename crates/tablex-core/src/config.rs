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

    /// Two-letter mark drawn inside the round engine badge.
    pub fn badge(self) -> &'static str {
        match self {
            Self::Postgres => "Pg",
            Self::Mysql => "Ms",
            Self::Sqlite => "Sl",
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

/// Where a saved connection is used. The tag is colored in the connection list,
/// and `production` tints the workspace so a live database is obvious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    Local,
    Development,
    Staging,
    Production,
}

impl Default for Environment {
    fn default() -> Self {
        Self::Local
    }
}

impl Environment {
    pub fn all() -> [Self; 4] {
        [
            Self::Local,
            Self::Development,
            Self::Staging,
            Self::Production,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Development => "development",
            Self::Staging => "staging",
            Self::Production => "production",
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
    /// Connection-manager group, such as "Local" or "Production".
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default)]
    pub environment: Environment,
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

fn default_group() -> String {
    "Connections".to_string()
}

impl ConnectionConfig {
    pub fn new(name: impl Into<String>, engine: EngineKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            engine,
            group: default_group(),
            environment: Environment::Local,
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

    pub fn group_label(&self) -> String {
        let trimmed = self.group.trim();
        if trimmed.is_empty() {
            "Connections".to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Host, database, or file path shown under the connection name.
    pub fn subtitle(&self) -> String {
        match self.engine {
            EngineKind::Sqlite => {
                if self.file_path.trim().is_empty() {
                    "SQLite".to_string()
                } else {
                    self.file_path.clone()
                }
            }
            EngineKind::Postgres | EngineKind::Mysql => {
                let host = if self.host.trim().is_empty() {
                    "localhost".to_string()
                } else if self.port == 0 {
                    self.host.clone()
                } else {
                    format!("{}:{}", self.host, self.port)
                };
                if self.database.trim().is_empty() {
                    host
                } else {
                    format!("{host} · {}", self.database.trim())
                }
            }
        }
    }
}

impl fmt::Debug for ConnectionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("engine", &self.engine)
            .field("group", &self.group)
            .field("environment", &self.environment)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_json_defaults_group_and_environment() {
        let json = r#"{
            "id": "7b1b4b2a-6c1e-4d3a-9f0e-1234567890ab",
            "name": "shop",
            "engine": "postgres"
        }"#;
        let config: ConnectionConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.group, "Connections");
        assert_eq!(config.environment, Environment::Local);
        assert_eq!(config.host, "localhost");
        assert_eq!(config.engine.badge(), "Pg");
    }

    #[test]
    fn subtitle_uses_the_file_or_the_server_target() {
        let sqlite = ConnectionConfig::sqlite("demo", "/tmp/tablex-demo.db");
        assert_eq!(sqlite.subtitle(), "/tmp/tablex-demo.db");
        assert_eq!(sqlite.group_label(), "Connections");

        let mut server = ConnectionConfig::new("shop", EngineKind::Mysql);
        server.host = "127.0.0.1".into();
        server.port = 3306;
        server.database = "shop".into();
        assert_eq!(server.subtitle(), "127.0.0.1:3306 · shop");
        assert_eq!(server.engine.badge(), "Ms");
        assert_eq!(EngineKind::Sqlite.badge(), "Sl");
    }
}
