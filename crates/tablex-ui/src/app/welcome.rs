use eframe::egui::{self, Align, Align2, Frame, Layout, Margin, Sense};
use tablex_core::{EngineKind, Environment, StatusColor};
use uuid::Uuid;

use crate::icons::Icon;
use crate::theme;
use crate::widgets;

use super::TableXApp;

struct ConnRow {
    id: Uuid,
    name: String,
    engine: EngineKind,
    environment: Environment,
    status_color: StatusColor,
    subtitle: String,
    group: String,
    connected: bool,
}

impl TableXApp {
    pub(super) fn show_welcome(&mut self, ui: &mut egui::Ui) {
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            let path = file.path();
            if !path.as_os_str().is_empty() {
                let path_str = path.to_string_lossy();
                if let Ok(config) = tablex_core::parse_connection_url(&path_str) {
                    let id = config.id;
                    self.store.upsert(config);
                    self.connect_id(id);
                    return;
                }
            }
        }

        let pal = theme::palette(ui.visuals().dark_mode);
        egui::Panel::left("welcome-brand")
            .resizable(false)
            // welcome-window.png divider sits near x=576 at 2× → 288 pt.
            .exact_size(288.0)
            .frame(
                Frame::new()
                    .fill(pal.sidebar)
                    .inner_margin(Margin::symmetric(22, 20)),
            )
            .show(ui, |ui| self.welcome_brand(ui));
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(pal.canvas)
                    .inner_margin(Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| self.welcome_list(ui));
    }

    fn welcome_brand(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let width = ui.available_width();
        let (band, _) = ui.allocate_exact_size(egui::vec2(width, 108.0), Sense::hover());
        let logo = egui::Rect::from_center_size(band.center(), egui::vec2(84.0, 84.0));
        widgets::logo(ui, logo);

        ui.add_space(theme::SPACE_4);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("TableX")
                    .font(theme::semi(30.0))
                    .color(pal.text),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                    .color(pal.text_muted)
                    .size(13.0),
            );
        });

        ui.add_space(theme::SPACE_5);
        let mut create = false;
        let mut backup = false;
        let mut restore = false;
        let mut demo = false;
        let mut import = false;
        if widgets::wide_button(ui, Icon::Backup, "Backup database…").clicked() {
            backup = true;
        }
        ui.add_space(theme::SPACE_3);
        if widgets::wide_button(ui, Icon::Restore, "Restore database…").clicked() {
            restore = true;
        }
        ui.add_space(theme::SPACE_3);
        if widgets::wide_button(ui, Icon::Plus, "Create connection…").clicked() {
            create = true;
        }
        ui.add_space(theme::SPACE_3);
        if widgets::wide_button(ui, Icon::Import, "Import data…").clicked() {
            import = true;
        }
        ui.add_space(theme::SPACE_3);
        if widgets::wide_button(ui, Icon::Table, "Open demo database").clicked() {
            demo = true;
        }

        if self.status != "Ready" {
            ui.add_space(16.0);
            ui.label(
                egui::RichText::new(&self.status)
                    .color(pal.text_muted)
                    .size(12.0),
            );
        }

        let theme_now = self.store.theme();
        let mut toggle = false;
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let icon = if theme_now == tablex_core::ThemePreference::Dark {
                    Icon::Sun
                } else {
                    Icon::Moon
                };
                let next = theme_now.toggled();
                if widgets::icon_button(ui, icon, "Switch theme", false, 28.0).clicked() {
                    toggle = true;
                }
                ui.label(
                    egui::RichText::new(format!("Theme: {}", theme_now.label()))
                        .color(pal.text_muted)
                        .size(12.5),
                );
                let _ = next;
            });
        });

        if toggle {
            self.set_theme(theme_now.toggled());
        }
        if create {
            self.begin_new_connection();
        }
        if backup {
            self.backup_selected();
        }
        if restore {
            self.restore_selected();
        }
        if demo {
            self.open_demo();
        }
        if import {
            self.open_import();
        }
    }

    fn welcome_list(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let mut create = false;
        let mut import = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if widgets::icon_button(ui, Icon::Import, "Import", false, 32.0).clicked() {
                import = true;
            }
            if widgets::icon_button(ui, Icon::Plus, "New connection", false, 32.0).clicked() {
                create = true;
            }
            widgets::search_field(ui, &mut self.filter, "Search for connection…", false);
        });
        ui.add_space(8.0);
        ui.label(widgets::faint(
            "Double-click a connection, or select it and press Enter.",
            pal,
        ));
        ui.add_space(6.0);
        let separator = ui.available_rect_before_wrap();
        ui.painter().hline(
            separator.x_range(),
            separator.top(),
            egui::Stroke::new(1.0, pal.separator),
        );
        ui.add_space(8.0);

        let rows = self.connection_rows();
        let mut groups: Vec<(String, Vec<ConnRow>)> = Vec::new();
        for row in rows {
            if let Some((_, bucket)) = groups.iter_mut().find(|(name, _)| name == &row.group) {
                bucket.push(row);
            } else {
                groups.push((row.group.clone(), vec![row]));
            }
        }

        let mut connect: Option<Uuid> = None;
        let mut edit: Option<Uuid> = None;
        let mut disconnect: Option<Uuid> = None;
        let mut delete: Option<Uuid> = None;
        let mut import_into: Option<Uuid> = None;
        let mut export_from: Option<Uuid> = None;
        let mut toggle_group: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("welcome-connections")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if groups.is_empty() {
                    ui.add_space(48.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("No connections yet")
                                .font(theme::semi(16.0))
                                .color(pal.text),
                        );
                        ui.add_space(6.0);
                        ui.label(widgets::faint(
                            "Create a connection or open the demo SQLite database.",
                            pal,
                        ));
                    });
                }
                for (group, rows) in &groups {
                    let collapsed = self.collapsed_groups.contains(group);
                    if group_header(ui, group, rows.len(), !collapsed).clicked() {
                        toggle_group = Some(group.clone());
                    }
                    if collapsed {
                        continue;
                    }
                    for row in rows {
                        let selected = self.selected == Some(row.id);
                        let response = connection_row(ui, row, selected);
                        if response.clicked() {
                            self.selected = Some(row.id);
                        }
                        if response.double_clicked() {
                            connect = Some(row.id);
                        }
                        response.context_menu(|ui| {
                            if ui.button("Connect").clicked() {
                                connect = Some(row.id);
                                ui.close();
                            }
                            if ui.button("Edit").clicked() {
                                edit = Some(row.id);
                                ui.close();
                            }
                            if row.connected && ui.button("Disconnect").clicked() {
                                disconnect = Some(row.id);
                                ui.close();
                            }
                            if ui.button("Delete").clicked() {
                                delete = Some(row.id);
                                ui.close();
                            }
                            if !row.engine.is_redis() {
                                if ui.button("Import…").clicked() {
                                    import_into = Some(row.id);
                                    ui.close();
                                }
                                if ui.button("Export…").clicked() {
                                    export_from = Some(row.id);
                                    ui.close();
                                }
                            }
                        });
                    }
                    ui.add_space(8.0);
                }
            });

        if create {
            self.begin_new_connection();
        }
        if import {
            self.open_import();
        }
        if let Some(group) = toggle_group {
            if !self.collapsed_groups.remove(&group) {
                self.collapsed_groups.insert(group);
            }
        }
        if let Some(id) = import_into {
            self.open_connection_import(id);
        }
        if let Some(id) = export_from {
            self.open_connection_export(id);
        }
        if let Some(id) = edit {
            self.selected = Some(id);
            self.edit_connection(id);
        }
        if let Some(id) = disconnect {
            self.disconnect_id(id);
        }
        if let Some(id) = delete {
            self.selected = Some(id);
            self.confirm_delete = Some(id);
        }
        let activate = connect.or_else(|| {
            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            if enter
                && !ui.ctx().egui_wants_keyboard_input()
                && !self.show_form
                && self.confirm_delete.is_none()
            {
                self.selected
            } else {
                None
            }
        });
        if let Some(id) = activate {
            self.connect_id(id);
        }
    }

    fn connection_rows(&self) -> Vec<ConnRow> {
        let filter = self.filter.trim().to_ascii_lowercase();
        self.store
            .connections()
            .iter()
            .filter(|config| {
                if filter.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {} {}",
                    config.name,
                    config.host,
                    config.database,
                    config.file_path,
                    config.group_label(),
                    config.environment.label()
                )
                .to_ascii_lowercase();
                hay.contains(&filter)
            })
            .map(|config| ConnRow {
                id: config.id,
                name: config.name.clone(),
                engine: config.engine,
                environment: config.environment,
                status_color: config.status_color,
                subtitle: config.subtitle(),
                group: config.group_label(),
                connected: self.is_connected(config.id),
            })
            .collect()
    }
}

