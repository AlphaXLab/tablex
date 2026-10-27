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
        self.show_settings_dialog();
        self.show_save_as_dialog();
        self.show_path_prompt();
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

        // Import URL stays available but compact — not part of the TablePlus chrome.
        form_row(ui, label_w, "Import URL", |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.form.import_url)
                        .hint_text("postgres://user@localhost/db")
                        .desired_width((field_w - 72.0).max(160.0)),
                );
                if ui.button("Apply").clicked() {
                    self.apply_import_url();
                }
            });
        });
        ui.add_space(6.0);

        form_row(ui, label_w, "Name", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.form.name)
                    .hint_text("Connection name")
                    .desired_width(field_w),
            );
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
                        .rect_filled(rect, egui::CornerRadius::same(4), swatch);
                    if selected {
                        ui.painter().rect_stroke(
                            rect,
                            egui::CornerRadius::same(4),
                            egui::Stroke::new(2.0, pal.text),
                            egui::StrokeKind::Outside,
                        );
                    } else if response.hovered() {
                        ui.painter().rect_stroke(
                            rect,
                            egui::CornerRadius::same(4),
                            egui::Stroke::new(1.0, pal.text_muted),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if response.clicked() {
                        self.form.status_color = color;
                    }
                    response.on_hover_text(color.label());
                }
                ui.add_space(12.0);
                ui.label(RichText::new("Tag").color(pal.text_muted).size(12.5));
                egui::ComboBox::from_id_salt("connection-tag")
                    .selected_text(self.form.environment.label())
                    .width(130.0)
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
            });
        });

        form_row(ui, label_w, "Group", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.form.group)
                    .hint_text("Connections")
                    .desired_width(field_w),
            );
        });

        let previous = self.form.engine;
        form_row(ui, label_w, "Engine", |ui| {
            egui::ComboBox::from_id_salt("connection-engine")
                .selected_text(self.form.engine.label())
                .width(field_w.min(220.0))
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
                        ui.add(
                            egui::TextEdit::singleline(&mut self.form.file_path)
                                .hint_text("/path/to/database.db")
                                .desired_width((field_w - 72.0).max(160.0)),
                        );
                        if ui.button("Browse…").clicked() {
                            browse_sqlite = true;
                        }
                    });
                });
                if browse_sqlite {
                    self.prompt_for(PathPurpose::SqliteBrowse);
                }
                ui.horizontal(|ui| {
                    ui.add_sized([label_w, 18.0], egui::Label::new(""));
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
                        .width(field_w.min(280.0))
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
                ui.horizontal(|ui| {
                    ui.add_sized([label_w, 18.0], egui::Label::new(""));
                    ui.checkbox(&mut self.form.encrypt, "Encrypt");
                    ui.add_space(12.0);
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
                            if ssl_pick_button(ui, "CA Cert…", &self.form.ssl_ca) {
                                pick_ca = true;
                            }
                            if !self.form.ssl_ca.is_empty()
                                && ui
                                    .button(RichText::new("—").strong())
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
                    ui.add(
                        egui::TextEdit::singleline(&mut self.form.database)
                            .hint_text("0–15")
                            .desired_width(field_w.min(80.0)),
                    );
                });
                form_row(ui, label_w, "SSL mode", |ui| {
                    egui::ComboBox::from_id_salt("redis-ssl-mode")
                        .selected_text(self.form.ssl_mode.dialog_label())
                        .width(field_w.min(280.0))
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
            ui.horizontal(|ui| {
                ui.add_sized([label_w, 18.0], egui::Label::new(""));
                ui.add_enabled(
                    !self.form.busy,
                    egui::Checkbox::new(&mut self.form.over_ssh, "Over SSH"),
                );
            });
            if self.form.over_ssh {
                ui.add_space(4.0);
                form_row(ui, label_w, "SSH host", |ui| {
                    ui.horizontal(|ui| {
                        let host_w = (field_w - 120.0).max(160.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.form.ssh_host)
                                .hint_text("bastion.example.com")
                                .desired_width(host_w),
                        );
                        ui.label(RichText::new("Port").color(pal.text_muted).size(12.5));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.form.ssh_port)
                                .hint_text("22")
                                .desired_width(72.0),
                        );
                    });
                });
                form_row(ui, label_w, "SSH user", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.form.ssh_user)
                            .hint_text("ssh user")
                            .desired_width(field_w),
                    );
                });
                form_row(ui, label_w, "SSH auth", |ui| {
                    egui::ComboBox::from_id_salt("ssh-auth")
                        .selected_text(self.form.ssh_auth.label())
                        .width(field_w.min(220.0))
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
                            ui.add(
                                egui::TextEdit::singleline(&mut self.form.ssh_password)
                                    .password(true)
                                    .hint_text("ssh password")
                                    .desired_width(field_w),
                            );
                        });
                    }
                    SshAuthMethod::PrivateKey => {
                        let mut browse_key = false;
                        form_row(ui, label_w, "Private key", |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.form.ssh_private_key)
                                        .hint_text("~/.ssh/id_rsa")
                                        .desired_width((field_w - 72.0).max(160.0)),
                                );
                                if ui.button("Browse…").clicked() {
                                    browse_key = true;
                                }
                            });
                        });
                        if browse_key {
                            self.prompt_for(PathPurpose::SshKey);
                        }
                        form_row(ui, label_w, "Passphrase", |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.form.ssh_passphrase)
                                    .password(true)
                                    .hint_text("optional")
                                    .desired_width(field_w),
                            );
                        });
                    }
                    SshAuthMethod::Agent => {
                        ui.horizontal(|ui| {
                            ui.add_sized([label_w, 18.0], egui::Label::new(""));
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
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let connect = ui.add_enabled(!busy, egui::Button::new("Connect"));
                let test = ui.add_enabled(!busy, egui::Button::new("Test"));
                let save = ui.add_enabled(!busy, egui::Button::new("Save"));
                let cancel = ui.add_enabled(!busy, egui::Button::new("Cancel"));

                if cancel.clicked() {
                    self.show_form = false;
                }
                if save.clicked() {
                    let _ = self.save_form(true);
                }
                if test.clicked() {
                    self.test_form();
                }
                if connect.clicked() {
                    self.connect_form();
                }
            });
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
                let host_w = (field_w - 120.0).max(160.0);
                text_line(ui, "form-host", &mut self.form.host, "127.0.0.1", host_w);
                ui.label(RichText::new("Port").color(pal.text_muted).size(12.5));
                let port_hint = self.form.engine.default_port().to_string();
                text_line(ui, "form-port", &mut self.form.port, port_hint, 72.0);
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
                let pass_w = (field_w - 160.0).max(120.0);
                let pass_hint = if self.form.engine.is_redis() {
                    "optional"
                } else {
                    "password"
                };
                let pass_id = ui.make_persistent_id("form-password");
                crate::edit_keys::show_singleline(ui, pass_id, &mut self.form.password, |edit| {
                    edit.password(true)
                        .hint_text(pass_hint)
                        .desired_width(pass_w)
                });
                egui::ComboBox::from_id_salt("password-storage")
                    .selected_text(self.form.password_storage.label())
                    .width(148.0)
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
                ui.add(
                    egui::TextEdit::singleline(&mut self.form.database)
                        .hint_text("database name")
                        .desired_width(field_w),
                );
            });
        }
    }

    fn ssl_keys_row(&mut self, ui: &mut egui::Ui, label_w: f32) {
        let mut picked = None;
        form_row(ui, label_w, "SSL keys", |ui| {
            ui.horizontal(|ui| {
                if ssl_pick_button(ui, "Key…", &self.form.ssl_key) {
                    picked = Some(PathPurpose::SslKey);
                }
                if ssl_pick_button(ui, "Cert…", &self.form.ssl_cert) {
                    picked = Some(PathPurpose::SslCert);
                }
                if ssl_pick_button(ui, "CA Cert…", &self.form.ssl_ca) {
                    picked = Some(PathPurpose::SslCa);
                }
                if (!self.form.ssl_key.is_empty()
                    || !self.form.ssl_cert.is_empty()
                    || !self.form.ssl_ca.is_empty())
                    && ui
                        .button(RichText::new("—").strong())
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

fn ssl_pick_button(ui: &mut egui::Ui, label: &str, path: &str) -> bool {
    let text = if path.trim().is_empty() {
        label.to_string()
    } else {
        std::path::Path::new(path.trim())
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(label)
            .to_string()
    };
    let response = ui.button(text).on_hover_text(if path.is_empty() {
        label.to_string()
    } else {
        path.to_string()
    });
    response.clicked()
}
