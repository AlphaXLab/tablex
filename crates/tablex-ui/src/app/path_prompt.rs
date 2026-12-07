//! In-app path field for every native file dialog.
//!
//! Linux file dialogs shell out to zenity. With zenity missing they return
//! `None`, which is the same as Cancel, so Import SQL Dump and the other
//! pickers used to do nothing. This prompt is the fallback: a centered path
//! field that then runs the same action.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2};
use tablex_core::{ConnectionConfig, EngineKind, Environment};
use uuid::Uuid;

use super::files::{self, PickKind};
use super::TableXApp;

#[derive(Clone)]
pub(super) struct PathPrompt {
    title: String,
    path: String,
    confirm: &'static str,
    /// Grab the text field once, on the frame the prompt opens.
    focus: bool,
    purpose: PathPurpose,
}

#[derive(Clone)]
pub(super) enum PathPurpose {
    SqlDump,
    ImportAdd,
    ImportOutput,
    ImportJobSave,
    ImportJobOpen,
    ExportBrowse {
        folder: bool,
    },
    /// Output was empty when Export was pressed. Fill it, then start the export.
    ExportThenGo {
        folder: bool,
    },
    SaveAsBrowse,
    Diagram,
    SqliteBrowse,
    SslCa,
    SslCert,
    SslKey,
    SshKey,
    OpenSqlite,
    Backup {
        id: Uuid,
    },
    Restore {
        id: Uuid,
    },
}

impl PathPurpose {
    fn title(&self) -> &'static str {
        match self {
            Self::SqlDump => "Import SQL dump",
            Self::ImportAdd => "Add file",
            Self::ImportOutput => "Output folder",
            Self::ImportJobSave => "Save import job",
            Self::ImportJobOpen => "Open import job",
            Self::ExportBrowse { folder: true } | Self::ExportThenGo { folder: true } => {
                "Export tables"
            }
            Self::ExportBrowse { folder: false } | Self::ExportThenGo { folder: false } => "Export",
            Self::SaveAsBrowse => "Save SQL",
            Self::Diagram => "Export ER diagram",
            Self::SqliteBrowse => "SQLite database",
            Self::SslCa => "CA certificate",
            Self::SslCert => "Client certificate",
            Self::SslKey => "Client key",
            Self::SshKey => "SSH private key",
            Self::OpenSqlite => "Open",
            Self::Backup { .. } => "Backup SQLite database",
            Self::Restore { .. } => "Restore SQLite database",
        }
    }

    fn confirm(&self) -> &'static str {
        match self {
            Self::SqlDump => "Import",
            Self::ImportAdd => "Add",
            Self::ImportJobSave | Self::SaveAsBrowse => "Save",
            Self::Backup { .. } => "Backup",
            Self::Restore { .. } => "Restore",
            Self::Diagram | Self::ExportThenGo { .. } => "Export",
            Self::OpenSqlite | Self::ImportJobOpen => "Open",
            _ => "Choose",
        }
    }

    fn pick_kind(&self) -> PickKind {
        match self {
            Self::SqlDump => PickKind::OpenFile,
            Self::ImportOutput
            | Self::ExportBrowse { folder: true }
            | Self::ExportThenGo { folder: true } => PickKind::Folder,
            Self::ExportBrowse { folder: false }
            | Self::ExportThenGo { folder: false }
            | Self::SaveAsBrowse
            | Self::Diagram
            | Self::ImportJobSave
            | Self::Backup { .. } => PickKind::SaveFile,
            _ => PickKind::OpenAny,
        }
    }

    fn wants_existing_file(&self) -> bool {
        matches!(
            self,
            Self::SqlDump
                | Self::ImportAdd
                | Self::ImportJobOpen
                | Self::Restore { .. }
                | Self::OpenSqlite
                | Self::SslCa
                | Self::SslCert
                | Self::SslKey
                | Self::SshKey
        )
    }

    fn wants_folder(&self) -> bool {
        matches!(
            self,
            Self::ImportOutput
                | Self::ExportBrowse { folder: true }
                | Self::ExportThenGo { folder: true }
        )
    }
}

