//! Database user management for PostgreSQL and MySQL.
//!
//! SQLite has no accounts. SQL Server and Redis get an explanation instead of
//! a stub toast.

use eframe::egui::{self, RichText};
use tablex_core::{quote_ident, EngineKind, ResultSet};
use uuid::Uuid;

use super::TableXApp;

const PRIVILEGES: [&str; 9] = [
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "CREATE",
    "DROP",
    "INDEX",
    "ALTER",
    "ALL PRIVILEGES",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DbUser {
    pub name: String,
    pub host: String,
    pub login: bool,
    pub createdb: bool,
    pub createrole: bool,
    pub superuser: bool,
}

impl DbUser {
    pub(super) fn label(&self) -> String {
        if self.host.is_empty() {
            self.name.clone()
        } else {
            format!("{}@{}", self.name, self.host)
        }
    }
}

pub(super) struct Session {
    pub connection_id: Uuid,
    pub engine: EngineKind,
    pub rows: Vec<DbUser>,
    pub selected: Option<usize>,
    pub name: String,
    pub host: String,
    pub password: String,
    pub schema: String,
    pub table: String,
    pub privilege: String,
    pub login: bool,
    pub createdb: bool,
    pub createrole: bool,
    pub superuser: bool,
    pub grants: String,
    pub status: String,
    pub loading: bool,
    pub drop_armed: bool,
}

impl Session {
    pub(super) fn new(connection_id: Uuid, engine: EngineKind, schema: String) -> Self {
        Self {
            connection_id,
            engine,
            rows: Vec::new(),
            selected: None,
            name: String::new(),
            host: "%".into(),
            password: String::new(),
            schema,
            table: "*".into(),
            privilege: "SELECT".into(),
            login: true,
            createdb: false,
            createrole: false,
            superuser: false,
            grants: String::new(),
            status: String::new(),
            loading: false,
            drop_armed: false,
        }
    }
}

/// Why the screen cannot change accounts on this engine. `None` means it can.
pub(super) fn unsupported_reason(engine: EngineKind) -> Option<&'static str> {
    match engine {
        EngineKind::Postgres | EngineKind::Mysql => None,
        EngineKind::Sqlite => Some(
            "SQLite has no user accounts. Anyone who can read the database file can use it. Access is the operating system's file permissions, not GRANT or CREATE USER.",
        ),
        EngineKind::SqlServer => Some(
            "SQL Server logins are not in this version. PostgreSQL roles and MySQL users can be managed from this window.",
        ),
        EngineKind::Redis => Some(
            "Redis ACLs are not in this version. PostgreSQL roles and MySQL users can be managed from this window.",
        ),
    }
}

pub(super) fn list_sql(engine: EngineKind) -> Option<String> {
    match engine {
        EngineKind::Postgres => Some(
            "SELECT rolname AS user_name, \
                CASE WHEN rolcanlogin THEN '1' ELSE '0' END AS can_login, \
                CASE WHEN rolcreatedb THEN '1' ELSE '0' END AS can_createdb, \
                CASE WHEN rolcreaterole THEN '1' ELSE '0' END AS can_createrole, \
                CASE WHEN rolsuper THEN '1' ELSE '0' END AS is_super \
             FROM pg_roles \
             WHERE rolname NOT LIKE 'pg\\_%' ESCAPE '\\' \
             ORDER BY rolname"
                .into(),
        ),
        EngineKind::Mysql => Some(
            "SELECT User AS user_name, Host AS host_name \
             FROM mysql.user \
             ORDER BY User, Host"
                .into(),
        ),
        _ => None,
    }
}

