use eframe::egui::{self, Align, Layout, RichText};
use tablex_core::{EngineKind, Environment, PasswordStorage, SshAuthMethod, SslMode, StatusColor};

use crate::theme;
use crate::widgets;

use super::path_prompt::PathPurpose;
use super::TableXApp;

/// Compact TablePlus-sized connection sheet.
///
/// Width must be a fixed constant. Deriving `TextEdit::desired_width` from
/// `ui.available_width()` inside an auto-sized `egui::Window` creates a
/// per-frame feedback loop: each repaint (including mouse motion) grows the
/// window a little until it fills the viewport.
const CONNECTION_DIALOG_WIDTH: f32 = 480.0;
const CONNECTION_LABEL_WIDTH: f32 = 96.0;
/// Inner field column: dialog width minus typical window chrome/margins and the label column.
const CONNECTION_FIELD_WIDTH: f32 = 340.0;
const CONFIRM_DIALOG_WIDTH: f32 = 420.0;

impl TableXApp {
    pub(super) fn overlays(&mut self) {
        self.show_open_anything();
        self.show_encoding_view();
        self.show_diagram();
        self.show_users();
        self.show_toolbar_custom();
        self.show_workspace_prompt();
        if self.schema_edit.is_some() {
            self.show_schema_dialog();
        }
        if self.table_designer.is_some() {
            self.show_table_designer_dialog();
        }
        self.show_settings_dialog();
        self.show_save_as_dialog();
        self.show_path_prompt();
        self.show_notice_dialog();
        self.show_snippet_prompt();
        if self.show_form {
            if super::menu::consume_escape(&self.ctx) {
                self.show_form = false;
                return;
            }
            let mut open = true;
            let ctx = self.ctx.clone();
            let title = format!("{} Connection", self.form.engine.label());
            let response = egui::Window::new(title)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(CONNECTION_DIALOG_WIDTH)
                .min_width(CONNECTION_DIALOG_WIDTH)
                .max_width(CONNECTION_DIALOG_WIDTH)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .title_frame(theme::sheet_title_frame(&ctx))
                .show(&ctx, |ui| {
                    // Hard cap so children cannot report a larger desired width.
                    ui.set_width(CONNECTION_DIALOG_WIDTH - 16.0);
                    ui.set_max_width(CONNECTION_DIALOG_WIDTH - 16.0);
                    self.form_contents(ui);
                });
            if let Some(response) = response {
                layout_trace(
                    "connection-dialog",
                    response.response.rect.width(),
                    response.response.rect.height(),
                );
            }
            if !open && !self.form.busy {
                self.show_form = false;
            }
        }
        if let Some(id) = self.confirm_delete {
            if super::menu::consume_escape(&self.ctx) {
                self.confirm_delete = None;
                return;
            }
            let name = self
                .store
                .get(id)
                .map(|config| config.name.clone())
                .unwrap_or_else(|| "this connection".into());
            let mut open = true;
            let mut confirmed = false;
            let mut cancel = false;
            let ctx = self.ctx.clone();
            egui::Window::new("Delete connection")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(CONFIRM_DIALOG_WIDTH)
                .min_width(CONFIRM_DIALOG_WIDTH)
                .max_width(CONFIRM_DIALOG_WIDTH)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 40.0))
                .title_frame(theme::sheet_title_frame(&ctx))
                .show(&ctx, |ui| {
                    ui.set_max_width(CONFIRM_DIALOG_WIDTH - 24.0);
                    ui.add(
                        egui::Label::new(format!(
                            "Delete \"{name}\"? Saved settings for it will be removed."
                        ))
                        .wrap(),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            confirmed = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirmed {
                self.delete_connection(id);
            } else if cancel || !open {
                self.confirm_delete = None;
            }
        }
    }

    fn form_contents(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let label_w = CONNECTION_LABEL_WIDTH;
        // Fixed width — never `available_width()`, which feeds the growth loop.
        let field_w = CONNECTION_FIELD_WIDTH;

        // Import URL with Enter-key and button support, perfectly spanning field_w
        form_row(ui, label_w, "Import URL", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let btn_w = 64.0;
                let edit_w = field_w - btn_w - 8.0;
                let response = text_line(
                    ui,
                    "form-import-url",
                    &mut self.form.import_url,
                    "postgres://user@localhost/db",
                    edit_w,
                );
                let hit_enter = (response.has_focus() || response.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let apply_clicked = ui.add_sized([btn_w, 22.0], egui::Button::new("Apply")).clicked();
                if hit_enter || apply_clicked {
                    if hit_enter {
                        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                    }
                    self.apply_import_url();
                }
            });
        });
        ui.add_space(6.0);