impl TableXApp {
    pub(super) fn prompt_for(&mut self, purpose: PathPurpose) {
        let title = purpose.title().to_string();
        let suggested = self.path_suggestion(&purpose);
        if !files::native_picker_ready() {
            self.open_path_prompt(purpose, title, suggested);
            return;
        }
        match self.native_pick(&purpose, &title, &suggested) {
            files::Picked::One(path) => self.apply_paths(purpose, vec![path]),
            files::Picked::Many(paths) => self.apply_paths(purpose, paths),
            files::Picked::Cancel => {}
            files::Picked::Unavailable => self.open_path_prompt(purpose, title, suggested),
        }
    }

    fn open_path_prompt(&mut self, purpose: PathPurpose, title: String, suggested: String) {
        self.path_prompt = Some(PathPrompt {
            title,
            path: suggested,
            confirm: purpose.confirm(),
            focus: true,
            purpose,
        });
    }

    pub(super) fn show_path_prompt(&mut self) {
        let Some(current) = self.path_prompt.clone() else {
            return;
        };
        let mut prompt = current;
        let mut open = true;
        let mut confirm = false;
        let mut cancel = false;
        let ctx = self.ctx.clone();
        let focus = prompt.focus;
        let mut editor = None;
        egui::Window::new(prompt.title.clone())
            .id(egui::Id::unique("path-prompt"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            // The click that opens this prompt also brings that window (Export,
            // Save As) to the front on the next frame, which used to hide the
            // path field completely. Foreground stays above those dialogs.
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .show(&ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label("Type a full path. This machine has no native file dialog.");
                ui.add_space(6.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut prompt.path)
                        .desired_width(440.0)
                        .hint_text("/absolute/path/to/file")
                        .font(crate::theme::mono(13.0))
                        .id_salt("path-prompt-edit"),
                );
                if focus {
                    response.request_focus();
                }
                editor = Some(response);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui.button(prompt.confirm).clicked() {
                        confirm = true;
                    }
                });
            });
        prompt.focus = false;
        // Single-line TextEdit gives up focus when Enter is pressed.
        let enter = editor
            .as_ref()
            .is_some_and(|response| response.lost_focus())
            && ctx.input(|input| input.key_pressed(egui::Key::Enter));
        // The opening frame only focuses the field. Enter on that frame must
        // not confirm an empty path left over from the key that opened a menu.
        let enter = enter && !focus;
        if cancel || !open {
            self.path_prompt = None;
            return;
        }
        if !(confirm || enter) {
            self.path_prompt = Some(prompt);
            return;
        }
        let path = normalize_path(&prompt.path);
        if let Err(message) = check_path(&prompt.purpose, &path) {
            self.push_toast(message);
            self.path_prompt = Some(prompt);
            return;
        }
        let purpose = prompt.purpose.clone();
        self.path_prompt = None;
        self.apply_paths(purpose, vec![path]);
    }

    fn path_suggestion(&self, purpose: &PathPurpose) -> String {
        match purpose {
            PathPurpose::ImportOutput => self.import_output_dir(),
            PathPurpose::ImportJobSave => tablex_core::import_jobs_dir()
                .join("import.tablex-import")
                .display()
                .to_string(),
            PathPurpose::ImportJobOpen => tablex_core::import_jobs_dir().display().to_string(),
            PathPurpose::ExportBrowse { .. } | PathPurpose::ExportThenGo { .. } => self
                .export_dialog
                .as_ref()
                .map(|dialog| dialog.output.clone())
                .filter(|path| !path.trim().is_empty())
                .unwrap_or_else(|| {
                    let folder = matches!(
                        purpose,
                        PathPurpose::ExportBrowse { folder: true }
                            | PathPurpose::ExportThenGo { folder: true }
                    );
                    if folder {
                        default_export_dir()
                    } else {
                        let name = self
                            .export_dialog
                            .as_ref()
                            .and_then(|dialog| {
                                dialog
                                    .tables
                                    .iter()
                                    .find(|table| table.selected)
                                    .map(|table| table.name.clone())
                            })
                            .unwrap_or_else(|| "export".into());
                        let ext = self
                            .export_dialog
                            .as_ref()
                            .map(|dialog| export_ext(dialog.format))
                            .unwrap_or("csv");
                        format!("{}/{name}.{ext}", default_export_dir())
                    }
                }),
            PathPurpose::SaveAsBrowse => self.save_as_path.clone(),
            PathPurpose::Diagram => "diagram.png".into(),
            PathPurpose::SqliteBrowse => self.form.file_path.clone(),
            PathPurpose::SslCa => self.form.ssl_ca.clone(),
            PathPurpose::SslCert => self.form.ssl_cert.clone(),
            PathPurpose::SslKey => self.form.ssl_key.clone(),
            PathPurpose::SshKey => self.form.ssh_private_key.clone(),
            PathPurpose::Backup { id } | PathPurpose::Restore { id } => self
                .store
                .get(*id)
                .map(|config| {
                    if config.engine == EngineKind::Sqlite {
                        format!("{}.bak", config.file_path)
                    } else {
                        let db = self
                            .live
                            .get(id)
                            .and_then(|live| live.active_database.as_deref())
                            .or_else(|| {
                                (config.engine == EngineKind::Mysql)
                                    .then(|| self.schema_picks.get(id).map(String::as_str))
                                    .flatten()
                            })
                            .or_else(|| {
                                let d = config.database.trim();
                                (!d.is_empty()).then_some(d)
                            })
                            .unwrap_or(config.name.trim());
                        let stem: String = db
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
                            .collect();
                        let stem = if stem.is_empty() { "database" } else { &stem };
                        format!("{}/{stem}_backup.sql.gz", default_export_dir())
                    }
                })
                .unwrap_or_default(),
            PathPurpose::SqlDump | PathPurpose::ImportAdd | PathPurpose::OpenSqlite => {
                String::new()
            }
        }
    }

    fn native_pick(&self, purpose: &PathPurpose, title: &str, suggested: &str) -> files::Picked {
        match purpose {
            PathPurpose::ImportAdd => files::option_paths(self.native_import_files()),
            PathPurpose::ImportOutput => files::option_path(files::pick_folder(title)),
            PathPurpose::ImportJobSave => {
                files::option_path(files::pick_import_job(true, Path::new(suggested)))
            }
            PathPurpose::ImportJobOpen => {
                files::option_path(files::pick_import_job(false, Path::new(suggested)))
            }
            _ => files::pick_path(purpose.pick_kind(), title, suggested),
        }
    }

    fn apply_paths(&mut self, purpose: PathPurpose, paths: Vec<PathBuf>) {
        let Some(path) = paths.first().cloned() else {
            return;
        };
        match purpose {
            PathPurpose::SqlDump => {
                let text = match std::fs::read_to_string(&path) {
                    Ok(text) => text,
                    Err(err) => {
                        self.push_toast(format!("Could not read the dump: {err}"));
                        return;
                    }
                };
                self.start_sql_dump(path, text);
            }
            PathPurpose::ImportAdd => self.add_import_paths(paths),
            PathPurpose::ImportOutput => {
                self.set_import_output_dir(path.display().to_string());
            }
            PathPurpose::ImportJobSave => self.write_import_job_at(path),
            PathPurpose::ImportJobOpen => self.read_import_job_at(path),
            PathPurpose::ExportBrowse { .. } => {
                if let Some(dialog) = &mut self.export_dialog {
                    dialog.output = path.display().to_string();
                }
            }
            PathPurpose::ExportThenGo { .. } => {
                if let Some(dialog) = &mut self.export_dialog {
                    dialog.output = path.display().to_string();
                }
                self.begin_export();
            }
            PathPurpose::SaveAsBrowse => {
                self.save_as_path = path.display().to_string();
            }
            PathPurpose::Diagram => self.write_diagram_png(path),
            PathPurpose::SqliteBrowse => {
                self.form.file_path = path.display().to_string();
            }
            PathPurpose::SslCa => self.form.ssl_ca = path.display().to_string(),
            PathPurpose::SslCert => self.form.ssl_cert = path.display().to_string(),
            PathPurpose::SslKey => self.form.ssl_key = path.display().to_string(),
            PathPurpose::SshKey => self.form.ssh_private_key = path.display().to_string(),
            PathPurpose::OpenSqlite => self.open_picked_file(path),
            PathPurpose::Backup { id } => self.run_backup_or_restore(id, &path, true),
            PathPurpose::Restore { id } => self.run_backup_or_restore(id, &path, false),
        }
    }

    fn open_picked_file(&mut self, path: PathBuf) {
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase());
        let header = if matches!(
            extension.as_deref(),
            Some("sql" | "txt" | "db" | "sqlite" | "sqlite3")
        ) {
            Vec::new()
        } else {
            read_prefix(&path, 16)
        };
        match classify_open_file(extension.as_deref(), &header) {
            OpenedFile::SqlScript => self.open_sql_script(path),
            OpenedFile::SqliteDatabase => self.open_sqlite_file(path),
            OpenedFile::Unsupported => self.push_toast(
                "Open a SQLite database (.db, .sqlite, .sqlite3) or a SQL script (.sql, .txt).",
            ),
        }
    }

    fn open_sql_script(&mut self, path: PathBuf) {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                self.push_toast(format!("Could not read the file: {err}"));
                return;
            }
        };
        let path_text = path.display().to_string();
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.file_path.as_deref() == Some(path_text.as_str()))
        {
            self.active_tab = index;
            self.screen = super::Screen::Workspace;
            self.request_menu_dismiss();
            return;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("SQL");
        self.new_query();
        if let Some(tab) = self.tabs.last_mut() {
            tab.title = name.to_string();
            tab.sql = text;
            tab.file_path = Some(path_text.clone());
            tab.cursor = 0;
        }
        self.screen = super::Screen::Workspace;
        self.request_menu_dismiss();
        self.push_toast(format!("Opened {path_text}"));
    }

    fn open_sqlite_file(&mut self, path: PathBuf) {
        let path_text = path.display().to_string();
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("SQLite");
        let existing = self
            .store
            .connections()
            .iter()
            .find(|config| config.engine == EngineKind::Sqlite && config.file_path == path_text)
            .cloned();
        let config = if let Some(config) = existing {
            config
        } else {
            let mut config = ConnectionConfig::sqlite(name, path_text);
            config.group = "Local".into();
            config.environment = Environment::Local;
            config
        };
        let id = config.id;
        self.store.upsert(config);
        if let Err(err) = self.store.save() {
            self.push_toast(format!("Could not save the connection: {err}"));
            return;
        }
        self.selected = Some(id);
        self.note_recent(id);
        self.screen = super::Screen::Workspace;
        self.connect_id(id);
        self.push_toast(format!("Opening {}", path.display()));
    }

    fn run_backup_or_restore(&mut self, id: Uuid, path: &Path, backup: bool) {
        let Some(mut config) = self.store.get(id).cloned() else {
            self.push_toast("That connection is gone.");
            return;
        };
        if config.engine == EngineKind::Redis {
            self.push_toast("Backup and restore are supported for SQL databases.");
            return;
        }
        if config.engine != EngineKind::Sqlite {
            super::hydrate_connection(self.store.path(), &mut config);
            if let Some(active_db) = self
                .live
                .get(&id)
                .and_then(|live| live.active_database.as_deref())
            {
                config.database = active_db.to_string();
            } else if config.engine == EngineKind::Mysql {
                if let Some(picked) = self.schema_picks.get(&id) {
                    config.database = picked.clone();
                }
            }
            if backup {
                let message = format!("Backing up to {}…", path.display());
                self.status = message.clone();
                self.push_toast(message);
                self.engine.backup_database(config, path.to_path_buf());
            } else {
                let message = format!("Restoring from {}…", path.display());
                self.status = message.clone();
                self.push_toast(message);
                self.engine.restore_database(config, path.to_path_buf());
            }
            self.request_tick();
            return;
        }
        let db = PathBuf::from(&config.file_path);
        if backup {
            match tablex_engine::backup_sqlite_file(&db, path) {
                Ok(bytes) => {
                    let size = super::format_byte_size(bytes);
                    let message = format!(
                        "Backed up {size} ({bytes} bytes) to {}",
                        path.display()
                    );
                    self.status = format!("Backed up {size} to {}", path.display());
                    self.notice_dialog = Some(super::NoticeDialog {
                        title: "Backup Succeeded".into(),
                        message,
                        is_error: false,
                    });
                }
                Err(err) => {
                    let message = format!("Backup failed: {err}");
                    self.status = message.clone();
                    self.notice_dialog = Some(super::NoticeDialog {
                        title: "Backup Failed".into(),
                        message: err.to_string(),
                        is_error: true,
                    });
                }
            }
            return;
        }
        self.disconnect_id(id);
        self.live.remove(&id);
        // Remove stale WAL/SHM sidecar files so old WAL frames cannot replay onto the restored DB.
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = db.as_os_str().to_os_string();
            sidecar.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(sidecar));
        }
        match tablex_engine::restore_sqlite_file(path, &db) {
            Ok(bytes) => {
                let size = super::format_byte_size(bytes);
                let message = format!(
                    "Restored {size} ({bytes} bytes) to {}",
                    db.display()
                );
                self.status = format!("Restored {size} to {}", db.display());
                self.notice_dialog = Some(super::NoticeDialog {
                    title: "Restore Succeeded".into(),
                    message,
                    is_error: false,
                });
            }
            Err(err) => {
                let message = format!("Restore failed: {err}");
                self.status = message.clone();
                self.notice_dialog = Some(super::NoticeDialog {
                    title: "Restore Failed".into(),
                    message: err.to_string(),
                    is_error: true,
                });
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum OpenedFile {
    SqliteDatabase,
    SqlScript,
    Unsupported,
}

/// `.sql` and `.txt` open in the SQL editor. `.db` / `.sqlite` / `.sqlite3`,
/// or any other file that starts with the SQLite header, opens as a connection.
pub(super) fn classify_open_file(extension: Option<&str>, header: &[u8]) -> OpenedFile {
    let ext = extension.unwrap_or("");
    if ext == "sql" || ext == "txt" {
        return OpenedFile::SqlScript;
    }
    if matches!(ext, "db" | "sqlite" | "sqlite3") || has_sqlite_header(header) {
        return OpenedFile::SqliteDatabase;
    }
    OpenedFile::Unsupported
}

pub(super) fn has_sqlite_header(header: &[u8]) -> bool {
    const MAGIC: &[u8] = b"SQLite format 3";
    header.len() >= MAGIC.len() && &header[..MAGIC.len()] == MAGIC
}

fn read_prefix(path: &Path, len: usize) -> Vec<u8> {
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(_) => return Vec::new(),
    };
    let mut buf = vec![0u8; len];
    let read = std::io::Read::read(&mut file, &mut buf).unwrap_or(0);
    buf.truncate(read);
    buf
}

fn check_path(purpose: &PathPurpose, path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || path.display().to_string().trim().is_empty() {
        return Err("Choose a file path.".into());
    }
    if purpose.wants_existing_file() && !path.is_file() {
        return Err(format!("That file was not found: {}", path.display()));
    }
    if purpose.wants_folder() && path.exists() && !path.is_dir() {
        return Err("Choose a folder.".into());
    }
    Ok(())
}

fn normalize_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches(|ch| ch == '"' || ch == '\'');
    let expanded = if trimmed == "~" {
        PathBuf::from(home_dir())
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        PathBuf::from(home_dir()).join(rest)
    } else {
        PathBuf::from(trimmed)
    };
    if expanded.as_os_str().is_empty() || expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(expanded)
    }
}