pub(super) fn create_sql(
    engine: EngineKind,
    name: &str,
    host: &str,
    password: &str,
) -> Result<String, String> {
    check_name(name)?;
    match engine {
        EngineKind::Postgres => {
            let ident = quote_ident(engine, name).map_err(|err| err.to_string())?;
            let mut sql = format!("CREATE ROLE {ident} LOGIN");
            if !password.is_empty() {
                sql.push_str(" PASSWORD ");
                sql.push_str(&lit(password));
            }
            Ok(sql)
        }
        EngineKind::Mysql => {
            let host = if host.trim().is_empty() {
                "%"
            } else {
                host.trim()
            };
            let mut sql = format!("CREATE USER {}@{}", lit(name), lit(host));
            if !password.is_empty() {
                sql.push_str(" IDENTIFIED BY ");
                sql.push_str(&lit(password));
            }
            Ok(sql)
        }
        other => Err(unsupported_reason(other)
            .unwrap_or("This engine has no CREATE USER.")
            .into()),
    }
}

pub(super) fn drop_sql(engine: EngineKind, name: &str, host: &str) -> Result<String, String> {
    check_name(name)?;
    match engine {
        EngineKind::Postgres => {
            let ident = quote_ident(engine, name).map_err(|err| err.to_string())?;
            Ok(format!("DROP ROLE {ident}"))
        }
        EngineKind::Mysql => {
            let host = if host.trim().is_empty() {
                "%"
            } else {
                host.trim()
            };
            Ok(format!("DROP USER {}@{}", lit(name), lit(host)))
        }
        other => Err(unsupported_reason(other)
            .unwrap_or("This engine has no DROP USER.")
            .into()),
    }
}

pub(super) fn alter_role_sql(
    name: &str,
    login: bool,
    createdb: bool,
    createrole: bool,
    superuser: bool,
) -> Result<String, String> {
    check_name(name)?;
    let ident = quote_ident(EngineKind::Postgres, name).map_err(|err| err.to_string())?;
    let flag = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
    Ok(format!(
        "ALTER ROLE {ident} WITH {} {} {} {}",
        flag(login, "LOGIN", "NOLOGIN"),
        flag(createdb, "CREATEDB", "NOCREATEDB"),
        flag(createrole, "CREATEROLE", "NOCREATEROLE"),
        flag(superuser, "SUPERUSER", "NOSUPERUSER"),
    ))
}

pub(super) fn grant_sql(
    engine: EngineKind,
    privilege: &str,
    schema: &str,
    table: &str,
    user: &str,
    host: &str,
    grant: bool,
) -> Result<String, String> {
    let privilege = canonical_privilege(privilege)?;
    check_name(user)?;
    let schema = schema.trim();
    let table = table.trim();
    if schema.is_empty() {
        return Err("Enter a schema or database name.".into());
    }
    if table.is_empty() {
        return Err("Enter a table name, or * for every table.".into());
    }
    let verb = if grant { "GRANT" } else { "REVOKE" };
    let tail = if grant { "TO" } else { "FROM" };
    match engine {
        EngineKind::Postgres => {
            let schema_ident = quote_ident(engine, schema).map_err(|err| err.to_string())?;
            let target = if table == "*" {
                format!("ALL TABLES IN SCHEMA {schema_ident}")
            } else {
                let table_ident = quote_ident(engine, table).map_err(|err| err.to_string())?;
                format!("TABLE {schema_ident}.{table_ident}")
            };
            let role = quote_ident(engine, user).map_err(|err| err.to_string())?;
            Ok(format!("{verb} {privilege} ON {target} {tail} {role}"))
        }
        EngineKind::Mysql => {
            let schema_ident = quote_ident(engine, schema).map_err(|err| err.to_string())?;
            let table_sql = if table == "*" {
                "*".to_string()
            } else {
                quote_ident(engine, table).map_err(|err| err.to_string())?
            };
            let host = if host.trim().is_empty() {
                "%"
            } else {
                host.trim()
            };
            Ok(format!(
                "{verb} {privilege} ON {schema_ident}.{table_sql} {tail} {}@{}",
                lit(user),
                lit(host)
            ))
        }
        other => Err(unsupported_reason(other)
            .unwrap_or("This engine has no GRANT.")
            .into()),
    }
}

