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

use super::{file_name, LiveState, SidebarTab, TabKind, TableXApp};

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
        let full = ui.available_rect_before_wrap();
        let theme_now = self.store.theme();
        let mut home = false;
        let mut new_query = false;
        let mut refresh = false;
        let mut run = false;
        let mut disconnect = false;
        let mut open_import = false;
        let mut toggle_theme = false;
        let mut sidebar = self.show_sidebar;
        let mut inspector = self.show_inspector;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if widgets::icon_button(ui, Icon::Home, "Connections", false, 28.0).clicked() {
                home = true;
            }
            if widgets::icon_button(ui, Icon::Query, "New query", false, 28.0).clicked() {
                new_query = true;
            }
            if widgets::icon_button(ui, Icon::Play, "Run  ·  Ctrl/Cmd+Enter", false, 28.0).clicked()
            {
                run = true;
            }
            if widgets::icon_button(ui, Icon::Refresh, "Refresh schemas", false, 28.0).clicked() {
                refresh = true;
            }
            if widgets::icon_button(ui, Icon::Plug, "Disconnect", false, 28.0).clicked() {
                disconnect = true;
            }
            if widgets::icon_button(ui, Icon::Import, "Import", false, 28.0).clicked() {
                open_import = true;
            }
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if widgets::icon_button(ui, Icon::SidebarRight, "Toggle inspector", inspector, 28.0)
                    .clicked()
                {
                    inspector = !inspector;
                }
                if widgets::icon_button(ui, Icon::SidebarLeft, "Toggle sidebar", sidebar, 28.0)
                    .clicked()
                {
                    sidebar = !sidebar;
                }
                let theme_icon = if theme_now == tablex_core::ThemePreference::Dark {
                    Icon::Sun
                } else {
                    Icon::Moon
                };
                if widgets::icon_button(ui, theme_icon, "Switch theme", false, 28.0).clicked() {
                    toggle_theme = true;
                }
            });
        });

        if let Some(config) = self.focused_config() {
            let state = self.live.get(&config.id).map(|live| &live.state);
            let text = pill_text(&config, state);
            let pill_w = (text.chars().count() as f32 * 6.7 + 28.0)
                .clamp(220.0, (full.width() - 300.0).max(220.0));
            let rect = Rect::from_center_size(full.center(), egui::vec2(pill_w, 24.0));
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
        if home {
            self.screen = super::Screen::Welcome;
        }
        if new_query {
            self.new_query();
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
        if run {
            self.run_active();
        }
        if disconnect {
            if let Some(id) = self.focus_id() {
                self.disconnect_id(id);
            }
        }
        if open_import {
            self.open_import();
        }
        if toggle_theme {
            self.set_theme(theme_now.toggled());
        }
    }

    fn run_active(&mut self) {
        if self.tabs.is_empty() {
            self.status = "Open a table or a query first".into();
            return;
        }
        let index = self.active_tab.min(self.tabs.len() - 1);
        match self.tabs[index].kind {
            TabKind::Query => self.run_query(index),
            TabKind::Table => self.reload_table(index),
        }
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
        widgets::search_field(ui, &mut self.item_filter, "Search…");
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
                functions_open = widgets::section_header(
                    ui,
                    ui.scope_id().with("functions"),
                    "Functions",
                    Icon::Function,
                    functions_open,
                );
                if functions_open {
                    ui.add_space(2.0);
                    ui.label(widgets::faint(
                        "No functions loaded for this connection.",
                        pal,
                    ));
                    ui.add_space(6.0);
                }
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
                    ui.label(widgets::faint(
                        "Statements from this query show up here.",
                        pal,
                    ));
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
        widgets::search_field(ui, &mut self.field_filter, "Search for field…");
        ui.add_space(8.0);
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, pal.separator));
        ui.add_space(8.0);

        let filter = self.field_filter.trim().to_ascii_lowercase();
        let fields = self.active_row();
        let Some(fields) = fields else {
            let area = ui.available_rect_before_wrap();
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                "No row selected",
                theme::ui(13.0),
                pal.text_faint,
            );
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

        if has_rows {
            let log_h = (lower.height() * 0.34).clamp(108.0, 220.0);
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
                new_sel = grid::data_grid(&mut child, tab_id, result, selected);
            }
            if new_sel != selected {
                if let Some(row) = new_sel {
                    self.selected_rows.insert(tab_id, row);
                }
            }
            let mut log = ui.new_child(UiBuilder::new().max_rect(log_rect));
            self.statement_log(&mut log, index);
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
            let log_rect =
                Rect::from_min_max(egui::pos2(lower.min.x, lower.min.y + banner_h), lower.max);
            let mut log = ui.new_child(UiBuilder::new().max_rect(log_rect));
            self.statement_log(&mut log, index);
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
        let footer_h = 36.0;
        let tab_id = self.tabs[index].id;
        let limit = self.tabs[index].limit;
        let offset = self.tabs[index].offset;
        let elapsed = self.tabs[index].elapsed_ms;
        let truncated = self.tabs[index]
            .result
            .as_ref()
            .is_some_and(|set| set.truncated);
        let row_count = self.tabs[index]
            .result
            .as_ref()
            .map(|set| set.rows.len())
            .unwrap_or(0);
        let error = self.tabs[index].error.clone();
        let loading = self.tabs[index].loading;
        let selected = self.selected_rows.get(&tab_id).copied();
        let page = offset / limit.max(1) + 1;

        let banner_h = if error.is_some() { 40.0 } else { 0.0 };
        let grid_rect = Rect::from_min_max(
            egui::pos2(avail.min.x, avail.min.y + banner_h),
            egui::pos2(avail.max.x, avail.max.y - footer_h),
        );
        let footer = Rect::from_min_max(egui::pos2(avail.min.x, grid_rect.max.y), avail.max);

        if let Some(error) = &error {
            let mut banner = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
                avail.min,
                egui::vec2(avail.width(), banner_h),
            )));
            widgets::error_banner(&mut banner, error);
        }

        let mut new_sel = selected;
        if let Some(result) = self.tabs[index].result.as_ref() {
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(grid_rect)
                    .layout(Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(grid_rect);
            new_sel = grid::data_grid(&mut child, tab_id, result, selected);
        } else if loading {
            let mut child = ui.new_child(UiBuilder::new().max_rect(grid_rect));
            child.horizontal(|ui| {
                ui.add_space(12.0);
                ui.spinner();
                ui.label("Loading rows…");
            });
        }

        let mut delta = 0i64;
        let mut picked = limit;
        let mut reload = false;
        let can_prev = offset > 0;
        let can_next = truncated;
        {
            let mut footer_ui =
                ui.new_child(UiBuilder::new().max_rect(footer.shrink2(egui::vec2(8.0, 4.0))));
            footer_ui.painter().hline(
                footer.x_range(),
                footer.top(),
                Stroke::new(1.0, pal.separator),
            );
            footer_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if widgets::icon_button(ui, Icon::Refresh, "Refresh", false, 24.0).clicked() {
                    reload = true;
                }
                if widgets::icon_button(ui, Icon::ChevronLeft, "Previous page", false, 24.0)
                    .clicked()
                    && can_prev
                {
                    delta = -1;
                }
                ui.label(
                    egui::RichText::new(format!("page {page}"))
                        .color(pal.text)
                        .size(12.5),
                );
                if widgets::icon_button(ui, Icon::ChevronRight, "Next page", false, 24.0).clicked()
                    && can_next
                {
                    delta = 1;
                }
                egui::ComboBox::from_id_salt(("page-size", tab_id))
                    .selected_text(format!("{limit} rows"))
                    .show_ui(ui, |ui| {
                        for size in [50u64, 100, 200, 500] {
                            ui.selectable_value(&mut picked, size, format!("{size} rows"));
                        }
                    });
                let start = if row_count == 0 { 0 } else { offset + 1 };
                let end = offset + row_count as u64;
                ui.label(
                    egui::RichText::new(format!("{start}–{end}"))
                        .color(pal.text_muted)
                        .size(12.0),
                );
                if let Some(elapsed) = elapsed {
                    ui.label(
                        egui::RichText::new(format!("{elapsed} ms"))
                            .color(pal.text_faint)
                            .size(12.0),
                    );
                }
                if loading {
                    ui.spinner();
                }
            });
        }

        if new_sel != selected {
            if let Some(row) = new_sel {
                self.selected_rows.insert(tab_id, row);
            }
        }
        if picked != limit {
            self.tabs[index].limit = picked;
            self.tabs[index].offset = 0;
            self.reload_table(index);
        } else if delta < 0 {
            let limit = self.tabs[index].limit;
            self.tabs[index].offset = self.tabs[index].offset.saturating_sub(limit);
            self.reload_table(index);
        } else if delta > 0 {
            let limit = self.tabs[index].limit;
            self.tabs[index].offset = self.tabs[index].offset.saturating_add(limit);
            self.reload_table(index);
        } else if reload {
            self.reload_table(index);
        }
    }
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

fn pill_text(config: &ConnectionConfig, state: Option<&LiveState>) -> String {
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
