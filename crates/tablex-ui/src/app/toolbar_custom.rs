//! Show, hide, and reorder toolbar buttons. The default order is not stored,
//! so the built-in toolbar (36 px pitch, 44 px bar, standalone SQL) stays as it is.

use eframe::egui::{self, Sense};

use crate::icons::Icon;
use crate::theme::{self};
use crate::widgets;

use super::workspace::OverflowAction;
use super::TableXApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolbarId {
    Plug,
    Disconnect,
    QuickLook,
    Import,
    ReadOnly,
    Schemas,
    Sql,
    Status,
    Metrics,
    Refresh,
    Search,
    More,
    Sidebar,
    Log,
    Inspector,
}

impl ToolbarId {
    pub(super) fn all() -> [Self; 15] {
        [
            Self::Plug,
            Self::Disconnect,
            Self::QuickLook,
            Self::Import,
            Self::ReadOnly,
            Self::Schemas,
            Self::Sql,
            Self::Status,
            Self::Metrics,
            Self::Refresh,
            Self::Search,
            Self::More,
            Self::Sidebar,
            Self::Log,
            Self::Inspector,
        ]
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Plug => "plug",
            Self::Disconnect => "disconnect",
            Self::QuickLook => "quick-look",
            Self::Import => "import",
            Self::ReadOnly => "read-only",
            Self::Schemas => "schemas",
            Self::Sql => "sql",
            Self::Status => "status",
            Self::Metrics => "metrics",
            Self::Refresh => "refresh",
            Self::Search => "search",
            Self::More => "more",
            Self::Sidebar => "sidebar",
            Self::Log => "log",
            Self::Inspector => "inspector",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Plug => "Open connection",
            Self::Disconnect => "Disconnect",
            Self::QuickLook => "Quick Look",
            Self::Import => "Import",
            Self::ReadOnly => "Read-only",
            Self::Schemas => "Schemas",
            Self::Sql => "SQL",
            Self::Status => "Connection status",
            Self::Metrics => "Metrics",
            Self::Refresh => "Refresh",
            Self::Search => "Open Anything",
            Self::More => "More",
            Self::Sidebar => "Left sidebar",
            Self::Log => "Statement log",
            Self::Inspector => "Right sidebar",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::all().into_iter().find(|item| item.id() == text)
    }
}

pub(super) fn default_ids() -> Vec<String> {
    ToolbarId::all()
        .iter()
        .map(|item| item.id().to_string())
        .collect()
}

pub(super) fn is_default(saved: &[String]) -> bool {
    saved.is_empty() || saved == default_ids().as_slice()
}

pub(super) fn visible_ids(saved: &[String]) -> Vec<ToolbarId> {
    if is_default(saved) {
        return ToolbarId::all().to_vec();
    }
    saved
        .iter()
        .filter_map(|text| ToolbarId::parse(text))
        .collect()
}

fn custom_right_width(count: usize) -> f32 {
    if count == 0 {
        return theme::toolbar_pill_leading();
    }
    let gap = theme::TOOLBAR_ICON_GAP;
    let icons = count as f32 * theme::TOOLBAR_ICON + (count - 1) as f32 * gap;
    gap + theme::toolbar_pill_leading() + icons + gap
}

impl TableXApp {
    pub(super) fn toolbar_is_default(&self) -> bool {
        is_default(self.store.toolbar_items())
    }

    pub(super) fn open_toolbar_custom(&mut self) {
        self.toolbar_custom_open = true;
    }

