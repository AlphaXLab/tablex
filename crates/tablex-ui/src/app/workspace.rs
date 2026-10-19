use eframe::egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, UiBuilder,
};
use tablex_core::{CellValue, ConnectionConfig, EngineKind, Environment, RelationKind, SslMode};

use crate::grid;
use crate::highlight;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::widgets;

use super::table_sql::{FilterOp, RowFilter};
use super::{file_name, LiveState, SidebarTab, TabKind, TableMode, TableXApp};

impl TableXApp {
    pub(super) fn show_workspace(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let production = self
            .focused_config()
            .is_some_and(|config| config.environment == Environment::Production);
        if production {
            let screen = ui.ctx().content_rect();
            let bar = Rect::from_min_size(screen.min, egui::vec2(screen.width(), 3.0));
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, pal.production);
        }

        egui::Panel::top("toolbar")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(pal.chrome)
                    .inner_margin(Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| self.toolbar(ui));

        if self.show_sidebar {
            egui::Panel::left("sidebar")
                .resizable(true)
                .default_size(252.0)
                .min_size(200.0)
                .max_size(440.0)
                .frame(
                    Frame::new()
                        .fill(pal.sidebar)
                        .inner_margin(Margin::symmetric(8, 8)),
                )
                .show(ui, |ui| self.sidebar(ui));
        }
        if self.show_inspector {
            egui::Panel::right("inspector")
                .resizable(true)
                .default_size(280.0)
                .min_size(200.0)
                .max_size(460.0)
                .frame(
                    Frame::new()
                        .fill(pal.sidebar)
                        .inner_margin(Margin::symmetric(10, 8)),
                )
                .show(ui, |ui| self.inspector(ui));
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(pal.canvas).inner_margin(Margin::same(0)))
            .show(ui, |ui| self.main_area(ui));
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let theme_now = self.store.theme();
        let mut open_connections = false;
        let mut refresh = false;
        let mut disconnect = false;
        let mut open_import = false;
        let mut toggle_theme = false;
        let mut toggle_read_only = false;
        let mut quick_look = false;
        let mut sidebar = self.show_sidebar;
        let mut inspector = self.show_inspector;
        let read_only = self.read_only;
        let schemas: Vec<String> = self
            .focus_id()
            .and_then(|id| self.live.get(&id))
            .map(|live| {
                live.schemas
                    .iter()
                    .map(|schema| schema.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut schema_pick: Option<Option<String>> = None;

        let row = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if widgets::icon_button(ui, Icon::Plug, "Open a connection", false, 30.0).clicked()
                {
                    open_connections = true;
                }
                if widgets::icon_button(ui, Icon::CircleX, "Disconnect", false, 30.0).clicked() {
                    disconnect = true;
                }
                if widgets::icon_button(ui, Icon::Eye, "Quick Look", false, 30.0).clicked() {
                    quick_look = true;
                }
                if widgets::icon_button(ui, Icon::ListArrow, "Import data", false, 30.0).clicked() {
                    open_import = true;
                }
                let lock_icon = if read_only { Icon::Lock } else { Icon::Unlock };
                if widgets::icon_button(ui, lock_icon, "Read-only", read_only, 30.0).clicked() {
                    toggle_read_only = true;
                }
                let db_button = widgets::icon_button(
                    ui,
                    Icon::Database,
                    "Schemas",
                    self.schema_focus.is_some(),
                    30.0,
                );
                egui::Popup::menu(&db_button).show(|ui| {
                    ui.set_min_width(180.0);
                    if ui
                        .selectable_label(self.schema_focus.is_none(), "All schemas")
                        .clicked()
                    {
                        schema_pick = Some(None);
                    }
                    if schemas.is_empty() {
                        ui.label(widgets::faint("Connect to list schemas.", pal));
                    }
                    for name in &schemas {
                        let on = self.schema_focus.as_deref() == Some(name.as_str());
                        if ui.selectable_label(on, name).clicked() {
                            schema_pick = Some(Some(name.clone()));
                        }
                    }
                });
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if widgets::icon_button(
                        ui,
                        Icon::SidebarRight,
                        "Toggle inspector",
                        inspector,
                        30.0,
                    )
                    .clicked()
                    {
                        inspector = !inspector;
                    }
                    if widgets::icon_button(ui, Icon::SidebarLeft, "Toggle sidebar", sidebar, 30.0)
                        .clicked()
                    {
                        sidebar = !sidebar;
                    }
                    let theme_icon = if theme_now == tablex_core::ThemePreference::Dark {
                        Icon::Sun
                    } else {
                        Icon::Moon
                    };
                    if widgets::icon_button(ui, theme_icon, "Switch theme", false, 30.0).clicked() {
                        toggle_theme = true;
                    }
                    if widgets::icon_button(ui, Icon::Refresh, "Refresh schemas", false, 30.0)
                        .clicked()
                    {
                        refresh = true;
                    }
                });
            })
            .response
            .rect;
        let bounds = ui.max_rect();
        let band = Rect::from_x_y_ranges(bounds.x_range(), row.y_range());

        if let Some(config) = self.focused_config() {
            let state = self.live.get(&config.id).map(|live| &live.state);
            let object = self.tabs.get(self.active_tab).map(|tab| tab.title.clone());
            let text = pill_text(&config, state, object.as_deref());
            let pill_w = (text.chars().count() as f32 * 6.7 + 28.0)
                .clamp(220.0, (band.width() - 460.0).max(220.0));
            let sql_w = 36.0;
            let group_w = sql_w + 8.0 + pill_w;
            let group = Rect::from_center_size(band.center(), egui::vec2(group_w, 26.0));
            let mut label = ui.painter().clone();
            label.set_clip_rect(Rect::from_min_max(
                group.min,
                egui::pos2(group.min.x + sql_w, group.max.y),
            ));
            label.text(
                egui::pos2(group.min.x, group.center().y),
                Align2::LEFT_CENTER,
                "SQL",
                theme::semi(12.0),
                pal.text_faint,
            );
            let rect = Rect::from_min_max(
                egui::pos2(group.min.x + sql_w + 8.0, group.min.y),
                group.max,
            );
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            status_pill(
                &mut child,
                &text,
                config.environment == Environment::Production,
                pal,
            );
        }

        let line = ui.max_rect();
        ui.painter().hline(
            line.x_range(),
            line.bottom(),
            Stroke::new(1.0, pal.separator),
        );

        self.show_sidebar = sidebar;
        self.show_inspector = inspector;
        if let Some(focus) = schema_pick {
            self.schema_focus = focus;
            let message = match &self.schema_focus {
                Some(name) => format!("Showing schema {name}"),
                None => "Showing every schema".into(),
            };
            self.push_toast(message);
        }
        if open_connections {
            self.screen = super::Screen::Welcome;
            self.status = "Choose a connection".into();
        }
        if quick_look {
            self.push_toast("Quick Look is not in this version yet.");
        }
        if toggle_read_only {
            self.read_only = !self.read_only;
            let message = if self.read_only {
                "Read-only is on. Changes are blocked."
            } else {
                "Read-only is off."
            };
            self.push_toast(message);
        }
        if refresh {
            if let Some(id) = self.focus_id() {
                if self.is_connected(id) {
                    if let Some(live) = self.live.get_mut(&id) {
                        for node in &mut live.schemas {
                            node.relations = None;
                            node.loading = false;
                            node.error = None;
                        }
                    }
                    self.engine.refresh_schemas(id);
                    self.request_tick();
                }
            }
        }
        if disconnect {
            if let Some(id) = self.focus_id() {
                if self.is_connected(id) {
                    self.disconnect_id(id);
                    self.push_toast("Disconnecting…");
                } else {
                    self.push_toast("No open connection to disconnect.");
                }
            } else {
                self.push_toast("No open connection to disconnect.");
            }
        }
        if open_import {
            self.open_import();
        }
        if toggle_theme {
            self.set_theme(theme_now.toggled());
        }
    }

    pub(super) fn paint_toast(&self) {
        let now = self.ctx.input(|input| input.time);
        if self.toast.is_empty() || now >= self.toast_until {
            return;
        }
        let text = self.toast.clone();
        let ctx = self.ctx.clone();
        egui::Area::new(egui::Id::unique("status-toast"))
            .anchor(Align2::CENTER_TOP, egui::vec2(0.0, 52.0))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(&ctx, |ui| {
                let pal = theme::palette(ui.visuals().dark_mode);
                ui.set_max_width(520.0);
                Frame::new()
                    .fill(pal.elevated)
                    .stroke(Stroke::new(1.0, pal.separator))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(14, 8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 2],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    })
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(text).color(pal.text).size(13.0));
                    });
            });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        if let Some(next) = segmented(ui, self.sidebar_tab) {
            self.sidebar_tab = next;
        }
        ui.add_space(8.0);
        match self.sidebar_tab {
            SidebarTab::Items => self.items_tab(ui),
            SidebarTab::Queries => self.queries_tab(ui),
            SidebarTab::History => self.history_tab(ui),
        }
        let rect = ui.max_rect();
        ui.painter().vline(
            rect.right(),
            rect.y_range(),
            Stroke::new(1.0, pal.separator),
        );
    }

    fn items_tab(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let mut kind_tables = self.kind_tables;
        let mut kind_views = self.kind_views;
        let mut kind_functions = self.kind_functions;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let search_w = (ui.available_width() - 32.0).max(40.0);
            ui.allocate_ui_with_layout(
                egui::vec2(search_w, 32.0),
                Layout::top_down(egui::Align::Min),
                |ui| {
                    let grab = self.focus_item_search;
                    self.focus_item_search = false;
                    widgets::search_field(ui, &mut self.item_filter, "Search for item...", grab);
                },
            );
            let filter_button =
                widgets::icon_button(ui, Icon::Sliders, "Filter the list", false, 30.0);
            egui::Popup::menu(&filter_button)
                .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
                .show(|ui| {
                    ui.set_min_width(160.0);
                    ui.checkbox(&mut kind_tables, "Tables");
                    ui.checkbox(&mut kind_views, "Views");
                    ui.checkbox(&mut kind_functions, "Functions");
                });
        });
        self.kind_tables = kind_tables;
        self.kind_views = kind_views;
        self.kind_functions = kind_functions;
        ui.add_space(6.0);

        let Some(connection_id) = self.focus_id() else {
            ui.label(widgets::faint("Connect to browse tables.", pal));
            return;
        };
        let needs_reconnect = match self.live.get(&connection_id).map(|live| &live.state) {
            None => {
                ui.label(widgets::faint("Connect to browse tables.", pal));
                true
            }
            Some(LiveState::Connecting) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Connecting…");
                });
                return;
            }
            Some(LiveState::Failed(message)) => {
                widgets::error_banner(ui, message);
                true
            }
            Some(LiveState::Connected) => false,
        };
        if needs_reconnect && ui.button("Reconnect").clicked() {
            self.connect_id(connection_id);
            return;
        }
        if needs_reconnect {
            return;
        }

        let snapshot = self
            .live
            .get(&connection_id)
            .map(|live| live.schemas.clone())
            .unwrap_or_default();
        let filter = self.item_filter.trim().to_ascii_lowercase();
        let prefix_schema = snapshot.len() > 1;
        let mut load = Vec::new();
        let mut tables = Vec::new();
        let mut views = Vec::new();
        for schema in &snapshot {
            match &schema.relations {
                None => {
                    if !schema.loading {
                        load.push(schema.name.clone());
                    }
                }
                Some(relations) => {
                    for relation in relations {
                        if self
                            .schema_focus
                            .as_ref()
                            .is_some_and(|focus| focus != &schema.name)
                        {
                            continue;
                        }
                        if !filter.is_empty()
                            && !relation.name.to_ascii_lowercase().contains(&filter)
                            && !schema.name.to_ascii_lowercase().contains(&filter)
                        {
                            continue;
                        }
                        let label = if prefix_schema && !schema.name.eq_ignore_ascii_case("main") {
                            format!("{}.{}", schema.name, relation.name)
                        } else {
                            relation.name.clone()
                        };
                        let row = (schema.name.clone(), relation.name.clone(), label);
                        if relation.kind == RelationKind::View {
                            views.push(row);
                        } else {
                            tables.push(row);
                        }
                    }
                }
            }
        }
        let active = self.tabs.get(self.active_tab).and_then(|tab| {
            if tab.kind == TabKind::Table && tab.connection_id == Some(connection_id) {
                Some((tab.schema.clone(), tab.table.clone()))
            } else {
                None
            }
        });
        let mut tables_open = self.show_tables;
        let mut views_open = self.show_views;
        let mut functions_open = self.show_functions;
        let mut open_relation = None;

        egui::ScrollArea::vertical()
            .id_salt(("items", connection_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                if self.kind_functions {
                    functions_open = widgets::section_header(
                        ui,
                        ui.scope_id().with("functions"),
                        "Functions",
                        Icon::Function,
                        functions_open,
                    );
                    if functions_open {
                        ui.add_space(2.0);
                    }
                }
                if self.kind_tables {
                    tables_open = widgets::section_header(
                        ui,
                        ui.scope_id().with("tables"),
                        "Tables",
                        Icon::Table,
                        tables_open,
                    );
                    if tables_open {
                        if tables.is_empty() && load.is_empty() {
                            ui.label(widgets::faint("No tables", pal));
                        }
                        for (schema, name, label) in &tables {
                            let on = active
                                .as_ref()
                                .is_some_and(|(s, t)| s == schema && t == name);
                            if relation_row(ui, Icon::Table, label, on).clicked() {
                                open_relation = Some((schema.clone(), name.clone()));
                            }
                        }
                        if !load.is_empty() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(widgets::faint("Loading…", pal));
                            });
                        }
                    }
                }
                if self.kind_views {
                    views_open = widgets::section_header(
                        ui,
                        ui.scope_id().with("views"),
                        "Views",
                        Icon::View,
                        views_open,
                    );
                    if views_open {
                        if views.is_empty() {
                            ui.label(widgets::faint("No views", pal));
                        }
                        for (schema, name, label) in &views {
                            let on = active
                                .as_ref()
                                .is_some_and(|(s, t)| s == schema && t == name);
                            if relation_row(ui, Icon::View, label, on).clicked() {
                                open_relation = Some((schema.clone(), name.clone()));
                            }
                        }
                    }
                }
                for schema in &snapshot {
                    if let Some(error) = &schema.error {
                        widgets::error_banner(ui, error);
                    }
                }
            });

        self.show_tables = tables_open;
        self.show_views = views_open;
        self.show_functions = functions_open;
        for schema in load {
            self.load_schema(connection_id, &schema);
        }
        if let Some((schema, table)) = open_relation {
            self.open_table(connection_id, &schema, &table);
        }
    }

    fn queries_tab(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let mut create = false;
        if ui
            .add(egui::Button::new(
                egui::RichText::new("New query").size(12.5),
            ))
            .clicked()
        {
            create = true;
        }
        ui.add_space(6.0);
        let mut focus = None;
        let mut close = None;
        egui::ScrollArea::vertical()
            .id_salt("query-tabs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let queries: Vec<_> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, tab)| tab.kind == TabKind::Query)
                    .map(|(index, tab)| (index, tab.title.clone(), tab.loading))
                    .collect();
                if queries.is_empty() {
                    ui.label(widgets::faint("No query tabs yet.", pal));
                }
                for (index, title, loading) in queries {
                    let label = if loading {
                        format!("{title} …")
                    } else {
                        title
                    };
                    let selected = index == self.active_tab;
                    ui.horizontal(|ui| {
                        if ui.selectable_label(selected, label).clicked() {
                            focus = Some(index);
                        }
                        if widgets::icon_button(ui, Icon::Close, "Close query", false, 18.0)
                            .clicked()
                        {
                            close = Some(index);
                        }
                    });
                }
            });
        if create {
            self.new_query();
        }
        if let Some(index) = focus {
            self.active_tab = index;
            if let Some(id) = self.tabs[index].connection_id {
                self.selected = Some(id);
            }
        }
        if let Some(index) = close {
            self.close_tab(index);
        }
    }

    fn history_tab(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let entries: Vec<(String, String)> = self
            .console
            .iter()
            .rev()
            .map(|entry| (entry.at.clone(), entry.sql.clone()))
            .collect();
        let mut open_sql = None;
        egui::ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if entries.is_empty() {
                    ui.label(widgets::faint("Statements you run are listed here.", pal));
                }
                for (at, sql) in &entries {
                    let first = sql.lines().next().unwrap_or(sql);
                    let response = ui.selectable_label(false, format!("{at}  {first}"));
                    if response.clicked() {
                        open_sql = Some(sql.clone());
                    }
                }
            });
        if let Some(sql) = open_sql {
            if let Some(id) = self.focus_id().filter(|id| self.is_connected(*id)) {
                self.open_query(id, "History", &sql);
            } else {
                self.status = "Connect before opening a statement from history".into();
            }
        }
    }

    fn statement_log(&mut self, ui: &mut egui::Ui, index: usize) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let full = ui.max_rect();
        ui.painter()
            .rect_filled(full, CornerRadius::ZERO, pal.canvas);
        ui.painter()
            .hline(full.x_range(), full.top(), Stroke::new(1.0, pal.separator));
        let footer_h = 30.0;
        let body = Rect::from_min_max(full.min, egui::pos2(full.max.x, full.max.y - footer_h));
        let footer = Rect::from_min_max(egui::pos2(full.min.x, body.max.y), full.max);
        ui.painter().hline(
            footer.x_range(),
            footer.top(),
            Stroke::new(1.0, pal.separator),
        );

        let entries: Vec<(String, String, bool)> = self
            .tabs
            .get(index)
            .map(|tab| {
                tab.log
                    .iter()
                    .map(|entry| (entry.at.clone(), entry.sql.clone(), entry.failed))
                    .collect()
            })
            .unwrap_or_default();
        let highlight = self.highlight_sql;
        let dark = ui.visuals().dark_mode;
        let tab_id = self.tabs.get(index).map(|tab| tab.id).unwrap_or(0);
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(body.shrink2(egui::vec2(10.0, 6.0)))
                .layout(Layout::top_down(egui::Align::Min)),
        );
        ScrollArea::vertical()
            .id_salt(("query-log", tab_id))
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(&mut body_ui, |ui| {
                if entries.is_empty() {
                    let hint = match self.tabs.get(index).map(|tab| tab.kind) {
                        Some(TabKind::Table) => "SQL that loaded this table shows up here.",
                        _ => "Statements from this query show up here.",
                    };
                    ui.label(widgets::faint(hint, pal));
                }
                for (at, sql, failed) in &entries {
                    ui.label(
                        egui::RichText::new(format!("-- {at}"))
                            .font(theme::mono(11.0))
                            .color(if *failed { pal.danger } else { pal.text_faint }),
                    );
                    if highlight {
                        let mut job = highlight::job(sql, dark);
                        job.wrap.max_width = ui.available_width();
                        ui.label(job);
                    } else {
                        ui.label(
                            egui::RichText::new(sql)
                                .font(theme::mono(12.0))
                                .color(pal.text),
                        );
                    }
                    ui.add_space(8.0);
                }
            });

        let mut clear = false;
        let mut highlight_sql = self.highlight_sql;
        let mut footer_ui =
            ui.new_child(UiBuilder::new().max_rect(footer.shrink2(egui::vec2(8.0, 1.0))));
        footer_ui.horizontal(|ui| {
            if widgets::icon_button(ui, Icon::Trash, "Clear log", false, 24.0).clicked() {
                clear = true;
            }
            ui.checkbox(&mut highlight_sql, "Enable syntax highlighting");
        });
        if clear {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.log.clear();
            }
        }
        self.highlight_sql = highlight_sql;
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        widgets::search_field(ui, &mut self.field_filter, "Search for field…", false);
        ui.add_space(8.0);
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, pal.separator));
        ui.add_space(8.0);

        let filter = self.field_filter.trim().to_ascii_lowercase();
        let table_meta = self.tabs.get(self.active_tab).and_then(|tab| {
            if tab.kind == TabKind::Table {
                Some((tab.meta.clone(), tab.row_total))
            } else {
                None
            }
        });
        let fields = self.active_row();
        let Some(fields) = fields else {
            if let Some((meta, row_total)) = table_meta {
                paint_table_meta(ui, &meta, row_total, pal);
            } else {
                let area = ui.available_rect_before_wrap();
                ui.painter().text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    "No row selected",
                    theme::ui(13.0),
                    pal.text_faint,
                );
            }
            let edge = ui.max_rect();
            ui.painter()
                .vline(edge.left(), edge.y_range(), Stroke::new(1.0, pal.separator));
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt("inspector-fields")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut shown = 0;
                for (name, value) in &fields {
                    if !filter.is_empty() && !name.to_ascii_lowercase().contains(&filter) {
                        continue;
                    }
                    shown += 1;
                    ui.label(egui::RichText::new(name).color(pal.text_faint).size(11.0));
                    match value {
                        CellValue::Null => {
                            ui.label(
                                egui::RichText::new("NULL")
                                    .font(theme::mono(13.0))
                                    .italics()
                                    .color(pal.text_faint),
                            );
                        }
                        CellValue::Text(text) => {
                            ui.label(
                                egui::RichText::new(text)
                                    .font(theme::mono(13.0))
                                    .color(pal.text),
                            );
                        }
                    }
                    ui.add_space(8.0);
                }
                if shown == 0 {
                    ui.label(widgets::faint("No matching fields.", pal));
                }
            });
        let edge = ui.max_rect();
        ui.painter()
            .vline(edge.left(), edge.y_range(), Stroke::new(1.0, pal.separator));
    }

    fn main_area(&mut self, ui: &mut egui::Ui) {
        self.tab_strip(ui);
        if self.tabs.is_empty() {
            self.empty_state(ui);
            return;
        }
        self.active_tab = self.active_tab.min(self.tabs.len() - 1);
        let index = self.active_tab;
        match self.tabs[index].kind {
            TabKind::Query => self.query_view(ui, index),
            TabKind::Table => self.table_view(ui, index),
        }
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        if self.tabs.is_empty() {
            return;
        }
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 34.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.chrome);
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            Stroke::new(1.0, pal.separator),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(egui::vec2(6.0, 3.0))));
        let mut close = None;
        ScrollArea::horizontal()
            .id_salt("tab-strip")
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for index in 0..self.tabs.len() {
                        let selected = index == self.active_tab;
                        let title = if self.tabs[index].loading {
                            format!("{} …", self.tabs[index].title)
                        } else {
                            self.tabs[index].title.clone()
                        };
                        if tab_chip(ui, &title, selected).clicked() {
                            self.active_tab = index;
                        }
                        if widgets::icon_button(ui, Icon::Close, "Close tab", false, 18.0).clicked()
                        {
                            close = Some(index);
                        }
                    }
                });
            });
        if let Some(index) = close {
            self.close_tab(index);
        }
    }

    fn empty_state(&self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let rect = ui.available_rect_before_wrap();
        widgets::empty_mark(ui.painter(), rect.center() + egui::vec2(0.0, -28.0), pal);
        ui.painter().text(
            rect.center() + egui::vec2(0.0, 62.0),
            Align2::CENTER_CENTER,
            "Open a table or write a query",
            theme::semi(16.0),
            pal.text,
        );
        ui.painter().text(
            rect.center() + egui::vec2(0.0, 86.0),
            Align2::CENTER_CENTER,
            "Tables open a grid. SQL Query opens the editor.",
            theme::ui(12.5),
            pal.text_muted,
        );
    }

    fn query_view(&mut self, ui: &mut egui::Ui, index: usize) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let avail = ui.available_rect_before_wrap();
        let strip_h = 36.0;
        let split_h = 5.0;
        let ratio = self.editor_ratio;
        let editor_h =
            (avail.height() * ratio).clamp(160.0, (avail.height() - strip_h - 140.0).max(160.0));
        let editor_rect = Rect::from_min_size(avail.min, egui::vec2(avail.width(), editor_h));
        let splitter = Rect::from_min_size(
            egui::pos2(avail.min.x, editor_rect.max.y),
            egui::vec2(avail.width(), split_h),
        );
        let strip = Rect::from_min_size(
            egui::pos2(avail.min.x, splitter.max.y),
            egui::vec2(avail.width(), strip_h),
        );
        let lower = Rect::from_min_max(egui::pos2(avail.min.x, strip.max.y), avail.max);

        let tab_id = self.tabs[index].id;
        let highlight = self.highlight_sql;
        {
            let mut child = ui.new_child(UiBuilder::new().max_rect(editor_rect));
            self.sql_editor(&mut child, index, highlight);
        }

        let split_response = ui.interact(
            splitter,
            ui.scope_id().with(("split", tab_id)),
            Sense::drag(),
        );
        if split_response.hovered() || split_response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        if split_response.dragged() && avail.height() > 1.0 {
            self.editor_ratio =
                ((editor_h + split_response.drag_delta().y) / avail.height()).clamp(0.22, 0.72);
        }

        {
            let mut child = ui.new_child(UiBuilder::new().max_rect(strip));
            self.query_strip(&mut child, index);
        }

        let has_rows = self.tabs[index]
            .result
            .as_ref()
            .is_some_and(|set| !set.columns.is_empty());
        let error = self.tabs[index].error.clone();
        let loading = self.tabs[index].loading;
        let selected = self.selected_rows.get(&tab_id).copied();

        let show_results = self.show_results && has_rows;
        let show_log = self.show_log;
        if show_results {
            let log_h = if show_log {
                (lower.height() * 0.34).clamp(108.0, 220.0)
            } else {
                0.0
            };
            let grid_rect =
                Rect::from_min_max(lower.min, egui::pos2(lower.max.x, lower.max.y - log_h));
            let log_rect = Rect::from_min_max(egui::pos2(lower.min.x, grid_rect.max.y), lower.max);
            let banner_h = if error.is_some() { 36.0 } else { 0.0 };
            if let Some(error) = &error {
                let mut banner = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
                    grid_rect.min,
                    egui::vec2(grid_rect.width(), banner_h),
                )));
                widgets::error_banner(&mut banner, error);
            }
            let grid_body = Rect::from_min_max(
                egui::pos2(grid_rect.min.x, grid_rect.min.y + banner_h),
                grid_rect.max,
            );
            let mut new_sel = selected;
            if let Some(result) = self.tabs[index].result.as_ref() {
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(grid_body)
                        .layout(Layout::top_down(egui::Align::Min)),
                );
                child.set_clip_rect(grid_body);
                new_sel = grid::data_grid(&mut child, tab_id, result, selected, None).selected;
            }
            if new_sel != selected {
                if let Some(row) = new_sel {
                    self.selected_rows.insert(tab_id, row);
                }
            }
            if show_log {
                let mut log = ui.new_child(UiBuilder::new().max_rect(log_rect));
                self.statement_log(&mut log, index);
            }
        } else {
            let banner_h = if error.is_some() || loading {
                36.0
            } else {
                0.0
            };
            if banner_h > 0.0 {
                let mut banner = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
                    lower.min,
                    egui::vec2(lower.width(), banner_h),
                )));
                if let Some(error) = &error {
                    widgets::error_banner(&mut banner, error);
                } else if loading {
                    banner.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.spinner();
                        ui.label("Running…");
                    });
                }
            }
            if show_log {
                let log_rect =
                    Rect::from_min_max(egui::pos2(lower.min.x, lower.min.y + banner_h), lower.max);
                let mut log = ui.new_child(UiBuilder::new().max_rect(log_rect));
                self.statement_log(&mut log, index);
            }
        }
        let _ = pal;
    }

    fn query_strip(&mut self, ui: &mut egui::Ui, index: usize) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.chrome);
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            Stroke::new(1.0, pal.separator),
        );

        let (line, column, location) =
            super::cursor_status(&self.tabs[index].sql, self.tabs[index].cursor);
        let status = format!("line {line}, column {column}, location {location}");
        let mut run = false;
        let mut beautify = false;
        let mut limit = self.tabs[index].row_limit;
        let tab_id = self.tabs[index].id;

        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))));
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
            icons::paint(ui.painter(), icon_rect, Icon::Query, pal.text_faint);
            ui.label(egui::RichText::new(status).color(pal.text_muted).size(12.0));
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if strip_button(ui, "Run Current", true).clicked() {
                    run = true;
                }
                if strip_button(ui, "Beautify", false).clicked() {
                    beautify = true;
                }
                let label = match limit {
                    None => "No limit".to_string(),
                    Some(rows) => format!("{rows} rows"),
                };
                egui::ComboBox::from_id_salt(("query-limit", tab_id))
                    .selected_text(label)
                    .width(108.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut limit, None, "No limit");
                        for rows in [100u64, 500, 1_000, 5_000] {
                            ui.selectable_value(&mut limit, Some(rows), format!("{rows} rows"));
                        }
                    });
            });
        });

        if limit != self.tabs[index].row_limit {
            self.tabs[index].row_limit = limit;
        }
        if beautify {
            let pretty = super::beautify_sql(&self.tabs[index].sql);
            self.tabs[index].sql = pretty;
        }
        if run {
            self.run_query(index);
        }
    }

    fn sql_editor(&mut self, ui: &mut egui::Ui, index: usize, highlight: bool) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let tab_id = self.tabs[index].id;
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.canvas);
        let gutter_w = 46.0;
        let gutter_rect =
            Rect::from_min_max(rect.min, egui::pos2(rect.min.x + gutter_w, rect.max.y));
        let edit_rect = Rect::from_min_max(egui::pos2(rect.min.x + gutter_w, rect.min.y), rect.max);
        ui.painter()
            .rect_filled(gutter_rect, CornerRadius::ZERO, pal.sidebar);
        ui.painter().vline(
            gutter_rect.right(),
            gutter_rect.y_range(),
            Stroke::new(1.0, pal.separator),
        );

        let font = theme::mono(13.0);
        let row_h = ui.ctx().fonts_mut(|fonts| fonts.row_height(&font));
        let line_count = self.tabs[index].sql.split('\n').count().max(1);
        let content_h = row_h * line_count as f32 + 12.0;
        let scroll_id = ui.scope_id().with(("sql-y", tab_id));
        let scroll_y = ui
            .data(|data| data.get_temp::<f32>(scroll_id))
            .unwrap_or(0.0);

        let mut gutter_ui = ui.new_child(UiBuilder::new().max_rect(gutter_rect));
        ScrollArea::vertical()
            .id_salt(("gutter", tab_id))
            .scroll_source(ScrollSource::NONE)
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .vertical_scroll_offset(scroll_y)
            .auto_shrink([false, false])
            .show(&mut gutter_ui, |ui| {
                let (area, _) =
                    ui.allocate_exact_size(egui::vec2(gutter_w - 8.0, content_h), Sense::hover());
                for line in 0..line_count {
                    ui.painter().text(
                        egui::pos2(area.right() - 4.0, area.top() + 4.0 + row_h * line as f32),
                        Align2::RIGHT_TOP,
                        format!("{}", line + 1),
                        font.clone(),
                        pal.text_faint,
                    );
                }
            });

        let color = pal.text;
        let dark = ui.visuals().dark_mode;
        let mut edit_ui = ui.new_child(UiBuilder::new().max_rect(edit_rect));
        let output = ScrollArea::both()
            .id_salt(("sql-scroll", tab_id))
            .auto_shrink([false, false])
            .show(&mut edit_ui, |ui| {
                let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
                    if highlight {
                        highlight::layout(ui, text.as_str())
                    } else {
                        let job = egui::text::LayoutJob::simple(
                            text.as_str().to_owned(),
                            theme::mono(13.0),
                            color,
                            f32::INFINITY,
                        );
                        ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
                    }
                };
                let edited = egui::TextEdit::multiline(&mut self.tabs[index].sql)
                    .id_salt(("sql", tab_id))
                    .code_editor()
                    .frame(
                        Frame::new()
                            .inner_margin(Margin::symmetric(8, 4))
                            .fill(Color32::TRANSPARENT),
                    )
                    .desired_rows(line_count.max(12))
                    .desired_width(ui.available_width().max(520.0))
                    .layouter(&mut layouter)
                    .show(ui);
                if let Some(range) = edited.cursor_range {
                    self.tabs[index].cursor = range.primary.index.into();
                }
            });
        ui.data_mut(|data| data.insert_temp(scroll_id, output.state.clamped_offset().y));
        let _ = dark;
    }

    fn table_view(&mut self, ui: &mut egui::Ui, index: usize) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let avail = ui.available_rect_before_wrap();
        let tab_id = self.tabs[index].id;
        let limit = self.tabs[index].limit.max(1);
        let offset = self.tabs[index].offset;
        let row_total = self.tabs[index].row_total;
        let row_count = self.tabs[index]
            .result
            .as_ref()
            .map(|set| set.rows.len())
            .unwrap_or(0);
        let error = self.tabs[index].error.clone();
        let loading = self.tabs[index].loading;
        let selected = self.selected_rows.get(&tab_id).copied();
        let mode = self.tabs[index].mode;
        let mut filters_open = self.tabs[index].filters_open;
        let mut columns_open = self.tabs[index].columns_open;
        let mut limit_open = self.tabs[index].limit_open;
        let mut limit_draft = self.tabs[index].limit_draft.clone();
        let mut offset_draft = self.tabs[index].offset_draft.clone();
        let mut filters = self.tabs[index].filters.clone();
        let mut column_draft = self.tabs[index].column_draft.clone();
        let known = self.tabs[index].known_columns.clone();
        let sort_desc = self.tabs[index].sort_desc;
        let sort_name = self.tabs[index].sort_column.clone();
        let result = self.tabs[index].result.clone();

        if filters_open && filters.is_empty() {
            let column = known.first().cloned().unwrap_or_default();
            filters.push(RowFilter::new(column));
        }

        let footer_h = 40.0;
        let mode_h = 40.0;
        let filters_h = if filters_open {
            (58.0 + filters.len().max(1) as f32 * 34.0).clamp(100.0, 210.0)
        } else {
            0.0
        };
        let columns_h = if columns_open {
            (68.0 + known.len().max(1) as f32 * 24.0).clamp(112.0, 230.0)
        } else {
            0.0
        };
        let banner_h = if error.is_some() { 40.0 } else { 0.0 };
        let mut log_h = if self.show_log {
            (avail.height() * 0.30).clamp(132.0, 250.0)
        } else {
            0.0
        };
        let chrome = banner_h + columns_h + filters_h + footer_h + mode_h + 72.0;
        if self.show_log && chrome + log_h > avail.height() {
            log_h = (avail.height() - chrome).max(88.0);
        }

        let log_top = avail.max.y - log_h;
        let mode_top = log_top - mode_h;
        let footer_top = mode_top - footer_h;
        let filters_top = footer_top - filters_h;
        let columns_top = filters_top - columns_h;
        let grid_rect = Rect::from_min_max(
            egui::pos2(avail.min.x, avail.min.y + banner_h),
            egui::pos2(avail.max.x, columns_top),
        );
        let columns_rect = Rect::from_min_max(
            egui::pos2(avail.min.x, columns_top),
            egui::pos2(avail.max.x, filters_top),
        );
        let filters_rect = Rect::from_min_max(
            egui::pos2(avail.min.x, filters_top),
            egui::pos2(avail.max.x, footer_top),
        );
        let footer = Rect::from_min_max(
            egui::pos2(avail.min.x, footer_top),
            egui::pos2(avail.max.x, mode_top),
        );
        let mode_rect = Rect::from_min_max(
            egui::pos2(avail.min.x, mode_top),
            egui::pos2(avail.max.x, log_top),
        );
        let log_rect = Rect::from_min_max(egui::pos2(avail.min.x, log_top), avail.max);

        if let Some(error) = &error {
            let mut banner = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
                avail.min,
                egui::vec2(avail.width(), banner_h),
            )));
            widgets::error_banner(&mut banner, error);
        }

        let sort = if mode == TableMode::Data {
            sort_name.as_deref().map(|name| (name, sort_desc))
        } else {
            None
        };
        let mut new_sel = selected;
        let mut header_clicked = None;
        if let Some(result) = result.as_ref() {
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(grid_rect)
                    .layout(Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(grid_rect);
            let output = grid::data_grid(&mut child, tab_id, result, selected, sort);
            new_sel = output.selected;
            header_clicked = output.header_clicked;
        } else if loading {
            let mut child = ui.new_child(UiBuilder::new().max_rect(grid_rect));
            child.horizontal(|ui| {
                ui.add_space(12.0);
                ui.spinner();
                ui.label("Loading rows…");
            });
        }

        let mut clear_columns = false;
        let mut apply_columns = false;
        if columns_open {
            let mut panel =
                ui.new_child(UiBuilder::new().max_rect(columns_rect.shrink2(egui::vec2(8.0, 4.0))));
            panel.painter().hline(
                columns_rect.x_range(),
                columns_rect.top(),
                Stroke::new(1.0, pal.separator),
            );
            panel.label(egui::RichText::new("Columns").color(pal.text).size(12.5));
            if known.is_empty() {
                panel.label(widgets::faint(
                    "Column names show up after the table loads.",
                    pal,
                ));
            }
            ScrollArea::vertical()
                .id_salt(("columns-panel", tab_id))
                .max_height((columns_h - 64.0).max(36.0))
                .auto_shrink([false, false])
                .show(&mut panel, |ui| {
                    for name in &known {
                        let mut visible = !column_draft.iter().any(|hidden| hidden == name);
                        if ui.checkbox(&mut visible, name).changed() {
                            if visible {
                                column_draft.retain(|hidden| hidden != name);
                            } else if !column_draft.iter().any(|hidden| hidden == name) {
                                column_draft.push(name.clone());
                            }
                        }
                    }
                });
            panel.horizontal(|ui| {
                if footer_button(ui, "Clear", false).clicked() {
                    clear_columns = true;
                }
                if footer_button(ui, "Apply", true).clicked() {
                    apply_columns = true;
                }
            });
        }

        let mut apply_filters = false;
        let mut clear_filters = false;
        let mut add_filter = None;
        let mut remove_filter = None;
        if filters_open {
            let mut panel =
                ui.new_child(UiBuilder::new().max_rect(filters_rect.shrink2(egui::vec2(8.0, 4.0))));
            panel.painter().hline(
                filters_rect.x_range(),
                filters_rect.top(),
                Stroke::new(1.0, pal.separator),
            );
            ScrollArea::vertical()
                .id_salt(("filters-panel", tab_id))
                .max_height((filters_h - 44.0).max(40.0))
                .auto_shrink([false, false])
                .show(&mut panel, |ui| {
                    let names = if known.is_empty() {
                        filters
                            .iter()
                            .map(|filter| filter.column.clone())
                            .filter(|name| !name.is_empty())
                            .collect::<Vec<_>>()
                    } else {
                        known.clone()
                    };
                    for (row_index, filter) in filters.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut filter.on, "");
                            let column_label = if filter.column.is_empty() {
                                "Column".to_string()
                            } else {
                                filter.column.clone()
                            };
                            egui::ComboBox::from_id_salt(("filter-col", tab_id, row_index))
                                .selected_text(column_label)
                                .width(140.0)
                                .show_ui(ui, |ui| {
                                    for name in &names {
                                        ui.selectable_value(&mut filter.column, name.clone(), name);
                                    }
                                });
                            egui::ComboBox::from_id_salt(("filter-op", tab_id, row_index))
                                .selected_text(filter.op.label())
                                .width(110.0)
                                .show_ui(ui, |ui| {
                                    for op in FilterOp::ALL {
                                        ui.selectable_value(&mut filter.op, op, op.label());
                                    }
                                });
                            if filter.op.needs_value() {
                                ui.add(
                                    egui::TextEdit::singleline(&mut filter.value)
                                        .desired_width(160.0)
                                        .hint_text("Value"),
                                );
                            }
                            if small_mark(ui, "+").clicked() {
                                add_filter = Some(row_index);
                            }
                            if small_mark(ui, "−").clicked() {
                                remove_filter = Some(row_index);
                            }
                        });
                    }
                });
            panel.horizontal(|ui| {
                if footer_button(ui, "Apply", true).clicked() {
                    apply_filters = true;
                }
                if footer_button(ui, "Clear", false).clicked() {
                    clear_filters = true;
                }
            });
        }

        let can_prev = offset > 0;
        let can_next = match row_total {
            Some(total) => offset + (row_count as u64) < total,
            None => row_count as u64 >= limit,
        };
        let mut go = false;
        let mut page_delta = 0i64;
        let mut filters_clicked = false;
        let mut columns_clicked = false;
        {
            ui.painter()
                .rect_filled(footer, CornerRadius::ZERO, pal.chrome);
            ui.painter().hline(
                footer.x_range(),
                footer.top(),
                Stroke::new(1.0, pal.separator),
            );
            let mut footer_ui =
                ui.new_child(UiBuilder::new().max_rect(footer.shrink2(egui::vec2(8.0, 6.0))));
            footer_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if footer_button(ui, "Filters", filters_open).clicked() {
                    filters_clicked = true;
                }
                if footer_button(ui, "Columns", columns_open).clicked() {
                    columns_clicked = true;
                }
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let start = if row_count == 0 { 0 } else { offset + 1 };
                    let end = offset + row_count as u64;
                    let count = match row_total {
                        Some(total) => format!("{start}–{end} of {total} rows"),
                        None => format!("{start}–{end} rows"),
                    };
                    ui.label(egui::RichText::new(count).color(pal.text_muted).size(12.0));
                    let hits = pager_control(ui, can_prev, can_next, limit_open);
                    if hits.prev.clicked() && can_prev {
                        page_delta = -1;
                    }
                    if hits.next.clicked() && can_next {
                        page_delta = 1;
                    }
                    if hits.gear.clicked() {
                        limit_open = !limit_open;
                        if limit_open {
                            limit_draft = limit.to_string();
                            offset_draft = if offset == 0 {
                                String::new()
                            } else {
                                offset.to_string()
                            };
                        }
                    }
                    if limit_open {
                        egui::Popup::from_response(&hits.gear)
                            .open_bool(&mut limit_open)
                            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
                            .align(egui::RectAlign::TOP_END)
                            .gap(8.0)
                            .width(236.0)
                            .show(|ui| {
                                ui.set_min_width(220.0);
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [64.0, 24.0],
                                        egui::Label::new(
                                            egui::RichText::new("Limit").color(pal.text),
                                        ),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut limit_draft)
                                            .desired_width(128.0)
                                            .font(theme::mono(13.0)),
                                    );
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [64.0, 24.0],
                                        egui::Label::new(
                                            egui::RichText::new("Offset").color(pal.text),
                                        ),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut offset_draft)
                                            .hint_text("Offset")
                                            .desired_width(128.0)
                                            .font(theme::mono(13.0)),
                                    );
                                });
                                ui.add_space(8.0);
                                if ui
                                    .add_sized([220.0, 28.0], egui::Button::new("Go"))
                                    .clicked()
                                {
                                    go = true;
                                }
                            });
                    }
                });
            });
        }

        let mut mode_pick = None;
        let mut add_clicked = false;
        {
            ui.painter()
                .rect_filled(mode_rect, CornerRadius::ZERO, pal.chrome);
            ui.painter().hline(
                mode_rect.x_range(),
                mode_rect.top(),
                Stroke::new(1.0, pal.separator),
            );
            let mut mode_ui =
                ui.new_child(UiBuilder::new().max_rect(mode_rect.shrink2(egui::vec2(8.0, 6.0))));
            mode_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                mode_pick = mode_control(ui, mode);
                let add_label = match mode {
                    TableMode::Data => "Row",
                    TableMode::Structure => "Column",
                    TableMode::Index => "Index",
                };
                if plus_button(ui, add_label).clicked() {
                    add_clicked = true;
                }
            });
        }

        if log_h > 0.0 {
            let mut log = ui.new_child(UiBuilder::new().max_rect(log_rect));
            self.statement_log(&mut log, index);
        }

        if filters_clicked {
            filters_open = !filters_open;
        }
        if columns_clicked {
            columns_open = !columns_open;
            if columns_open {
                column_draft = self.tabs[index].hidden_columns.clone();
            }
        }
        if clear_columns {
            column_draft.clear();
        }
        if let Some(row_index) = add_filter {
            let column = filters
                .get(row_index)
                .map(|filter| filter.column.clone())
                .unwrap_or_default();
            filters.insert(row_index + 1, RowFilter::new(column));
        }
        if let Some(row_index) = remove_filter {
            if row_index < filters.len() {
                filters.remove(row_index);
            }
        }
        if filters_open && filters.is_empty() {
            let column = known.first().cloned().unwrap_or_default();
            filters.push(RowFilter::new(column));
        }

        let mut reload = false;
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.filters = filters.clone();
            tab.filters_open = filters_open;
            tab.columns_open = columns_open;
            tab.column_draft = column_draft.clone();
            tab.limit_open = limit_open;
            tab.limit_draft = limit_draft.clone();
            tab.offset_draft = offset_draft.clone();
            if let Some(next_mode) = mode_pick {
                if next_mode != tab.mode {
                    tab.mode = next_mode;
                    reload = true;
                }
            }
            if apply_filters {
                tab.applied_filters = filters
                    .into_iter()
                    .filter(|filter| filter.on && !filter.column.trim().is_empty())
                    .collect();
                tab.offset = 0;
                reload = true;
            }
            if clear_filters {
                tab.filters.clear();
                tab.applied_filters.clear();
                tab.offset = 0;
                reload = true;
            }
            if apply_columns {
                if tab
                    .sort_column
                    .as_ref()
                    .is_some_and(|column| column_draft.iter().any(|hidden| hidden == column))
                {
                    tab.sort_column = None;
                }
                tab.hidden_columns = column_draft;
                tab.columns_open = false;
                tab.offset = 0;
                reload = true;
            }
        }
        if new_sel != selected {
            if let Some(row) = new_sel {
                self.selected_rows.insert(tab_id, row);
            }
        }
        if mode == TableMode::Data {
            if let Some(column) = header_clicked {
                self.cycle_sort(index, &column);
                reload = true;
            }
        }
        if page_delta < 0 {
            let step = self.tabs[index].limit.max(1);
            self.tabs[index].offset = self.tabs[index].offset.saturating_sub(step);
            reload = true;
        } else if page_delta > 0 {
            let step = self.tabs[index].limit.max(1);
            self.tabs[index].offset = self.tabs[index].offset.saturating_add(step);
            reload = true;
        }
        if go {
            match parse_page(&limit_draft, &offset_draft) {
                Ok((next_limit, next_offset)) => {
                    self.tabs[index].limit = next_limit;
                    self.tabs[index].offset = next_offset;
                    self.tabs[index].limit_open = false;
                    self.tabs[index].limit_draft = next_limit.to_string();
                    self.tabs[index].offset_draft = if next_offset == 0 {
                        String::new()
                    } else {
                        next_offset.to_string()
                    };
                    reload = true;
                }
                Err(message) => self.push_toast(message),
            }
        }
        if add_clicked {
            self.push_toast(match mode {
                TableMode::Data => {
                    "Adding rows is not in this version yet. TODO: inline insert and commit."
                }
                TableMode::Structure => {
                    "Adding columns is not in this version yet. TODO: alter the table on commit."
                }
                TableMode::Index => {
                    "Adding indexes is not in this version yet. TODO: create the index on commit."
                }
            });
        }
        if reload {
            self.reload_table(index);
        }
    }
}