fn group_header(ui: &mut egui::Ui, name: &str, count: usize, open: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, pal.hover);
    }
    let chevron = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    crate::icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 8.0), egui::vec2(16.0, 16.0)),
        chevron,
        pal.text_faint,
    );
    crate::icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(rect.min + egui::vec2(24.0, 8.0), egui::vec2(16.0, 16.0)),
        Icon::Plug,
        pal.accent,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(46.0, 0.0),
        Align2::LEFT_CENTER,
        name,
        theme::semi(14.0),
        pal.text,
    );
    ui.painter().text(
        rect.right_center() + egui::vec2(-8.0, 0.0),
        Align2::RIGHT_CENTER,
        count.to_string(),
        theme::ui(12.0),
        pal.text_faint,
    );
    response
}

fn connection_row(ui: &mut egui::Ui, row: &ConnRow, selected: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), Sense::click());
    let bg = if selected {
        pal.selection
    } else if response.hovered() {
        pal.hover
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(
            rect.shrink2(egui::vec2(0.0, 1.0)),
            egui::CornerRadius::ZERO,
            bg,
        );
    }

    let badge_rect =
        egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 12.0), egui::vec2(28.0, 28.0));
    let painter = ui.painter();
    painter.circle_filled(badge_rect.center(), 14.0, theme::engine_fill(row.engine));
    painter.text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        row.engine.badge(),
        theme::semi(11.0),
        egui::Color32::WHITE,
    );
    // Status color swatch at the left of the badge.
    let status = theme::status_swatch(row.status_color);
    painter.rect_filled(
        egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 20.0), egui::vec2(4.0, 12.0)),
        egui::CornerRadius::ZERO,
        status,
    );
    if row.connected {
        let dot = badge_rect.right_bottom() + egui::vec2(-1.0, -1.0);
        painter.circle_filled(dot, 4.0, pal.ok);
        painter.circle_stroke(dot, 4.0, egui::Stroke::new(1.5, pal.canvas));
    }

    let name_pos = rect.min + egui::vec2(50.0, 10.0);
    let name_galley = painter.layout_no_wrap(row.name.clone(), theme::semi(13.5), pal.text);
    painter.galley(name_pos, name_galley.clone(), pal.text);
    let tag = format!("({})", row.environment.label());
    painter.text(
        name_pos + egui::vec2(name_galley.size().x + 6.0, 1.0),
        Align2::LEFT_TOP,
        tag,
        theme::ui(12.5),
        theme::environment_color(row.environment, ui.visuals().dark_mode),
    );

    let mut sub = painter.clone();
    let sub_rect = egui::Rect::from_min_max(
        rect.min + egui::vec2(50.0, 28.0),
        rect.max + egui::vec2(-12.0, 0.0),
    );
    sub.shrink_clip_rect(sub_rect);
    sub.text(
        sub_rect.left_top(),
        Align2::LEFT_TOP,
        &row.subtitle,
        theme::ui(11.5),
        pal.text_faint,
    );
    response
}