    pub(super) fn show_toolbar_custom(&mut self) {
        if !self.toolbar_custom_open {
            return;
        }
        if super::menu::consume_escape(&self.ctx) {
            self.toolbar_custom_open = false;
            return;
        }
        let mut open = true;
        let mut rows = draft_rows(self.store.toolbar_items());
        let mut reset = false;
        let mut save = false;
        let ctx = self.ctx.clone();
        egui::Window::new("Customize Toolbar")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .min_width(360.0)
            .max_width(360.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .show(&ctx, |ui| {
                ui.set_min_width(328.0);
                ui.label(
                    "Show, hide, and reorder the toolbar. Reset restores the original layout.",
                );
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt("toolbar-custom-list")
                    .max_height(360.0)
                    .show(ui, |ui| {
                        let mut move_by = None;
                        let count = rows.len();
                        for (index, (id, visible)) in rows.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.checkbox(visible, id.label());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                index + 1 < count,
                                                egui::Button::new("Down"),
                                            )
                                            .clicked()
                                        {
                                            move_by = Some((index, 1));
                                        }
                                        if ui
                                            .add_enabled(index > 0, egui::Button::new("Up"))
                                            .clicked()
                                        {
                                            move_by = Some((index, -1));
                                        }
                                    },
                                );
                            });
                        }
                        if let Some((index, delta)) = move_by {
                            let next = (index as isize + delta) as usize;
                            if next < rows.len() {
                                rows.swap(index, next);
                            }
                        }
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Reset").clicked() {
                        reset = true;
                    }
                    if ui.button("Done").clicked() {
                        save = true;
                    }
                });
            });
        if reset {
            self.store.set_toolbar_items(Vec::new());
            let _ = self.store.save();
            self.push_toast("Toolbar reset to the default layout.");
        } else if save {
            let visible: Vec<String> = rows
                .into_iter()
                .filter(|(_, on)| *on)
                .map(|(id, _)| id.id().to_string())
                .collect();
            if is_default(&visible) {
                self.store.set_toolbar_items(Vec::new());
            } else {
                self.store.set_toolbar_items(visible);
            }
            let _ = self.store.save();
            self.toolbar_custom_open = false;
            self.push_toast("Toolbar updated.");
        }
        if !open {
            self.toolbar_custom_open = false;
        }
    }

    /// Custom order only. The default layout is [`Self::toolbar_builtin`].
    pub(super) fn toolbar_arranged(&mut self, ui: &mut egui::Ui) {
        let chrome_before = (self.show_sidebar, self.show_inspector, self.show_log);
        let theme_now = self.store.theme();
        let mut open_connections = false;
        let mut refresh = false;
        let mut disconnect = false;
        let mut open_import = false;
        let mut toggle_theme = false;
        let mut toggle_read_only = false;
        let mut quick_look = false;
        let mut open_anything = false;
        let mut metrics = false;
        let mut new_sql = false;
        let mut back = false;
        let mut forward = false;
        let mut overflow = OverflowAction::None;
        let mut sidebar = self.show_sidebar;
        let mut inspector = self.show_inspector;
        let read_only = self.read_only;
        let ids = visible_ids(self.store.toolbar_items());
        let split = ids.iter().position(|id| *id == ToolbarId::Status);
        let left: Vec<ToolbarId> = match split {
            Some(index) => ids[..index].to_vec(),
            None => ids.clone(),
        };
        let right: Vec<ToolbarId> = split
            .map(|index| ids[index + 1..].to_vec())
            .unwrap_or_default();
        let show_status = split.is_some();
        let focus_engine = self.focused_config().map(|config| config.engine);
        let show_system = self.show_system_schemas;
        let schemas: Vec<String> = self
            .focus_id()
            .and_then(|id| self.live.get(&id))
            .map(|live| {
                live.schemas
                    .iter()
                    .map(|schema| schema.name.clone())
                    .filter(|name| {
                        focus_engine
                            .map(|engine| {
                                show_system || !super::workspace::is_system_schema(engine, name)
                            })
                            .unwrap_or(true)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut schema_pick: Option<Option<String>> = None;
        let mut database_pick: Option<String> = None;
        let (databases, active_database) = self
            .focus_id()
            .and_then(|id| self.live.get(&id))
            .map(|live| (live.databases.clone(), live.active_database.clone()))
            .unwrap_or_default();
        let active_schema = self.focused_schema_name();
        let pill = self.focused_config().map(|mut config| {
            let live = self.live.get(&config.id);
            if let Some(db) = live.and_then(|live| live.active_database.as_deref()) {
                config.database = db.to_string();
            }
            let object = self.tabs.get(self.active_tab).map(|tab| {
                if tab.kind == super::TabKind::Table && !tab.table.is_empty() {
                    tab.table.clone()
                } else {
                    tab.title.clone()
                }
            });
            let text = super::workspace::pill_text(
                &config,
                live.and_then(|live| live.server_version.clone()),
                live.and_then(|live| live.tls_version.clone()),
                object.as_deref(),
                active_schema.as_deref(),
            );
            (text, config.environment)
        });

        let bar_rect = ui.max_rect();
        let chrome = ui.interact(
            bar_rect,
            ui.scope_id().with("toolbar-chrome"),
            Sense::click_and_drag(),
        );
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = theme::TOOLBAR_ICON_GAP;
            let lights = super::workspace::toolbar_traffic_light_inset(ui);
            if lights > 0.0 {
                ui.add_space(lights);
            }
            let (nav_back, nav_forward) = widgets::toolbar_nav_cluster(ui);
            if nav_back {
                back = true;
            }
            if nav_forward {
                forward = true;
            }
            ui.add_space(theme::TOOLBAR_GROUP_EXTRA);
            for id in &left {
                self.toolbar_hit(
                    ui,
                    *id,
                    read_only,
                    &schemas,
                    &mut schema_pick,
                    &databases,
                    active_database.as_deref(),
                    &mut database_pick,
                    &mut open_connections,
                    &mut disconnect,
                    &mut quick_look,
                    &mut open_import,
                    &mut toggle_read_only,
                    &mut new_sql,
                    &mut metrics,
                    &mut refresh,
                    &mut open_anything,
                    &mut overflow,
                    &mut toggle_theme,
                    theme_now,
                    &mut sidebar,
                    &mut inspector,
                );
            }
            if show_status {
                ui.add_space(theme::toolbar_pill_leading());
                let right_w = custom_right_width(right.len());
                let pill_w = (ui.available_width() - right_w).max(0.0);
                let (pill_rect, _) = ui
                    .allocate_exact_size(egui::vec2(pill_w, theme::TOOLBAR_PILL_H), Sense::hover());
                if pill_w >= 24.0 {
                    if let Some((text, environment)) = &pill {
                        super::workspace::paint_status_pill(
                            ui.painter(),
                            pill_rect,
                            text,
                            *environment,
                            ui.visuals().dark_mode,
                        );
                    }
                }
                ui.add_space(theme::toolbar_pill_leading());
            }
            for id in &right {
                self.toolbar_hit(
                    ui,
                    *id,
                    read_only,
                    &schemas,
                    &mut schema_pick,
                    &databases,
                    active_database.as_deref(),
                    &mut database_pick,
                    &mut open_connections,
                    &mut disconnect,
                    &mut quick_look,
                    &mut open_import,
                    &mut toggle_read_only,
                    &mut new_sql,
                    &mut metrics,
                    &mut refresh,
                    &mut open_anything,
                    &mut overflow,
                    &mut toggle_theme,
                    theme_now,
                    &mut sidebar,
                    &mut inspector,
                );
            }
        });
        if chrome.double_clicked_by(egui::PointerButton::Primary) {
            let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if chrome.drag_started_by(egui::PointerButton::Primary)
            || chrome.dragged_by(egui::PointerButton::Primary)
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        self.show_sidebar = sidebar;
        self.show_inspector = inspector;
        if (self.show_sidebar, self.show_inspector, self.show_log) != chrome_before {
            self.persist_chrome();
            ui.ctx().request_repaint();
        }
        self.apply_toolbar_commands(super::workspace::ToolbarCommand {
            open_connections,
            refresh,
            disconnect,
            open_import,
            toggle_theme,
            toggle_read_only,
            quick_look,
            open_anything,
            metrics,
            new_sql,
            back,
            forward,
            overflow,
            schema_pick,
            database_pick,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn toolbar_hit(
        &mut self,
        ui: &mut egui::Ui,
        id: ToolbarId,
        read_only: bool,
        schemas: &[String],
        schema_pick: &mut Option<Option<String>>,
        databases: &[String],
        active_database: Option<&str>,
        database_pick: &mut Option<String>,
        open_connections: &mut bool,
        disconnect: &mut bool,
        quick_look: &mut bool,
        open_import: &mut bool,
        toggle_read_only: &mut bool,
        new_sql: &mut bool,
        metrics: &mut bool,
        refresh: &mut bool,
        open_anything: &mut bool,
        overflow: &mut OverflowAction,
        toggle_theme: &mut bool,
        theme_now: tablex_core::ThemePreference,
        sidebar: &mut bool,
        inspector: &mut bool,
    ) {
        match id {
            ToolbarId::Plug => {
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui,
                    Icon::Plug,
                    "Open connection manager",
                    false,
                )) {
                    *open_connections = true;
                }
            }
            ToolbarId::Disconnect => {
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui,
                    Icon::CircleX,
                    "Disconnect from server",
                    false,
                )) {
                    *disconnect = true;
                }
            }
            ToolbarId::QuickLook => {
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui,
                    Icon::Eye,
                    "Quick Look (preview table)",
                    false,
                )) {
                    *quick_look = true;
                }
            }
            ToolbarId::Import => {
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui,
                    Icon::ListArrow,
                    "Import data (CSV, JSON, SQL)",
                    false,
                )) {
                    *open_import = true;
                }
            }
            ToolbarId::ReadOnly => {
                let lock_icon = if read_only { Icon::Lock } else { Icon::Unlock };
                let lock_tip = if read_only {
                    "Read-only mode is on (click to unlock)"
                } else {
                    "Enable read-only mode"
                };
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui, lock_icon, lock_tip, read_only,
                )) {
                    *toggle_read_only = true;
                }
            }
            ToolbarId::Schemas => {
                let pal = theme::palette(ui.visuals().dark_mode);
                let db_tip = if !databases.is_empty() {
                    "See all databases & schemas"
                } else {
                    "See all schemas"
                };
                let db_button = widgets::toolbar_icon(
                    ui,
                    Icon::Database,
                    db_tip,
                    self.schema_focus.is_some(),
                );
                egui::Popup::menu(&db_button).gap(6.0).show(|ui| {
                    ui.set_min_width(200.0);
                    if !databases.is_empty() {
                        ui.label(widgets::faint("Database", pal));
                        egui::ScrollArea::vertical()
                            .id_salt("custom-toolbar-db-list")
                            .max_height(200.0)
                            .show(ui, |ui| {
                                for db in databases {
                                    let on = active_database == Some(db.as_str());
                                    if ui.selectable_label(on, db).clicked() && !on {
                                        *database_pick = Some(db.clone());
                                    }
                                }
                            });
                        ui.separator();
                        ui.label(widgets::faint("Schema", pal));
                    }
                    if ui
                        .selectable_label(self.schema_focus.is_none(), "All schemas")
                        .clicked()
                    {
                        *schema_pick = Some(None);
                    }
                    if schemas.is_empty() {
                        ui.label(widgets::faint("Connect to list schemas.", pal));
                    }
                    for name in schemas {
                        let on = self.schema_focus.as_deref() == Some(name.as_str());
                        if ui.selectable_label(on, name).clicked() {
                            *schema_pick = Some(Some(name.clone()));
                        }
                    }
                });
            }
            ToolbarId::Sql => {
                if widgets::toolbar_clicked(&widgets::toolbar_sql(
                    ui,
                    super::workspace::new_sql_tip(),
                )) {
                    *new_sql = true;
                }
            }
            ToolbarId::Status => {}
            ToolbarId::Metrics => {
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui,
                    Icon::BarChart,
                    "Server metrics & activity",
                    false,
                )) {
                    *metrics = true;
                }
            }
            ToolbarId::Refresh => {
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui,
                    Icon::Refresh,
                    "Refresh schemas & tables",
                    false,
                )) {
                    *refresh = true;
                }
            }
            ToolbarId::Search => {
                if widgets::toolbar_clicked(&widgets::toolbar_icon(
                    ui,
                    Icon::Search,
                    super::workspace::open_anything_tip(),
                    false,
                )) {
                    *open_anything = true;
                }
            }
            ToolbarId::More => {
                let more = widgets::toolbar_icon(ui, Icon::More, "More actions & settings", false);
                let theme_label = format!("Theme: {}", theme_now.label());
                egui::Popup::menu(&more)
                    .align(egui::RectAlign::BOTTOM_END)
                    .gap(6.0)
                    .width(268.0)
                    .show(|ui| {
                        let (action, theme) =
                            super::workspace::overflow_menu_rows(ui, &theme_label);
                        if action != OverflowAction::None {
                            *overflow = action;
                        }
                        if theme {
                            *toggle_theme = true;
                        }
                    });
            }
            ToolbarId::Sidebar => {
                if widgets::toolbar_clicked(&widgets::panel_toggle(
                    ui,
                    Icon::SidebarLeft,
                    "Toggle left sidebar",
                    *sidebar,
                )) {
                    *sidebar = !*sidebar;
                }
            }
            ToolbarId::Log => {
                if widgets::toolbar_clicked(&widgets::panel_toggle(
                    ui,
                    Icon::PanelBottom,
                    "Toggle statement log",
                    self.show_log,
                )) {
                    self.show_log = !self.show_log;
                }
            }
            ToolbarId::Inspector => {
                if widgets::toolbar_clicked(&widgets::panel_toggle(
                    ui,
                    Icon::SidebarRight,
                    "Toggle right inspector",
                    *inspector,
                )) {
                    *inspector = !*inspector;
                }
            }
        }
    }
}

fn draft_rows(saved: &[String]) -> Vec<(ToolbarId, bool)> {
    if is_default(saved) {
        return ToolbarId::all().into_iter().map(|id| (id, true)).collect();
    }
    let visible = visible_ids(saved);
    let mut rows: Vec<(ToolbarId, bool)> = visible.into_iter().map(|id| (id, true)).collect();
    for id in ToolbarId::all() {
        if !rows.iter().any(|(item, _)| *item == id) {
            rows.push((id, false));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_saved_list_is_the_builtin_order() {
        assert!(is_default(&[]));
        assert!(is_default(&default_ids()));
        assert!(!is_default(&["plug".into(), "sql".into()]));
        let shown = visible_ids(&["sql".into(), "status".into(), "refresh".into()]);
        assert_eq!(
            shown,
            vec![ToolbarId::Sql, ToolbarId::Status, ToolbarId::Refresh]
        );
    }
}