fn paint_table_meta(
    ui: &mut egui::Ui,
    meta: &super::TableMeta,
    row_total: Option<u64>,
    pal: crate::theme::Palette,
) {
    let rows = [
        (
            "data_size",
            "integer",
            meta.data_size
                .map(format_bytes)
                .unwrap_or_else(|| "—".into()),
        ),
        (
            "index_size",
            "integer",
            meta.index_size
                .map(format_bytes)
                .unwrap_or_else(|| "—".into()),
        ),
        (
            "total_size",
            "integer",
            meta.total_size
                .map(format_bytes)
                .unwrap_or_else(|| "—".into()),
        ),
        (
            "rows",
            "integer",
            row_total
                .map(|count| count.to_string())
                .unwrap_or_else(|| "—".into()),
        ),
        (
            "comment",
            "text",
            if meta.comment.is_empty() {
                "—".into()
            } else {
                meta.comment.clone()
            },
        ),
    ];
    ScrollArea::vertical()
        .id_salt("table-meta")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (name, ty, value) in rows {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(name).color(pal.text_faint).size(12.0));
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(ty).color(pal.text_faint).size(11.0));
                    });
                });
                ui.label(
                    egui::RichText::new(value)
                        .font(theme::mono(13.0))
                        .color(pal.text),
                );
                ui.add_space(8.0);
            }
        });
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if value < MB {
        format!("{} KB", (value / KB).round() as u64)
    } else if value < GB {
        let scaled = value / MB;
        if (scaled - scaled.round()).abs() < 0.05 {
            format!("{} MB", scaled.round() as u64)
        } else {
            format!("{scaled:.1} MB")
        }
    } else {
        format!("{:.1} GB", value / GB)
    }
}