        form_row(ui, label_w, "Name", |ui| {
            text_line(ui, "form-name", &mut self.form.name, "Connection name", field_w);
        });

        form_row(ui, label_w, "Status color", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for color in StatusColor::all() {
                    let selected = self.form.status_color == color;
                    let swatch = theme::status_swatch(color);
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                    ui.painter()
                        .rect_filled(rect, egui::CornerRadius::ZERO, swatch);
                    if selected {
                        ui.painter().rect_stroke(
                            rect,
                            egui::CornerRadius::ZERO,
                            egui::Stroke::new(2.0, pal.text),
                            egui::StrokeKind::Outside,
                        );
                    } else if response.hovered() {
                        ui.painter().rect_stroke(
                            rect,
                            egui::CornerRadius::ZERO,
                            egui::Stroke::new(1.0, pal.text_muted),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if response.clicked() {
                        self.form.status_color = color;
                    }
                    response.on_hover_text(color.label());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    egui::ComboBox::from_id_salt("connection-tag")
                        .selected_text(self.form.environment.label())
                        .width(118.0)
                        .show_ui(ui, |ui| {
                            for environment in Environment::all() {
                                crate::widgets::combo_select(
                                    ui,
                                    &mut self.form.environment,
                                    environment,
                                    environment.label(),
                                );
                            }
                        });
                    ui.label(RichText::new("Tag").color(pal.text_muted).size(12.5));
                });
            });
        });

        form_row(ui, label_w, "Group", |ui| {
            text_line(ui, "form-group", &mut self.form.group, "Connections", field_w);
        });

        let previous = self.form.engine;
        form_row(ui, label_w, "Engine", |ui| {
            egui::ComboBox::from_id_salt("connection-engine")
                .selected_text(self.form.engine.label())
                .width(field_w)
                .show_ui(ui, |ui| {
                    for engine in EngineKind::all() {
                        crate::widgets::combo_select(
                            ui,
                            &mut self.form.engine,
                            engine,
                            engine.label(),
                        );
                    }
                });
        });
        if self.form.engine != previous {
            let port = self.form.port.trim().to_string();
            let was_default =
                port.is_empty() || port == "0" || port == previous.default_port().to_string();
            if was_default && self.form.engine.is_network() {
                self.form.port = self.form.engine.default_port().to_string();
            }
            if self.form.engine == EngineKind::SqlServer {
                self.form.encrypt = true;
                self.form.trust_server_certificate = true;
                self.form.ssl_mode = SslMode::Require;
            }
            if self.form.engine == EngineKind::Redis {
                if self.form.database.trim().is_empty() {
                    self.form.database = "0".into();
                }
                self.form.ssl_mode = SslMode::Disable;
            }
            if !self.form.engine.supports_ssh() {
                self.form.over_ssh = false;
            }
        }

        match self.form.engine {
            EngineKind::Sqlite => {
                let mut browse_sqlite = false;
                form_row(ui, label_w, "File", |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let btn_w = 72.0;
                        let edit_w = field_w - btn_w - 8.0;
                        text_line(
                            ui,
                            "form-sqlite-path",
                            &mut self.form.file_path,
                            "/path/to/database.db",
                            edit_w,
                        );
                        if ui.add_sized([btn_w, 22.0], egui::Button::new("Browse…")).clicked() {
                            browse_sqlite = true;
                        }
                    });
                });
                if browse_sqlite {
                    self.prompt_for(PathPurpose::SqliteBrowse);
                }
                form_row(ui, label_w, "", |ui| {
                    ui.checkbox(
                        &mut self.form.create_if_missing,
                        "Create the file if it is missing",
                    );
                });
            }
            EngineKind::Postgres | EngineKind::Mysql => {
                self.network_common_fields(ui, label_w, field_w, &pal, true);
                form_row(ui, label_w, "SSL mode", |ui| {
                    egui::ComboBox::from_id_salt("ssl-mode")
                        .selected_text(self.form.ssl_mode.dialog_label())
                        .width(field_w)
                        .show_ui(ui, |ui| {
                            for mode in SslMode::all() {
                                crate::widgets::combo_select(
                                    ui,
                                    &mut self.form.ssl_mode,
                                    mode,
                                    mode.dialog_label(),
                                );
                            }
                        });
                });
                self.ssl_keys_row(ui, label_w);
            }
            EngineKind::SqlServer => {
                self.network_common_fields(ui, label_w, field_w, &pal, true);
                form_row(ui, label_w, "", |ui| {
                    ui.checkbox(&mut self.form.encrypt, "Encrypt");
                    ui.add_space(16.0);
                    ui.checkbox(
                        &mut self.form.trust_server_certificate,
                        "Trust server certificate",
                    );
                });
                ui.add_space(4.0);
                if self.form.encrypt && !self.form.trust_server_certificate {
                    let mut pick_ca = false;
                    form_row(ui, label_w, "SSL CA", |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let btn_w = field_w - 36.0;
                            if ssl_pick_button(ui, "CA Cert…", &self.form.ssl_ca, btn_w) {
                                pick_ca = true;
                            }
                            if !self.form.ssl_ca.is_empty()
                                && ui
                                    .add_sized([28.0, 22.0], egui::Button::new(RichText::new("—").strong()))
                                    .on_hover_text("Clear CA path")
                                    .clicked()
                            {
                                self.form.ssl_ca.clear();
                            }
                        });
                    });
                    if pick_ca {
                        self.prompt_for(PathPurpose::SslCa);
                    }
                }
            }
            EngineKind::Redis => {
                self.network_common_fields(ui, label_w, field_w, &pal, false);
                form_row(ui, label_w, "Database", |ui| {
                    text_line(ui, "form-redis-db", &mut self.form.database, "0–15", field_w);
                });
                form_row(ui, label_w, "SSL mode", |ui| {
                    egui::ComboBox::from_id_salt("redis-ssl-mode")
                        .selected_text(self.form.ssl_mode.dialog_label())
                        .width(field_w)
                        .show_ui(ui, |ui| {
                            for mode in [
                                SslMode::Disable,
                                SslMode::Require,
                                SslMode::VerifyCa,
                                SslMode::VerifyFull,
                            ] {
                                crate::widgets::combo_select(
                                    ui,
                                    &mut self.form.ssl_mode,
                                    mode,
                                    mode.dialog_label(),
                                );
                            }
                        });
                });
            }
        }

        if self.form.engine.supports_ssh() {
            ui.add_space(4.0);
            form_row(ui, label_w, "SSH", |ui| {
                ui.add_enabled(
                    !self.form.busy,
                    egui::Checkbox::new(&mut self.form.over_ssh, "Connect over SSH"),
                );
            });
            if self.form.over_ssh {
                ui.add_space(4.0);
                form_row(ui, label_w, "SSH host", |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let port_w = 64.0;
                        let port_lbl_w = 28.0;
                        let host_w = field_w - port_w - port_lbl_w - 16.0;
                        text_line(
                            ui,
                            "form-ssh-host",
                            &mut self.form.ssh_host,
                            "bastion.example.com",
                            host_w,
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(port_lbl_w, 22.0),
                            Layout::centered_and_justified(egui::Direction::LeftToRight),
                            |ui| {
                                ui.label(RichText::new("Port").color(pal.text_muted).size(12.5));
                            },
                        );
                        text_line(ui, "form-ssh-port", &mut self.form.ssh_port, "22", port_w);
                    });
                });
                form_row(ui, label_w, "SSH user", |ui| {
                    text_line(
                        ui,
                        "form-ssh-user",
                        &mut self.form.ssh_user,
                        "ssh user",
                        field_w,
                    );
                });
                form_row(ui, label_w, "SSH auth", |ui| {
                    egui::ComboBox::from_id_salt("ssh-auth")
                        .selected_text(self.form.ssh_auth.label())
                        .width(field_w)
                        .show_ui(ui, |ui| {
                            for method in SshAuthMethod::all() {
                                crate::widgets::combo_select(
                                    ui,
                                    &mut self.form.ssh_auth,
                                    method,
                                    method.label(),
                                );
                            }
                        });
                });
                match self.form.ssh_auth {
                    SshAuthMethod::Password => {
                        form_row(ui, label_w, "SSH password", |ui| {
                            let pass_id = ui.make_persistent_id("form-ssh-password");
                            crate::edit_keys::show_singleline_password(
                                ui,
                                pass_id,
                                &mut self.form.ssh_password,
                                |edit| {
                                    edit.password(true)
                                        .hint_text("ssh password")
                                        .desired_width(field_w)
                                },
                            );
                        });
                    }
                    SshAuthMethod::PrivateKey => {
                        let mut browse_key = false;
                        form_row(ui, label_w, "Private key", |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let btn_w = 72.0;
                                let edit_w = field_w - btn_w - 8.0;
                                text_line(
                                    ui,
                                    "form-ssh-key",
                                    &mut self.form.ssh_private_key,
                                    "~/.ssh/id_rsa",
                                    edit_w,
                                );
                                if ui.add_sized([btn_w, 22.0], egui::Button::new("Browse…")).clicked() {
                                    browse_key = true;
                                }
                            });
                        });
                        if browse_key {
                            self.prompt_for(PathPurpose::SshKey);
                        }
                        form_row(ui, label_w, "Passphrase", |ui| {
                            let pass_id = ui.make_persistent_id("form-ssh-passphrase");
                            crate::edit_keys::show_singleline_password(
                                ui,
                                pass_id,
                                &mut self.form.ssh_passphrase,
                                |edit| {
                                    edit.password(true)
                                        .hint_text("optional")
                                        .desired_width(field_w)
                                },
                            );
                        });
                    }
                    SshAuthMethod::Agent => {
                        form_row(ui, label_w, "", |ui| {
                            ui.label(
                                RichText::new("Uses the local SSH agent (SSH_AUTH_SOCK).")
                                    .color(pal.text_muted)
                                    .size(12.0),
                            );
                        });
                        ui.add_space(4.0);
                    }
                }
            }
        } else {
            self.form.over_ssh = false;
        }

        if let Some(success) = &self.form.test_success {
            ui.add_space(8.0);
            widgets::success_banner(ui, "Connection successful", success);
        }
        if let (Some(title), Some(detail)) = (&self.form.error_title, &self.form.error_detail) {
            ui.add_space(8.0);
            widgets::connect_error_banner(ui, title, detail);
        }

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);

        let busy = self.form.busy;
        ui.horizontal(|ui| {
            let test = ui.add_enabled(!busy, egui::Button::new("Test Connection"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let connect = ui.add_enabled(!busy, egui::Button::new("Connect"));
                let save = ui.add_enabled(!busy, egui::Button::new("Save"));
                let cancel = ui.add_enabled(!busy, egui::Button::new("Cancel"));

                if cancel.clicked() {
                    self.show_form = false;
                }
                if save.clicked() {
                    let _ = self.save_form(true);
                }
                if connect.clicked() {
                    self.connect_form();
                }
            });
            if test.clicked() {
                self.test_form();
            }
        });

        if busy {
            ui.add_space(4.0);
            ui.label(
                RichText::new(if self.form.pending_test {
                    "Testing…"
                } else {
                    "Connecting…"
                })
                .color(pal.text_faint)
                .size(11.0),
            );
        }
    }

    fn network_common_fields(
        &mut self,
        ui: &mut egui::Ui,
        label_w: f32,
        field_w: f32,
        pal: &theme::Palette,
        require_user: bool,
    ) {
        let _ = require_user;
        form_row(ui, label_w, "Host/Socket", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let port_w = 64.0;
                let port_lbl_w = 28.0;
                let host_w = field_w - port_w - port_lbl_w - 16.0;
                text_line(ui, "form-host", &mut self.form.host, "127.0.0.1", host_w);
                ui.allocate_ui_with_layout(
                    egui::vec2(port_lbl_w, 22.0),
                    Layout::centered_and_justified(egui::Direction::LeftToRight),
                    |ui| {
                        ui.label(RichText::new("Port").color(pal.text_muted).size(12.5));
                    },
                );
                let port_hint = self.form.engine.default_port().to_string();
                text_line(ui, "form-port", &mut self.form.port, port_hint, port_w);
            });
        });

        let user_hint = if self.form.engine.is_redis() {
            "optional"
        } else {
            "user name"
        };
        form_row(ui, label_w, "User", |ui| {
            text_line(ui, "form-user", &mut self.form.username, user_hint, field_w);
        });

        form_row(ui, label_w, "Password", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let storage_w = 140.0;
                let pass_w = field_w - storage_w - 8.0;
                let pass_hint = if self.form.engine.is_redis() {
                    "optional"
                } else {
                    "password"
                };
                let pass_id = ui.make_persistent_id("form-password");
                crate::edit_keys::show_singleline_password(ui, pass_id, &mut self.form.password, |edit| {
                    edit.password(true)
                        .hint_text(pass_hint)
                        .desired_width(pass_w)
                });
                egui::ComboBox::from_id_salt("password-storage")
                    .selected_text(self.form.password_storage.short_label())
                    .width(storage_w)
                    .show_ui(ui, |ui| {
                        for mode in PasswordStorage::all() {
                            crate::widgets::combo_select(
                                ui,
                                &mut self.form.password_storage,
                                mode,
                                mode.label(),
                            );
                        }
                    });
            });
        });

        if !self.form.engine.is_redis() {
            form_row(ui, label_w, "Database", |ui| {
                text_line(
                    ui,
                    "form-database",
                    &mut self.form.database,
                    "database name",
                    field_w,
                );
            });
        }
    }

    fn ssl_keys_row(&mut self, ui: &mut egui::Ui, label_w: f32) {
        let field_w = CONNECTION_FIELD_WIDTH;
        let mut picked = None;
        form_row(ui, label_w, "SSL keys", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let has_keys = !self.form.ssl_key.is_empty()
                    || !self.form.ssl_cert.is_empty()
                    || !self.form.ssl_ca.is_empty();
                let clear_w = if has_keys { 26.0 } else { 0.0 };
                let spacing_total = if has_keys { 3.0 * 6.0 } else { 2.0 * 6.0 };
                let btn_w = ((field_w - clear_w - spacing_total) / 3.0).floor();
                if ssl_pick_button(ui, "Key…", &self.form.ssl_key, btn_w) {
                    picked = Some(PathPurpose::SslKey);
                }
                if ssl_pick_button(ui, "Cert…", &self.form.ssl_cert, btn_w) {
                    picked = Some(PathPurpose::SslCert);
                }
                if ssl_pick_button(ui, "CA Cert…", &self.form.ssl_ca, btn_w) {
                    picked = Some(PathPurpose::SslCa);
                }
                if has_keys
                    && ui
                        .add_sized([clear_w, 22.0], egui::Button::new(RichText::new("—").strong()))
                        .on_hover_text("Clear SSL key paths")
                        .clicked()
                {
                    self.form.ssl_key.clear();
                    self.form.ssl_cert.clear();
                    self.form.ssl_ca.clear();
                }
            });
        });
        if let Some(purpose) = picked {
            self.prompt_for(purpose);
        }
    }
}

