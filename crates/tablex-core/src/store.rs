//! Saved connections live in a JSON file under the OS data directory.
//!
//! TODO(security): passwords are stored in that file (mode 0600 on Unix).
//! Move them to the OS keychain — macOS Keychain, Windows Credential Manager,
//! Linux Secret Service — and keep only a secret id in the JSON.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::ConnectionConfig;
use crate::Result;

/// Explicit appearance. TableX does not follow the OS theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Dark,
    Light,
}

impl Default for ThemePreference {
    fn default() -> Self {
        Self::Dark
    }
}

impl ThemePreference {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// One restored tab inside a named workspace.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedTab {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub connection_id: Option<Uuid>,
    #[serde(default)]
    pub sql: String,
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub table: String,
    #[serde(default)]
    pub mode: String,
}

/// Tabs that belong to one pane of a workspace.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedPane {
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_tab: usize,
}

/// Named snapshot of open panes, tabs, and connections.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedWorkspace {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub panes: Vec<SavedPane>,
    #[serde(default)]
    pub active_pane: usize,
    /// `horizontal` or `vertical`.
    #[serde(default = "default_axis")]
    pub axis: String,
}

/// A saved query snippet / favorite.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedQuery {
    pub id: Uuid,
    pub title: String,
    pub sql: String,
}

/// A statement from execution history.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedHistoryEntry {
    pub at: String,
    pub sql: String,
    #[serde(default)]
    pub failed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoreFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    theme: ThemePreference,
    connections: Vec<ConnectionConfig>,
    /// Last sidebar schema (or MySQL database / Redis DB) per connection.
    #[serde(default)]
    last_schemas: HashMap<Uuid, String>,
    /// When set, schema pickers include catalog schemas such as `pg_catalog`.
    #[serde(default)]
    show_system_schemas: bool,
    /// Left sidebar visibility. Default on for older files.
    #[serde(default = "default_true")]
    show_sidebar: bool,
    /// Right inspector starts hidden.
    #[serde(default)]
    show_inspector: bool,
    /// Statement log under the table footer. Default on for older files.
    #[serde(default = "default_true")]
    show_log: bool,
    /// Toolbar button ids. Empty means the built-in layout.
    #[serde(default)]
    toolbar_items: Vec<String>,
    #[serde(default)]
    workspaces: Vec<SavedWorkspace>,
    /// View Using Encoding selection (`utf-8`, `hex`, …).
    #[serde(default)]
    view_encoding: String,
    #[serde(default)]
    saved_queries: Vec<SavedQuery>,
    #[serde(default)]
    history: Vec<SavedHistoryEntry>,
}

fn default_true() -> bool {
    true
}

fn default_version() -> u32 {
    1
}

fn default_axis() -> String {
    "horizontal".into()
}

pub struct ConnectionStore {
    path: PathBuf,
    connections: Vec<ConnectionConfig>,
    theme: ThemePreference,
    last_schemas: HashMap<Uuid, String>,
    show_system_schemas: bool,
    show_sidebar: bool,
    show_inspector: bool,
    show_log: bool,
    toolbar_items: Vec<String>,
    workspaces: Vec<SavedWorkspace>,
    view_encoding: String,
    saved_queries: Vec<SavedQuery>,
    history: Vec<SavedHistoryEntry>,
}