fn footer_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::ui(12.5);
    let color = pal.text;
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let width = galley.size().x + 28.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::click());
    let fill = if active {
        pal.elevated
    } else if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        rect.left_center() + egui::vec2(14.0, -galley.size().y * 0.5),
        galley,
        color,
    );
    response
}

struct PagerHits {
    prev: egui::Response,
    gear: egui::Response,
    next: egui::Response,
}

fn pager_control(ui: &mut egui::Ui, can_prev: bool, can_next: bool, gear_open: bool) -> PagerHits {
    let pal = theme::palette(ui.visuals().dark_mode);
    let height = 28.0;
    let seg = 34.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(seg * 3.0, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), pal.button);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    let mut hits = Vec::new();
    for index in 0..3 {
        let piece = Rect::from_min_size(
            egui::pos2(rect.min.x + seg * index as f32, rect.min.y),
            egui::vec2(seg, height),
        );
        if index > 0 {
            ui.painter().vline(
                piece.left(),
                piece.y_range().shrink(6.0),
                Stroke::new(1.0, pal.separator),
            );
        }
        let response = ui.interact(piece, ui.scope_id().with(("pager", index)), Sense::click());
        let enabled = match index {
            0 => can_prev,
            2 => can_next,
            _ => true,
        };
        if index == 1 && (gear_open || response.hovered()) {
            ui.painter()
                .rect_filled(piece.shrink(2.0), CornerRadius::same(6), pal.hover);
        } else if response.hovered() && enabled {
            ui.painter()
                .rect_filled(piece.shrink(2.0), CornerRadius::same(6), pal.hover);
        }
        let color = if enabled { pal.text } else { pal.text_faint };
        let icon_rect = Rect::from_center_size(piece.center(), egui::vec2(16.0, 16.0));
        let icon = match index {
            0 => Icon::ChevronLeft,
            1 => Icon::Sliders,
            _ => Icon::ChevronRight,
        };
        icons::paint(ui.painter(), icon_rect, icon, color);
        hits.push(response);
    }
    PagerHits {
        prev: hits.remove(0),
        gear: hits.remove(0),
        next: hits.remove(0),
    }
}

