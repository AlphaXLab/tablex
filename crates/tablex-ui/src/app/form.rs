use eframe::egui::{self, RichText};
use tablex_core::{EngineKind, Environment, SslMode};

use crate::theme;
use crate::widgets;

use super::TableXApp;

impl TableXApp {
    pub(super) fn overlays(&mut self) {
        if self.show_form {
            let mut open = true;
            let ctx = self.ctx.clone();
            egui::Window::new("Connection")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(480.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(&ctx, |ui| self.form_contents(ui));
            if !open {
                self.show_form = false;
            }
        }
        if let Some(id) = self.confirm_delete {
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
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 40.0))
                .show(&ctx, |ui| {
                    ui.label(format!(
                        "Delete \"{name}\"? Saved settings for it will be removed."
                    ));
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
        ui.label(RichText::new("Import URL").color(pal.text_muted).size(12.0));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.form.import_url)
                    .hint_text("postgres://user@localhost/db")
                    .desired_width(320.0),
            );
            if ui.button("Apply").clicked() {
                self.apply_import_url();
            }
        });
        ui.add_space(8.0);

        labeled(ui, "Name", |ui| {
            ui.text_edit_singleline(&mut self.form.name);
        });
        labeled(ui, "Group", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.form.group)
                    .hint_text("Local")
                    .desired_width(220.0),
            );
        });
        labeled(ui, "Environment", |ui| {
            egui::ComboBox::from_id_salt("connection-environment")
                .selected_text(self.form.environment.label())
                .show_ui(ui, |ui| {
                    for environment in Environment::all() {
                        ui.selectable_value(
                            &mut self.form.environment,
                            environment,
                            environment.label(),
                        );
                    }
                });
        });

        let previous = self.form.engine;
        labeled(ui, "Engine", |ui| {
            egui::ComboBox::from_id_salt("connection-engine")
                .selected_text(self.form.engine.label())
                .show_ui(ui, |ui| {
                    for engine in EngineKind::all() {
                        ui.selectable_value(&mut self.form.engine, engine, engine.label());
                    }
                });
        });
        if self.form.engine != previous {
            let port = self.form.port.trim().to_string();
            let was_default =
                port.is_empty() || port == "0" || port == previous.default_port().to_string();
            if was_default && self.form.engine != EngineKind::Sqlite {
                self.form.port = self.form.engine.default_port().to_string();
            }
        }

        match self.form.engine {
            EngineKind::Sqlite => {
                labeled(ui, "File", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.form.file_path)
                            .hint_text("/path/to/database.db")
                            .desired_width(280.0),
                    );
                });
                ui.checkbox(
                    &mut self.form.create_if_missing,
                    "Create the file if it is missing",
                );
            }
            EngineKind::Postgres | EngineKind::Mysql => {
                labeled(ui, "Host", |ui| {
                    ui.text_edit_singleline(&mut self.form.host);
                });
                labeled(ui, "Port", |ui| {
                    ui.text_edit_singleline(&mut self.form.port);
                });
                labeled(ui, "User", |ui| {
                    ui.text_edit_singleline(&mut self.form.username);
                });
                labeled(ui, "Password", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.form.password).password(true));
                });
                labeled(ui, "Database", |ui| {
                    ui.text_edit_singleline(&mut self.form.database);
                });
                labeled(ui, "SSL", |ui| {
                    egui::ComboBox::from_id_salt("ssl-mode")
                        .selected_text(self.form.ssl_mode.label())
                        .show_ui(ui, |ui| {
                            for mode in [SslMode::Disable, SslMode::Prefer, SslMode::Require] {
                                ui.selectable_value(&mut self.form.ssl_mode, mode, mode.label());
                            }
                        });
                });
                ui.label(
                    RichText::new(
                        "prefer tries TLS and then falls back. verify-ca / verify-full are stored as require.",
                    )
                    .color(pal.text_faint)
                    .size(11.0),
                );
            }
        }

        if let Some(error) = &self.form.error {
            ui.add_space(6.0);
            widgets::error_banner(ui, error);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                self.save_form(false);
            }
            if ui.button("Save & connect").clicked() {
                self.save_form(true);
            }
            if ui.button("Cancel").clicked() {
                self.show_form = false;
            }
        });
        ui.label(
            RichText::new(format!("Saved to {}", self.store.path().display()))
                .color(pal.text_faint)
                .size(11.0),
        );
    }
}

fn labeled(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [96.0, 18.0],
            egui::Label::new(egui::RichText::new(label).size(12.5)),
        );
        add(ui);
    });
}