impl TableXApp {
    fn show_notice_dialog(&mut self) {
        let Some(notice) = self.notice_dialog.clone() else {
            return;
        };
        if super::menu::consume_escape(&self.ctx) {
            self.notice_dialog = None;
            return;
        }
        let mut close = false;
        let mut open = true;
        let ctx = self.ctx.clone();
        egui::Window::new(notice.title)
            .id(egui::Id::unique("notice-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(CONFIRM_DIALOG_WIDTH, 140.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(&ctx, |ui| {
                let pal = theme::palette(ui.visuals().dark_mode);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (badge, color) = if notice.is_error {
                        ("!", pal.danger)
                    } else {
                        ("✓", pal.ok)
                    };
                    ui.label(RichText::new(badge).size(18.0).strong().color(color));
                    ui.add_space(6.0);
                    ui.label(RichText::new(&notice.message).size(13.0).color(pal.text));
                });
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("OK").clicked() {
                        close = true;
                    }
                });
            });
        if close || !open {
            self.notice_dialog = None;
        }
    }

    pub(super) fn open_save_snippet(&mut self) {
        let (default_name, sql, tab_id) = if let Some(tab) = self.tabs.get(self.active_tab) {
            if !tab.sql.trim().is_empty() {
                let name = if !tab.title.trim().is_empty() && !tab.title.starts_with("Query") {
                    tab.title.clone()
                } else {
                    tab.sql
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("Saved Query")
                        .chars()
                        .take(40)
                        .collect()
                };
                (name, tab.sql.clone(), Some(tab.id))
            } else {
                (
                    "New Query".to_string(),
                    "-- Write SQL here\n".to_string(),
                    Some(tab.id),
                )
            }
        } else {
            (
                "New Query".to_string(),
                "-- Write SQL here\n".to_string(),
                None,
            )
        };
        self.snippet_prompt = Some(super::SnippetPrompt {
            name: default_name,
            sql,
            tab_id,
            focus: true,
        });
    }

    fn show_snippet_prompt(&mut self) {
        if self.snippet_prompt.is_none() {
            return;
        }
        if super::menu::consume_escape(&self.ctx) {
            self.snippet_prompt = None;
            return;
        }
        let mut save = false;
        let mut close = false;
        let mut open = true;
        let ctx = self.ctx.clone();
        egui::Window::new("Save SQL Query")
            .id(egui::Id::unique("save-sql-query"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(CONFIRM_DIALOG_WIDTH, 148.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(&ctx, |ui| {
                let Some(prompt) = self.snippet_prompt.as_mut() else {
                    return;
                };
                let pal = theme::palette(ui.visuals().dark_mode);
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Query name")
                        .size(12.5)
                        .color(pal.text_muted),
                );
                let resp = text_line(
                    ui,
                    "snippet-name",
                    &mut prompt.name,
                    "e.g. 01.2.26 testing sql",
                    CONFIRM_DIALOG_WIDTH - 28.0,
                );
                if prompt.focus {
                    resp.request_focus();
                    prompt.focus = false;
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
                let lines = prompt.sql.lines().count().max(1);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("{lines} line{} of SQL", if lines == 1 { "" } else { "s" }))
                        .size(11.5)
                        .color(pal.text_faint),
                );
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_save = !prompt.name.trim().is_empty();
                    if ui.add_enabled(can_save, egui::Button::new("Save")).clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if save {
            if let Some(prompt) = self.snippet_prompt.take() {
                let name = prompt.name.trim().to_string();
                if !name.is_empty() {
                    self.store.add_saved_query(name.clone(), prompt.sql);
                    if let Err(err) = self.store.save() {
                        self.push_toast(format!("Could not save query: {err}"));
                    } else {
                        if let Some(tab_id) = prompt.tab_id {
                            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                                tab.title = name.clone();
                            }
                        }
                        self.sidebar_tab = super::SidebarTab::Queries;
                        self.push_toast(format!("Saved query \"{name}\"."));
                    }
                }
            }
        } else if close || !open {
            self.snippet_prompt = None;
        }
    }
}

fn text_line(
    ui: &mut egui::Ui,
    salt: &str,
    text: &mut String,
    hint: impl Into<egui::WidgetText>,
    width: f32,
) -> egui::Response {
    let id = ui.make_persistent_id(salt);
    crate::edit_keys::show_singleline(ui, id, text, |edit| {
        edit.hint_text(hint).desired_width(width)
    })
}

fn form_row(ui: &mut egui::Ui, label_w: f32, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let pal = theme::palette(ui.visuals().dark_mode);
        ui.allocate_ui_with_layout(
            egui::vec2(label_w, 22.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.label(RichText::new(label).size(12.5).color(pal.text_muted));
            },
        );
        ui.add_space(8.0);
        add(ui);
    });
    ui.add_space(4.0);
}

/// When `TABLEX_LAYOUT_LOG` is set, append panel/dialog sizes for growth tests.
pub(super) fn layout_trace(name: &str, width: f32, height: f32) {
    use std::sync::OnceLock;
    static PATH: OnceLock<Option<String>> = OnceLock::new();
    let Some(path) = PATH
        .get_or_init(|| std::env::var("TABLEX_LAYOUT_LOG").ok())
        .as_ref()
    else {
        return;
    };
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            file,
            "{:.3}\t{name}\t{width:.2}\t{height:.2}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0)
        );
    }
}

fn ssl_pick_button(ui: &mut egui::Ui, label: &str, path: &str, width: f32) -> bool {
    let text = if path.trim().is_empty() {
        label.to_string()
    } else {
        std::path::Path::new(path.trim())
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(label)
            .to_string()
    };
    let response = ui
        .add_sized([width, 22.0], egui::Button::new(text))
        .on_hover_text(if path.is_empty() {
            label.to_string()
        } else {
            path.to_string()
        });
    response.clicked()
}