fn mode_control(ui: &mut egui::Ui, current: TableMode) -> Option<TableMode> {
    let pal = theme::palette(ui.visuals().dark_mode);
    let modes = [TableMode::Data, TableMode::Structure, TableMode::Index];
    let labels = ["Data", "Structure", "Index"];
    let height = 28.0;
    let seg = 88.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(seg * 3.0, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), pal.input);
    let mut picked = None;
    for (index, mode) in modes.iter().enumerate() {
        let piece = Rect::from_min_size(
            egui::pos2(rect.min.x + seg * index as f32, rect.min.y),
            egui::vec2(seg, height),
        )
        .shrink(2.0);
        let response = ui.interact(
            piece,
            ui.scope_id().with(("table-mode", index)),
            Sense::click(),
        );
        if *mode == current {
            ui.painter()
                .rect_filled(piece, CornerRadius::same(6), pal.elevated);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(piece, CornerRadius::same(6), pal.hover);
        }
        let color = if *mode == current {
            pal.text
        } else {
            pal.text_muted
        };
        ui.painter().text(
            piece.center(),
            Align2::CENTER_CENTER,
            labels[index],
            theme::semi(12.0),
            color,
        );
        if response.clicked() {
            picked = Some(*mode);
        }
    }
    picked
}

fn plus_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::ui(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, pal.text);
    let width = galley.size().x + 40.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::click());
    let fill = if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_min_size(rect.min + egui::vec2(8.0, 6.0), egui::vec2(16.0, 16.0));
    icons::paint(ui.painter(), icon_rect, Icon::Plus, pal.text);
    ui.painter().galley(
        egui::pos2(rect.min.x + 28.0, rect.center().y - galley.size().y * 0.5),
        galley,
        pal.text,
    );
    response
}