pub(super) fn show_grants_sql(user: &str, host: &str) -> Result<String, String> {
    check_name(user)?;
    let host = if host.trim().is_empty() {
        "%"
    } else {
        host.trim()
    };
    Ok(format!("SHOW GRANTS FOR {}@{}", lit(user), lit(host)))
}

pub(super) fn parse_users(engine: EngineKind, result: &ResultSet) -> Vec<DbUser> {
    let name_at = column_index(result, &["user_name", "rolname", "user", "username"]);
    let host_at = column_index(result, &["host_name", "host"]);
    let login_at = column_index(result, &["can_login", "rolcanlogin"]);
    let createdb_at = column_index(result, &["can_createdb", "rolcreatedb"]);
    let createrole_at = column_index(result, &["can_createrole", "rolcreaterole"]);
    let super_at = column_index(result, &["is_super", "rolsuper"]);
    result
        .rows
        .iter()
        .filter_map(|row| {
            let name = cell(row, name_at)?;
            if name.is_empty() {
                return None;
            }
            Some(DbUser {
                name,
                host: cell(row, host_at).unwrap_or_default(),
                login: engine != EngineKind::Postgres || flag(cell(row, login_at).as_deref()),
                createdb: flag(cell(row, createdb_at).as_deref()),
                createrole: flag(cell(row, createrole_at).as_deref()),
                superuser: flag(cell(row, super_at).as_deref()),
            })
        })
        .collect()
}