impl ConnectionStore {
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        if !path.exists() {
            return Ok(Self {
                path,
                connections: Vec::new(),
                theme: ThemePreference::Dark,
                last_schemas: HashMap::new(),
                show_system_schemas: false,
                show_sidebar: true,
                show_inspector: false,
                show_log: true,
                toolbar_items: Vec::new(),
                workspaces: Vec::new(),
                view_encoding: String::new(),
                saved_queries: Vec::new(),
                history: Vec::new(),
            });
        }
        let text = fs::read_to_string(&path)?;
        let file: StoreFile = serde_json::from_str(&text)?;
        Ok(Self {
            path,
            connections: file.connections,
            theme: file.theme,
            last_schemas: file.last_schemas,
            show_system_schemas: file.show_system_schemas,
            show_sidebar: file.show_sidebar,
            show_inspector: file.show_inspector,
            show_log: file.show_log,
            toolbar_items: file.toolbar_items,
            workspaces: file.workspaces,
            view_encoding: file.view_encoding,
            saved_queries: file.saved_queries,
            history: file.history,
        })
    }

    pub fn load_default() -> Result<Self> {
        Self::load(default_store_path())
    }

    pub fn empty_default() -> Self {
        Self {
            path: default_store_path(),
            connections: Vec::new(),
            theme: ThemePreference::Dark,
            last_schemas: HashMap::new(),
            show_system_schemas: false,
            show_sidebar: true,
            show_inspector: false,
            show_log: true,
            toolbar_items: Vec::new(),
            workspaces: Vec::new(),
            view_encoding: String::new(),
            saved_queries: Vec::new(),
            history: Vec::new(),
        }
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let file = StoreFile {
            version: 1,
            theme: self.theme,
            connections: self
                .connections
                .iter()
                .map(ConnectionConfig::for_persistence)
                .collect(),
            last_schemas: self.last_schemas.clone(),
            show_system_schemas: self.show_system_schemas,
            show_sidebar: self.show_sidebar,
            show_inspector: self.show_inspector,
            show_log: self.show_log,
            toolbar_items: self.toolbar_items.clone(),
            workspaces: self.workspaces.clone(),
            view_encoding: self.view_encoding.clone(),
            saved_queries: self.saved_queries.clone(),
            history: self.history.clone(),
        };
        let text = serde_json::to_string_pretty(&file)? + "\n";
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, text)?;
        restrict_private(&tmp);
        fs::rename(&tmp, &self.path)?;
        restrict_private(&self.path);
        Ok(())
    }

    pub fn connections(&self) -> &[ConnectionConfig] {
        &self.connections
    }

    pub fn get(&self, id: Uuid) -> Option<&ConnectionConfig> {
        self.connections.iter().find(|config| config.id == id)
    }

    pub fn upsert(&mut self, config: ConnectionConfig) {
        if let Some(existing) = self
            .connections
            .iter_mut()
            .find(|item| item.id == config.id)
        {
            *existing = config;
        } else {
            self.connections.push(config);
        }
    }

    pub fn remove(&mut self, id: Uuid) -> Option<ConnectionConfig> {
        self.last_schemas.remove(&id);
        let index = self.connections.iter().position(|config| config.id == id)?;
        Some(self.connections.remove(index))
    }

    /// Schema last chosen in the sidebar for this connection, if any.
    pub fn last_schema(&self, id: Uuid) -> Option<&str> {
        self.last_schemas.get(&id).map(String::as_str)
    }

    pub fn remember_schema(&mut self, id: Uuid, schema: &str) {
        self.last_schemas.insert(id, schema.to_string());
    }

    pub fn show_system_schemas(&self) -> bool {
        self.show_system_schemas
    }

    pub fn set_show_system_schemas(&mut self, on: bool) {
        self.show_system_schemas = on;
    }

    /// `(sidebar, inspector, statement log)`.
    pub fn chrome(&self) -> (bool, bool, bool) {
        (self.show_sidebar, self.show_inspector, self.show_log)
    }

    pub fn set_chrome(&mut self, sidebar: bool, inspector: bool, log: bool) {
        self.show_sidebar = sidebar;
        self.show_inspector = inspector;
        self.show_log = log;
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn theme(&self) -> ThemePreference {
        self.theme
    }

    pub fn set_theme(&mut self, theme: ThemePreference) {
        self.theme = theme;
    }

    /// Empty means the built-in toolbar.
    pub fn toolbar_items(&self) -> &[String] {
        &self.toolbar_items
    }

    pub fn set_toolbar_items(&mut self, items: Vec<String>) {
        self.toolbar_items = items;
    }

    pub fn workspaces(&self) -> &[SavedWorkspace] {
        &self.workspaces
    }

    pub fn set_workspaces(&mut self, workspaces: Vec<SavedWorkspace>) {
        self.workspaces = workspaces;
    }

    pub fn view_encoding(&self) -> &str {
        &self.view_encoding
    }

    pub fn set_view_encoding(&mut self, encoding: &str) {
        self.view_encoding = encoding.to_string();
    }

    pub fn saved_queries(&self) -> &[SavedQuery] {
        &self.saved_queries
    }

    pub fn set_saved_queries(&mut self, queries: Vec<SavedQuery>) {
        self.saved_queries = queries;
    }

    pub fn add_saved_query(&mut self, title: String, sql: String) -> Uuid {
        let id = Uuid::new_v4();
        self.saved_queries.push(SavedQuery { id, title, sql });
        id
    }

    pub fn remove_saved_query(&mut self, id: Uuid) -> bool {
        if let Some(pos) = self.saved_queries.iter().position(|q| q.id == id) {
            self.saved_queries.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn history(&self) -> &[SavedHistoryEntry] {
        &self.history
    }

    pub fn set_history(&mut self, history: Vec<SavedHistoryEntry>) {
        self.history = history;
    }

    pub fn push_history(&mut self, at: String, sql: String, failed: bool) {
        // Avoid duplicate consecutive entries if same query is run repeatedly
        if let Some(last) = self.history.last() {
            if last.sql == sql && last.failed == failed {
                return;
            }
        }
        self.history.push(SavedHistoryEntry { at, sql, failed });
        if self.history.len() > 300 {
            let drop_count = self.history.len() - 300;
            self.history.drain(0..drop_count);
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }
}

pub fn default_store_path() -> PathBuf {
    data_dir().join("connections.json")
}

pub fn demo_database_path() -> PathBuf {
    data_dir().join("demo").join("tablex-demo.db")
}

fn data_dir() -> PathBuf {
    directories::ProjectDirs::from("dev", "AlphaXLab", "TableX")
        .map(|dirs| dirs.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn restrict_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{EngineKind, SslMode};

    #[test]
    fn round_trips_connections_and_keeps_the_file_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut store = ConnectionStore::load(&path).unwrap();
        let mut config = ConnectionConfig::new("local", EngineKind::Postgres);
        config.password = "s3cret".to_string();
        config.username = "app".to_string();
        config.database = "shop".to_string();
        config.ssl_mode = SslMode::Disable;
        let id = config.id;
        store.upsert(config);
        store.save().unwrap();

        let loaded = ConnectionStore::load(&path).unwrap();
        let saved = loaded.get(id).unwrap();
        assert_eq!(saved.password, "s3cret");
        assert_eq!(saved.username, "app");
        assert_eq!(saved.ssl_mode, SslMode::Disable);
        assert!(!format!("{saved:?}").contains("s3cret"));
        assert_eq!(loaded.theme(), ThemePreference::Dark);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let mut loaded = loaded;
        loaded.remove(id);
        loaded.save().unwrap();
        assert!(ConnectionStore::load(&path)
            .unwrap()
            .connections()
            .is_empty());
    }

    #[test]
    fn remembers_the_last_schema_and_system_flag() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut store = ConnectionStore::load(&path).unwrap();
        let id = Uuid::new_v4();
        store.remember_schema(id, "billing");
        store.set_show_system_schemas(true);
        store.save().unwrap();

        let loaded = ConnectionStore::load(&path).unwrap();
        assert_eq!(loaded.last_schema(id), Some("billing"));
        assert!(loaded.show_system_schemas());

        let legacy = r#"{"version":1,"connections":[]}"#;
        let legacy_path = dir.path().join("legacy.json");
        fs::write(&legacy_path, legacy).unwrap();
        let legacy_store = ConnectionStore::load(&legacy_path).unwrap();
        assert!(legacy_store.last_schema(id).is_none());
        assert!(!legacy_store.show_system_schemas());
        assert_eq!(legacy_store.chrome(), (true, false, true));
        assert!(legacy_store.toolbar_items().is_empty());
        assert!(legacy_store.workspaces().is_empty());
        assert!(legacy_store.view_encoding().is_empty());
    }

    #[test]
    fn remembers_toolbar_encoding_and_workspaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut store = ConnectionStore::load(&path).unwrap();
        store.set_toolbar_items(vec!["sql".into(), "refresh".into()]);
        store.set_view_encoding("hex");
        let id = Uuid::new_v4();
        store.set_workspaces(vec![SavedWorkspace {
            id,
            name: "Billing".into(),
            panes: vec![SavedPane {
                tabs: vec![SavedTab {
                    kind: "query".into(),
                    title: "SQL Query".into(),
                    connection_id: None,
                    sql: "select 1".into(),
                    schema: String::new(),
                    table: String::new(),
                    mode: "data".into(),
                }],
                active_tab: 0,
            }],
            active_pane: 0,
            axis: "vertical".into(),
        }]);
        store.save().unwrap();
        let loaded = ConnectionStore::load(&path).unwrap();
        assert_eq!(
            loaded.toolbar_items(),
            &["sql".to_string(), "refresh".to_string()]
        );
        assert_eq!(loaded.view_encoding(), "hex");
        assert_eq!(loaded.workspaces().len(), 1);
        assert_eq!(loaded.workspaces()[0].name, "Billing");
        assert_eq!(loaded.workspaces()[0].axis, "vertical");
        assert_eq!(loaded.workspaces()[0].panes[0].tabs[0].sql, "select 1");
    }
}
