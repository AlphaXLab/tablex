use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// Database engines wired in TableX.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Postgres,
    Mysql,
    Sqlite,
    #[serde(alias = "mssql", alias = "sqlserver")]
    SqlServer,
    Redis,
}

impl EngineKind {
    pub fn all() -> [Self; 5] {
        [
            Self::Postgres,
            Self::Mysql,
            Self::Sqlite,
            Self::SqlServer,
            Self::Redis,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL / MariaDB",
            Self::Sqlite => "SQLite",
            Self::SqlServer => "SQL Server",
            Self::Redis => "Redis",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Postgres => "PG",
            Self::Mysql => "MY",
            Self::Sqlite => "SL",
            Self::SqlServer => "MS",
            Self::Redis => "RD",
        }
    }

    /// Two-letter mark drawn inside the round engine badge.
    pub fn badge(self) -> &'static str {
        match self {
            Self::Postgres => "Pg",
            Self::Mysql => "My",
            Self::Sqlite => "Sl",
            Self::SqlServer => "Ms",
            Self::Redis => "Rd",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::Mysql => 3306,
            Self::Sqlite => 0,
            Self::SqlServer => 1433,
            Self::Redis => 6379,
        }
    }

    /// True for engines that connect over a host/port (not a local file).
    pub fn is_network(self) -> bool {
        !matches!(self, Self::Sqlite)
    }

    /// SSH tunneling is available for every network engine.
    pub fn supports_ssh(self) -> bool {
        self.is_network()
    }

    pub fn is_redis(self) -> bool {
        matches!(self, Self::Redis)
    }

    /// Relational SQL engines (not Redis, not a special key-value mode).
    pub fn is_sql(self) -> bool {
        !matches!(self, Self::Redis)
    }
}

/// TLS preference for network engines.
///
/// Postgres maps 1:1. MySQL maps `VerifyFull` to `VerifyIdentity`. SQL Server
/// uses encrypt / trust-server-certificate derived from these modes. Redis uses
/// Disable for plain TCP and Require+ for TLS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SslMode {
    Disable,
    Prefer,
    Require,
    VerifyCa,
    VerifyFull,
}

impl Default for SslMode {
    fn default() -> Self {
        Self::Prefer
    }
}

impl SslMode {
    pub fn all() -> [Self; 5] {
        [
            Self::Disable,
            Self::Prefer,
            Self::Require,
            Self::VerifyCa,
            Self::VerifyFull,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::Prefer => "prefer",
            Self::Require => "require",
            Self::VerifyCa => "verify-ca",
            Self::VerifyFull => "verify-full",
        }
    }

    /// TablePlus-style uppercase label for the connection dialog.
    pub fn dialog_label(self) -> &'static str {
        match self {
            Self::Disable => "DISABLE",
            Self::Prefer => "PREFERRED",
            Self::Require => "REQUIRE",
            Self::VerifyCa => "VERIFY CA",
            Self::VerifyFull => "VERIFY FULL",
        }
    }

    /// True when the mode encrypts the wire (or prefers encryption).
    pub fn wants_tls(self) -> bool {
        !matches!(self, Self::Disable)
    }
}

/// How SSH authentication is performed when Over SSH is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthMethod {
    #[default]
    Password,
    PrivateKey,
    Agent,
}

impl SshAuthMethod {
    pub fn all() -> [Self; 3] {
        [Self::Password, Self::PrivateKey, Self::Agent]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Password => "Password",
            Self::PrivateKey => "Private key",
            Self::Agent => "SSH agent",
        }
    }
}

/// Color swatch next to a saved connection (TablePlus-style status color).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StatusColor {
    #[default]
    Default,
    Grey,
    Blue,
    Gold,
    Green,
    Red,
}

impl StatusColor {
    pub fn all() -> [Self; 6] {
        [
            Self::Default,
            Self::Grey,
            Self::Blue,
            Self::Gold,
            Self::Green,
            Self::Red,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Grey => "grey",
            Self::Blue => "blue",
            Self::Gold => "gold",
            Self::Green => "green",
            Self::Red => "red",
        }
    }
}

/// How the password field is persisted.
///
/// `store_in_config` writes the secret into `connections.json` (mode 0600).
/// `keychain` keeps it beside that file on Linux (`keychain.json`, mode 0600)
/// and in the macOS keychain via `security`. `ask_every_time` stores nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PasswordStorage {
    #[default]
    StoreInConfig,
    AskEveryTime,
    Keychain,
}