fn small_mark(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal.hover);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::ui(14.0),
        pal.text_muted,
    );
    response
}

fn parse_page(limit: &str, offset: &str) -> Result<(u64, u64), String> {
    let parsed: u64 = limit
        .trim()
        .parse()
        .map_err(|_| "Limit must be a whole number.".to_string())?;
    if parsed == 0 || parsed > 100_000 {
        return Err("Limit must be between 1 and 100000.".into());
    }
    let parsed_offset = if offset.trim().is_empty() {
        0
    } else {
        offset
            .trim()
            .parse::<u64>()
            .map_err(|_| "Offset must be a whole number.".to_string())?
    };
    Ok((parsed, parsed_offset))
}

fn strip_button(ui: &mut egui::Ui, label: &str, primary: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::ui(12.5);
    let color = if primary { Color32::WHITE } else { pal.text };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let width = galley.size().x + 22.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::click());
    let fill = if primary {
        if response.hovered() {
            pal.accent.linear_multiply(0.88)
        } else {
            pal.accent
        }
    } else if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    if !primary {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, pal.separator),
            StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        rect.left_center() + egui::vec2(11.0, -galley.size().y * 0.5),
        galley,
        color,
    );
    response
}

fn status_pill(ui: &mut egui::Ui, text: &str, production: bool, pal: Palette) {
    let (fill, fg, stroke) = if production {
        (pal.production_bg, pal.production_text, pal.production)
    } else {
        (pal.input, pal.text_muted, pal.separator)
    };
    let rect = ui.max_rect();
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_PILL), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_PILL),
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(rect.shrink2(egui::vec2(10.0, 2.0)));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::ui(11.5),
        fg,
    );
}