fn home_dir() -> String {
    files::user_home()
}

fn default_export_dir() -> String {
    format!("{}/tablex-export", home_dir())
}

fn export_ext(format: super::ExportFileKind) -> &'static str {
    match format {
        super::ExportFileKind::Csv => "csv",
        super::ExportFileKind::Json => "json",
        super::ExportFileKind::Excel => "xlsx",
        super::ExportFileKind::Sql => "sql",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_and_text_files_are_scripts_and_sqlite_files_are_databases() {
        assert_eq!(
            classify_open_file(Some("sql"), b"select 1"),
            OpenedFile::SqlScript
        );
        assert_eq!(
            classify_open_file(Some("txt"), b"SQLite format 3\0"),
            OpenedFile::SqlScript
        );
        assert_eq!(
            classify_open_file(Some("db"), b""),
            OpenedFile::SqliteDatabase
        );
        assert_eq!(
            classify_open_file(Some("sqlite"), b"not a database"),
            OpenedFile::SqliteDatabase
        );
        assert_eq!(
            classify_open_file(Some("sqlite3"), b""),
            OpenedFile::SqliteDatabase
        );
        assert_eq!(
            classify_open_file(None, b"SQLite format 3\0"),
            OpenedFile::SqliteDatabase
        );
        assert_eq!(
            classify_open_file(Some("csv"), b"a,b\n"),
            OpenedFile::Unsupported
        );
        assert!(has_sqlite_header(b"SQLite format 3\0"));
        assert!(!has_sqlite_header(b"SQLite format"));
    }

    #[test]
    fn tilde_and_relative_paths_become_absolute() {
        let home = home_dir();
        let expanded = normalize_path("~/dump.sql");
        assert_eq!(expanded, PathBuf::from(&home).join("dump.sql"));
        let relative = normalize_path("dump.sql");
        assert!(relative.is_absolute());
        assert!(relative.ends_with("dump.sql"));
    }
}