impl PasswordStorage {
    pub fn all() -> [Self; 3] {
        [Self::StoreInConfig, Self::AskEveryTime, Self::Keychain]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::StoreInConfig => "Store in TableX config",
            Self::AskEveryTime => "Ask every time",
            Self::Keychain => "Save in Keychain",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::StoreInConfig => "Save in config",
            Self::AskEveryTime => "Ask every time",
            Self::Keychain => "Save in Keychain",
        }
    }

    /// Secrets with these modes are omitted from `connections.json`.
    pub fn keeps_secrets_out_of_config(self) -> bool {
        matches!(self, Self::AskEveryTime | Self::Keychain)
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
    /// Tag shown in the connection list and toolbar pill (`local`, `production`, …).
    #[serde(default)]
    pub environment: Environment,
    /// Optional status color swatch for the connection list.
    #[serde(default)]
    pub status_color: StatusColor,
    #[serde(default = "localhost")]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    /// Whether [`Self::password`] (and SSH secrets) are written to the connection file.
    #[serde(default)]
    pub password_storage: PasswordStorage,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub ssl_mode: SslMode,
    #[serde(default)]
    pub ssl_key: String,
    #[serde(default)]
    pub ssl_cert: String,
    #[serde(default)]
    pub ssl_ca: String,
    /// SQL Server: encrypt the TDS session. Ignored by other engines.
    #[serde(default)]
    pub encrypt: bool,
    /// SQL Server: skip certificate validation when encrypting. Ignored by others.
    #[serde(default)]
    pub trust_server_certificate: bool,
    /// Open a local port-forward through an SSH bastion before connecting.
    #[serde(default)]
    pub over_ssh: bool,
    #[serde(default)]
    pub ssh_host: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    #[serde(default)]
    pub ssh_user: String,
    #[serde(default)]
    pub ssh_password: String,
    #[serde(default)]
    pub ssh_auth: SshAuthMethod,
    #[serde(default)]
    pub ssh_private_key: String,
    #[serde(default)]
    pub ssh_passphrase: String,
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

fn default_ssh_port() -> u16 {
    22
}

impl ConnectionConfig {
    pub fn new(name: impl Into<String>, engine: EngineKind) -> Self {
        let mut config = Self {
            id: Uuid::new_v4(),
            name: name.into(),
            engine,
            group: default_group(),
            environment: Environment::Local,
            status_color: StatusColor::Default,
            host: "localhost".to_string(),
            port: engine.default_port(),
            username: String::new(),
            password: String::new(),
            password_storage: PasswordStorage::StoreInConfig,
            database: String::new(),
            ssl_mode: SslMode::Prefer,
            ssl_key: String::new(),
            ssl_cert: String::new(),
            ssl_ca: String::new(),
            encrypt: false,
            trust_server_certificate: false,
            over_ssh: false,
            ssh_host: String::new(),
            ssh_port: 22,
            ssh_user: String::new(),
            ssh_password: String::new(),
            ssh_auth: SshAuthMethod::Password,
            ssh_private_key: String::new(),
            ssh_passphrase: String::new(),
            file_path: String::new(),
            create_if_missing: false,
        };
        if engine == EngineKind::SqlServer {
            config.encrypt = true;
            config.trust_server_certificate = true;
            config.ssl_mode = SslMode::Require;
        }
        if engine == EngineKind::Redis {
            config.database = "0".into();
            config.ssl_mode = SslMode::Disable;
        }
        config
    }

    /// Config written to disk. Clears secrets for ask-every-time and keychain.
    pub fn for_persistence(&self) -> Self {
        let mut config = self.clone();
        if config.password_storage.keeps_secrets_out_of_config() {
            config.password.clear();
            config.ssh_password.clear();
            config.ssh_passphrase.clear();
        }
        config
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
            EngineKind::Postgres
            | EngineKind::Mysql
            | EngineKind::SqlServer
            | EngineKind::Redis => {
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
            .field("status_color", &self.status_color)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("password_storage", &self.password_storage)
            .field("database", &self.database)
            .field("ssl_mode", &self.ssl_mode)
            .field("ssl_key", &self.ssl_key)
            .field("ssl_cert", &self.ssl_cert)
            .field("ssl_ca", &self.ssl_ca)
            .field("encrypt", &self.encrypt)
            .field("trust_server_certificate", &self.trust_server_certificate)
            .field("over_ssh", &self.over_ssh)
            .field("ssh_host", &self.ssh_host)
            .field("ssh_port", &self.ssh_port)
            .field("ssh_user", &self.ssh_user)
            .field("ssh_password", &"<redacted>")
            .field("ssh_auth", &self.ssh_auth)
            .field("ssh_private_key", &self.ssh_private_key)
            .field("ssh_passphrase", &"<redacted>")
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
        assert!(!config.over_ssh);
        assert_eq!(config.ssh_port, 22);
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
        assert_eq!(server.engine.badge(), "My");
        assert_eq!(EngineKind::Sqlite.badge(), "Sl");
        assert_eq!(EngineKind::SqlServer.badge(), "Ms");
        assert_eq!(EngineKind::Redis.badge(), "Rd");
    }

    #[test]
    fn sql_server_defaults_encrypt_and_trust() {
        let config = ConnectionConfig::new("ms", EngineKind::SqlServer);
        assert!(config.encrypt);
        assert!(config.trust_server_certificate);
        assert_eq!(config.port, 1433);
    }

    #[test]
    fn persistence_clears_ssh_secrets_with_ask_every_time() {
        let mut config = ConnectionConfig::new("pg", EngineKind::Postgres);
        config.password = "db-secret".into();
        config.ssh_password = "ssh-secret".into();
        config.ssh_passphrase = "key-phrase".into();
        config.password_storage = PasswordStorage::AskEveryTime;
        let saved = config.for_persistence();
        assert!(saved.password.is_empty());
        assert!(saved.ssh_password.is_empty());
        assert!(saved.ssh_passphrase.is_empty());

        config.password_storage = PasswordStorage::Keychain;
        config.password = "db-secret".into();
        let saved = config.for_persistence();
        assert!(saved.password.is_empty());
        assert!(saved.ssh_password.is_empty());
        assert_eq!(saved.password_storage, PasswordStorage::Keychain);
        assert_eq!(PasswordStorage::Keychain.label(), "Save in Keychain");
    }
}