pub(super) fn grants_text(result: &ResultSet) -> String {
    let mut lines = Vec::new();
    for row in &result.rows {
        let text = row
            .iter()
            .filter_map(|cell| match cell {
                tablex_core::CellValue::Text(text) if !text.is_empty() => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("  ");
        if !text.is_empty() {
            lines.push(text);
        }
    }
    lines.join("\n")
}

fn canonical_privilege(privilege: &str) -> Result<String, String> {
    let trimmed = privilege.trim();
    PRIVILEGES
        .iter()
        .find(|item| item.eq_ignore_ascii_case(trimmed))
        .map(|item| (*item).to_string())
        .ok_or_else(|| "Choose a privilege from the list.".into())
}

fn check_name(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a user name.".into());
    }
    if name.len() > 64 || name.contains('\0') || name.contains('\n') {
        return Err("That user name can't be used.".into());
    }
    Ok(())
}

fn lit(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn column_index(result: &ResultSet, names: &[&str]) -> Option<usize> {
    result.columns.iter().position(|column| {
        let lowered = column.name.to_ascii_lowercase();
        names.iter().any(|name| lowered == *name)
    })
}

fn cell(row: &[tablex_core::CellValue], index: Option<usize>) -> Option<String> {
    let index = index?;
    match row.get(index)? {
        tablex_core::CellValue::Text(text) => Some(text.clone()),
        tablex_core::CellValue::Null => None,
    }
}

fn flag(value: Option<&str>) -> bool {
    matches!(
        value.unwrap_or("").trim().to_ascii_lowercase().as_str(),
        "1" | "t" | "true" | "yes" | "y"
    )
}

impl TableXApp {
    pub(super) fn open_user_admin(&mut self) {
        let Some(connection_id) = self.focus_id().filter(|id| self.is_connected(*id)) else {
            self.push_toast("Connect to a database before managing users.");
            return;
        };
        let Some(engine) = self.store.get(connection_id).map(|config| config.engine) else {
            return;
        };
        let schema = self
            .focused_schema_name()
            .unwrap_or_else(|| self.resolved_schema(connection_id));
        self.users = Some(Session::new(connection_id, engine, schema));
        if unsupported_reason(engine).is_none() {
            self.reload_users();
        }
    }

    pub(super) fn reload_users(&mut self) {
        let Some(session) = self.users.as_ref() else {
            return;
        };
        let Some(sql) = list_sql(session.engine) else {
            return;
        };
        let connection_id = session.connection_id;
        if let Some(session) = self.users.as_mut() {
            session.loading = true;
            session.status = "Loading users…".into();
        }
        self.run_side(connection_id, sql, super::SideKind::UsersList, 5_000);
    }

    pub(super) fn note_users(&mut self, result: Option<ResultSet>) {
        let Some(session) = self.users.as_mut() else {
            return;
        };
        let engine = session.engine;
        session.loading = false;
        session.rows = result
            .as_ref()
            .map(|set| parse_users(engine, set))
            .unwrap_or_default();
        if session
            .selected
            .is_some_and(|index| index >= session.rows.len())
        {
            session.selected = None;
        }
        session.status = format!("{} users", session.rows.len());
        session.drop_armed = false;
    }

    pub(super) fn note_user_grants(&mut self, result: Option<ResultSet>) {
        let Some(session) = self.users.as_mut() else {
            return;
        };
        session.grants = result.as_ref().map(grants_text).unwrap_or_default();
        session.loading = false;
    }

    pub(super) fn users_script_finished(&mut self, ok: bool, message: &str) {
        let Some(session) = self.users.as_mut() else {
            return;
        };
        session.loading = false;
        session.drop_armed = false;
        if ok {
            session.status = message.to_string();
            session.name.clear();
            session.password.clear();
        } else {
            session.status = message.to_string();
            return;
        }
        self.reload_users();
    }

    pub(super) fn show_users(&mut self) {
        if self.users.is_none() {
            return;
        }
        if super::menu::consume_escape(&self.ctx) {
            self.users = None;
            return;
        }
        let mut open = true;
        let mut refresh = false;
        let mut create = false;
        let mut drop_user = false;
        let mut apply_role = false;
        let mut grant = None;
        let mut select = None;
        let ctx = self.ctx.clone();
        let read_only = self.read_only;
        egui::Window::new("Database users")
            .id(egui::Id::unique("database-users"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .min_width(560.0)
            .max_width(560.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 12.0))
            .show(&ctx, |ui| {
                let Some(session) = self.users.as_mut() else {
                    return;
                };
                ui.set_min_width(520.0);
                ui.set_max_width(520.0);
                if let Some(reason) = unsupported_reason(session.engine) {
                    ui.label(RichText::new(session.engine.label()).strong());
                    ui.add_space(8.0);
                    ui.label(egui::WidgetText::from(reason));
                    return;
                }
                ui.horizontal(|ui| {
                    if ui.button("Refresh").clicked() {
                        refresh = true;
                    }
                    ui.label(RichText::new(&session.status).size(12.0));
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("user-list")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        if session.rows.is_empty() {
                            ui.label(if session.loading {
                                "Loading…"
                            } else {
                                "No users returned."
                            });
                        }
                        for (index, user) in session.rows.iter().enumerate() {
                            let mut text = user.label();
                            if session.engine == EngineKind::Postgres {
                                let mut flags = Vec::new();
                                if user.superuser {
                                    flags.push("superuser");
                                }
                                if user.createdb {
                                    flags.push("createdb");
                                }
                                if user.createrole {
                                    flags.push("createrole");
                                }
                                if !user.login {
                                    flags.push("nologin");
                                }
                                if !flags.is_empty() {
                                    text.push_str("  ·  ");
                                    text.push_str(&flags.join(", "));
                                }
                            }
                            if ui
                                .selectable_label(session.selected == Some(index), text)
                                .clicked()
                            {
                                select = Some(index);
                            }
                        }
                    });
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(RichText::new("New user").strong());
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(
                        egui::TextEdit::singleline(&mut session.name)
                            .desired_width(180.0)
                            .id_salt("user-name"),
                    );
                    if session.engine == EngineKind::Mysql {
                        ui.label("Host");
                        ui.add(
                            egui::TextEdit::singleline(&mut session.host)
                                .desired_width(90.0)
                                .id_salt("user-host"),
                        );
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Password");
                    ui.add(
                        egui::TextEdit::singleline(&mut session.password)
                            .password(true)
                            .desired_width(220.0)
                            .id_salt("user-password"),
                    );
                    if ui
                        .add_enabled(!read_only, egui::Button::new("Create"))
                        .clicked()
                    {
                        create = true;
                    }
                });
                ui.add_space(8.0);
                let selected = session
                    .selected
                    .and_then(|index| session.rows.get(index).cloned());
                if let Some(user) = selected {
                    ui.label(RichText::new(format!("Selected: {}", user.label())).strong());
                    let drop_label = if session.drop_armed {
                        "Confirm drop"
                    } else {
                        "Drop user…"
                    };
                    if ui
                        .add_enabled(!read_only, egui::Button::new(drop_label))
                        .clicked()
                    {
                        drop_user = true;
                    }
                    if session.engine == EngineKind::Postgres {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut session.login, "Login");
                            ui.checkbox(&mut session.createdb, "Create DB");
                            ui.checkbox(&mut session.createrole, "Create role");
                            ui.checkbox(&mut session.superuser, "Superuser");
                        });
                        if ui
                            .add_enabled(!read_only, egui::Button::new("Apply attributes"))
                            .clicked()
                        {
                            apply_role = true;
                        }
                    } else if !session.grants.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(&session.grants).monospace().size(11.0));
                    }
                    ui.add_space(6.0);
                    ui.label("Table privileges");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut session.schema)
                                .desired_width(110.0)
                                .hint_text("schema")
                                .id_salt("grant-schema"),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut session.table)
                                .desired_width(110.0)
                                .hint_text("table or *")
                                .id_salt("grant-table"),
                        );
                        egui::ComboBox::from_id_salt("grant-priv")
                            .selected_text(&session.privilege)
                            .width(140.0)
                            .show_ui(ui, |ui| {
                                for privilege in PRIVILEGES {
                                    crate::widgets::combo_select(
                                        ui,
                                        &mut session.privilege,
                                        privilege.to_string(),
                                        privilege,
                                    );
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!read_only, egui::Button::new("Grant"))
                            .clicked()
                        {
                            grant = Some(true);
                        }
                        if ui
                            .add_enabled(!read_only, egui::Button::new("Revoke"))
                            .clicked()
                        {
                            grant = Some(false);
                        }
                    });
                }
            });
        if !open {
            self.users = None;
            return;
        }
        if let Some(index) = select {
            self.select_user(index);
        }
        if refresh {
            self.reload_users();
        }
        if create {
            self.create_user();
        }
        if drop_user {
            self.drop_selected_user();
        }
        if apply_role {
            self.apply_role_attributes();
        }
        if let Some(on) = grant {
            self.grant_selected(on);
        }
    }

    fn select_user(&mut self, index: usize) {
        let Some(session) = self.users.as_mut() else {
            return;
        };
        let Some(user) = session.rows.get(index).cloned() else {
            return;
        };
        session.selected = Some(index);
        session.login = user.login;
        session.createdb = user.createdb;
        session.createrole = user.createrole;
        session.superuser = user.superuser;
        session.drop_armed = false;
        session.grants.clear();
        if session.engine == EngineKind::Mysql {
            let sql = match show_grants_sql(&user.name, &user.host) {
                Ok(sql) => sql,
                Err(err) => {
                    session.status = err;
                    return;
                }
            };
            let connection_id = session.connection_id;
            session.loading = true;
            self.run_side(
                connection_id,
                sql,
                super::SideKind::UserGrants {
                    user: user.name,
                    host: user.host,
                },
                200,
            );
        }
    }

    fn create_user(&mut self) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(session) = self.users.as_ref() else {
            return;
        };
        let sql = match create_sql(
            session.engine,
            session.name.trim(),
            session.host.trim(),
            &session.password,
        ) {
            Ok(sql) => sql,
            Err(err) => {
                self.push_toast(err);
                return;
            }
        };
        let connection_id = session.connection_id;
        self.run_user_sql(connection_id, vec![sql], "Created the user.");
    }

    fn drop_selected_user(&mut self) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(session) = self.users.as_mut() else {
            return;
        };
        if !session.drop_armed {
            session.drop_armed = true;
            session.status = "Click Confirm drop to remove this user.".into();
            return;
        }
        let Some(user) = session
            .selected
            .and_then(|index| session.rows.get(index))
            .cloned()
        else {
            return;
        };
        let sql = match drop_sql(session.engine, &user.name, &user.host) {
            Ok(sql) => sql,
            Err(err) => {
                session.status = err;
                return;
            }
        };
        let connection_id = session.connection_id;
        self.run_user_sql(connection_id, vec![sql], "Dropped the user.");
    }

    fn apply_role_attributes(&mut self) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(session) = self.users.as_ref() else {
            return;
        };
        let Some(user) = session
            .selected
            .and_then(|index| session.rows.get(index))
            .cloned()
        else {
            return;
        };
        let sql = match alter_role_sql(
            &user.name,
            session.login,
            session.createdb,
            session.createrole,
            session.superuser,
        ) {
            Ok(sql) => sql,
            Err(err) => {
                self.push_toast(err);
                return;
            }
        };
        let connection_id = session.connection_id;
        self.run_user_sql(connection_id, vec![sql], "Updated role attributes.");
    }

    fn grant_selected(&mut self, grant: bool) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(session) = self.users.as_ref() else {
            return;
        };
        let Some(user) = session
            .selected
            .and_then(|index| session.rows.get(index))
            .cloned()
        else {
            self.push_toast("Select a user first.");
            return;
        };
        let sql = match grant_sql(
            session.engine,
            &session.privilege,
            &session.schema,
            &session.table,
            &user.name,
            &user.host,
            grant,
        ) {
            Ok(sql) => sql,
            Err(err) => {
                self.push_toast(err);
                return;
            }
        };
        let connection_id = session.connection_id;
        let toast = if grant {
            "Granted the privilege."
        } else {
            "Revoked the privilege."
        };
        self.run_user_sql(connection_id, vec![sql], toast);
    }

    fn run_user_sql(&mut self, connection_id: Uuid, statements: Vec<String>, toast: &str) {
        if let Some(session) = self.users.as_mut() {
            session.loading = true;
            session.status = "Running…".into();
        }
        self.start_script(
            super::ScriptBatch {
                connection_id,
                remaining: Default::default(),
                failed: false,
                message: String::new(),
                schemas: Vec::new(),
                toast: toast.into(),
                deleted: Vec::new(),
                refresh: Vec::new(),
                rename_tabs: Vec::new(),
                user_admin: true,
            },
            statements,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tablex_core::{CellValue, ColumnInfo};

    #[test]
    fn postgres_names_are_quoted_and_sqlite_is_disabled() {
        let sql = create_sql(EngineKind::Postgres, "app';drop", "", "p'w").unwrap();
        assert!(sql.contains("\"app';drop\""), "{sql}");
        assert!(sql.contains("'p''w'"), "{sql}");
        assert!(unsupported_reason(EngineKind::Sqlite).is_some());
        let grant = grant_sql(
            EngineKind::Mysql,
            "select",
            "shop",
            "orders",
            "ada",
            "%",
            true,
        )
        .unwrap();
        assert!(grant.starts_with("GRANT SELECT ON "), "{grant}");
        assert!(grant.contains("`shop`.`orders`"), "{grant}");
        assert!(grant.contains("'ada'@'%'"), "{grant}");
    }

    #[test]
    fn parses_role_flags() {
        let result = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "user_name".into(),
                    type_name: "name".into(),
                },
                ColumnInfo {
                    name: "can_login".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "is_super".into(),
                    type_name: "text".into(),
                },
            ],
            rows: vec![vec![
                CellValue::Text("ada".into()),
                CellValue::Text("1".into()),
                CellValue::Text("0".into()),
            ]],
            truncated: false,
        };
        let users = parse_users(EngineKind::Postgres, &result);
        assert_eq!(users.len(), 1);
        assert!(users[0].login);
        assert!(!users[0].superuser);
    }
}