fn pill_text(config: &ConnectionConfig, state: Option<&LiveState>, object: Option<&str>) -> String {
    let env = config.environment.label().to_ascii_uppercase();
    let engine = match config.engine {
        EngineKind::Postgres => "PostgreSQL",
        EngineKind::Mysql => "MySQL",
        EngineKind::Sqlite => "SQLite",
    };
    let place = match config.engine {
        EngineKind::Sqlite => file_name(&config.file_path),
        EngineKind::Postgres | EngineKind::Mysql => {
            let host = if config.port == 0 {
                config.host.clone()
            } else {
                format!("{}:{}", config.host, config.port)
            };
            if config.database.is_empty() {
                host
            } else {
                format!("{host} : {}", config.database)
            }
        }
    };
    let tls = match (config.engine, config.ssl_mode) {
        (EngineKind::Sqlite, _) => None,
        (_, SslMode::Require) => Some("TLS"),
        (_, SslMode::Prefer) => Some("TLS prefer"),
        (_, SslMode::Disable) => Some("no TLS"),
    };
    let mut text = format!("{env} | {engine} : {place}");
    if let Some(tls) = tls {
        text.push_str(" : ");
        text.push_str(tls);
    }
    match state {
        Some(LiveState::Connecting) => text.push_str(" : connecting"),
        Some(LiveState::Failed(_)) => text.push_str(" : failed"),
        Some(LiveState::Connected) | None => {}
    }
    if let Some(object) = object.map(str::trim).filter(|name| !name.is_empty()) {
        text.push_str(" : ");
        text.push_str(object);
    }
    text
}

fn segmented(ui: &mut egui::Ui, current: SidebarTab) -> Option<SidebarTab> {
    let pal = theme::palette(ui.visuals().dark_mode);
    let tabs = [SidebarTab::Items, SidebarTab::Queries, SidebarTab::History];
    let labels = ["Items", "Queries", "History"];
    let icons = [Icon::Table, Icon::Query, Icon::History];
    let width = ui.available_width();
    let height = 28.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), pal.input);
    let seg_w = rect.width() / tabs.len() as f32;
    let mut clicked = None;
    for (index, tab) in tabs.iter().enumerate() {
        let seg = Rect::from_min_size(
            egui::pos2(rect.min.x + seg_w * index as f32, rect.min.y),
            egui::vec2(seg_w, height),
        )
        .shrink(2.0);
        let response = ui.interact(
            seg,
            ui.scope_id().with(("sidebar-tab", index)),
            Sense::click(),
        );
        if *tab == current {
            ui.painter()
                .rect_filled(seg, CornerRadius::same(6), pal.elevated);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(seg, CornerRadius::same(6), pal.hover);
        }
        let color = if *tab == current {
            pal.text
        } else {
            pal.text_muted
        };
        icons::paint(
            ui.painter(),
            Rect::from_min_size(
                seg.min + egui::vec2(6.0, (seg.height() - 14.0) * 0.5),
                egui::vec2(14.0, 14.0),
            ),
            icons[index],
            color,
        );
        ui.painter().text(
            seg.left_center() + egui::vec2(22.0, 0.0),
            Align2::LEFT_CENTER,
            labels[index],
            theme::semi(11.5),
            color,
        );
        if response.clicked() {
            clicked = Some(*tab);
        }
    }
    clicked
}

fn tab_chip(ui: &mut egui::Ui, title: &str, selected: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::ui(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_owned(), font.clone(), pal.text);
    let width = galley.size().x + 18.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal.canvas);
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), Stroke::new(2.0, pal.accent));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal.hover);
    }
    ui.painter().galley(
        rect.left_center() + egui::vec2(8.0, -galley.size().y * 0.5),
        galley,
        pal.text,
    );
    response
}

fn relation_row(ui: &mut egui::Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), Sense::click());
    let bg = if selected {
        pal.selection
    } else if response.hovered() {
        pal.hover
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    }
    icons::paint(
        ui.painter(),
        Rect::from_min_size(rect.min + egui::vec2(18.0, 3.0), egui::vec2(16.0, 16.0)),
        icon,
        if selected { pal.accent } else { pal.text_muted },
    );
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(rect.shrink2(egui::vec2(38.0, 0.0)));
    painter.text(
        rect.left_center() + egui::vec2(38.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::ui(12.5),
        pal.text,
    );
    response
}
