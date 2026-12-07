use eframe::egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, UiBuilder,
};
use tablex_core::{
    qualified_name, CellValue, ConnectionConfig, EngineKind, Environment, RelationKind,
};
use uuid::Uuid;

use crate::grid;
use crate::highlight;
use crate::icons::{self, Icon};
use crate::temporal::{self, DatePickerOutcome};
use crate::theme::{self};
use crate::widgets;

use super::scripts::{self, DdlSource};
use super::table_sql::{self, FilterOp, RowFilter};
use super::{
    file_name, CatalogUse, DestructiveAction, LiveState, ScriptBatch, SideKind, SidebarItem,
    SidebarTab, TabKind, TableMode, TableXApp, QUERY_ROW_CAP,
};

/// TablePlus-like side panel widths. Content must never expand these — only the
/// user dragging the resize handle may change the persisted panel size.
/// Default ~200 pt matches TablePlus's fairly narrow left sidebar.
const SIDEBAR_DEFAULT: f32 = 200.0;
const SIDEBAR_MIN: f32 = 160.0;
const SIDEBAR_MAX: f32 = 400.0;
const INSPECTOR_DEFAULT: f32 = 280.0;
const INSPECTOR_MIN: f32 = 200.0;
const INSPECTOR_MAX: f32 = 420.0;
/// Extra inset per tree nesting level so child icons sit under/right of the
/// parent icon (not the chevron), similar to TablePlus / Finder (~16–20 pt).
const TREE_LEVEL_INDENT: f32 = 8.0;
/// Base icon x for a depth-0 row; children add `depth * TREE_LEVEL_INDENT`.
const TREE_ROW_ICON_X: f32 = 8.0;
const TREE_ROW_TEXT_X: f32 = 28.0;
/// 30 pt controls with 10 pt of padding above and below, under a hairline.
const SIDEBAR_FOOTER_H: f32 = 50.0;
const SIDEBAR_FOOTER_CONTROL_H: f32 = 30.0;

/// Pin panel content to the allocated width so widgets cannot grow [`PanelState`].
fn lock_panel_width(ui: &mut egui::Ui) {
    // Use max_rect (the panel's hard allocation), not available_width after
    // spacing, so min/max stay aligned with what egui already reserved.
    let width = ui.max_rect().width();
    ui.set_max_width(width);
    ui.set_min_width(width);
}

/// Pin panel content to the allocated height so [`PanelState`] persists the dragged size.
fn lock_panel_height(ui: &mut egui::Ui) {
    let height = ui.max_rect().height();
    ui.set_max_height(height);
    ui.set_min_height(height);
}

/// New Tab is ⌘T / Ctrl+T and opens a SQL query tab.
pub(super) fn new_sql_tip() -> &'static str {
    if cfg!(target_os = "macos") {
        "New SQL Query (⌘T)"
    } else {
        "New SQL Query (Ctrl+T)"
    }
}

pub(super) fn open_anything_tip() -> &'static str {
    if cfg!(target_os = "macos") {
        "Open Anything (⌘P)"
    } else {
        "Open Anything (Ctrl+P)"
    }
}

/// Left inset for macOS traffic lights that share the toolbar row.
///
/// Windowed mode always reserves the cluster: the lights are in the row.
/// Full screen reserves it only while the menu reveal has brought the lights
/// down (`tablex.fullscreen_traffic_reveal`, the same key the macOS host
/// writes). Hidden matches TablePlus: the plug icon sits at the normal left
/// padding, and the gap opens as the lights slide in.
pub(super) fn toolbar_traffic_light_inset(ui: &egui::Ui) -> f32 {
    // Keep macOS chrome constants referenced on every target so Linux builds don't warn.
    let _ = theme::TOOLBAR_TRAFFIC_LEFT;
    if !cfg!(target_os = "macos") {
        return 0.0;
    }
    // The frame already inset the row by TOOLBAR_EDGE_PAD. Lights occupy
    // [TRAFFIC_LEFT, TRAFFIC_LEFT + TRAFFIC_LIGHTS]. This space ends one
    // edge-pad past that cluster, so the first ink is ~20 pt after the lights.
    let full = theme::TOOLBAR_TRAFFIC_LEFT + theme::TOOLBAR_TRAFFIC_LIGHTS;
    let fullscreen = ui
        .ctx()
        .input(|input| input.viewport().fullscreen.unwrap_or(false));
    if !fullscreen {
        return full;
    }
    let reveal: f32 = ui
        .ctx()
        .data(|data| data.get_temp(egui::Id::unique("tablex.fullscreen_traffic_reveal")))
        .unwrap_or(0.0);
    if reveal <= 0.01 {
        0.0
    } else {
        full * reveal.clamp(0.0, 1.0)
    }
}

impl TableXApp {
    pub(super) fn show_workspace(&mut self, ui: &mut egui::Ui) {
        self.sync_focused_schema();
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
            .exact_size(theme::toolbar_height())
            .show_separator_line(true)
            .frame(
                Frame::new()
                    .fill(pal.chrome)
                    // Left/right pads put the end icons' ink ~20 pt from the window
                    // edges. Vertical pad centers the 28 pt targets in the 44 pt bar
                    // (52 pt on macOS); the 26 pt pill sits in that same row.
                    .inner_margin(theme::toolbar_margin()),
            )
            .show(ui, |ui| self.toolbar(ui));

        if self.show_sidebar {
            egui::Panel::left("sidebar")
                .resizable(true)
                .default_size(SIDEBAR_DEFAULT)
                .min_size(SIDEBAR_MIN)
                .max_size(SIDEBAR_MAX)
                .frame(
                    Frame::new()
                        .fill(pal.sidebar)
                        .inner_margin(Margin::symmetric(8, 8)),
                )
                .show(ui, |ui| {
                    // egui persists the Frame response rect into PanelState every
                    // frame. Content that reports a wider desired size (long
                    // labels, TextEdit::desired_width(available)) therefore grows
                    // the panel on every repaint / mouse move. Lock the content
                    // width to the allocated panel so only the resize handle
                    // can change it.
                    lock_panel_width(ui);
                    super::form::layout_trace(
                        "sidebar",
                        ui.max_rect().width(),
                        ui.max_rect().height(),
                    );
                    self.sidebar(ui);
                });
        }
        if self.show_inspector {
            egui::Panel::right("inspector")
                .resizable(true)
                .default_size(INSPECTOR_DEFAULT)
                .min_size(INSPECTOR_MIN)
                .max_size(INSPECTOR_MAX)
                .frame(
                    Frame::new()
                        .fill(pal.sidebar)
                        .inner_margin(Margin::symmetric(10, 8)),
                )
                .show(ui, |ui| {
                    lock_panel_width(ui);
                    super::form::layout_trace(
                        "inspector",
                        ui.max_rect().width(),
                        ui.max_rect().height(),
                    );
                    self.inspector(ui);
                });
        }
        if self.show_log {
            let max_h = (ui.available_height() - 120.0).max(180.0);
            egui::Panel::bottom("statement-log")
                .resizable(true)
                .default_size(180.0)
                .min_size(90.0)
                .max_size(max_h)
                .frame(Frame::new().fill(pal.canvas).inner_margin(Margin::same(0)))
                .show(ui, |ui| {
                    lock_panel_height(ui);
                    super::form::layout_trace(
                        "statement-log",
                        ui.max_rect().width(),
                        ui.max_rect().height(),
                    );
                    let active_idx = self.active_tab;
                    self.statement_log(ui, active_idx);
                });
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(pal.canvas).inner_margin(Margin::same(0)))
            .show(ui, |ui| self.main_area(ui));
        self.show_field_editor(ui.ctx());
        self.show_item_dialogs(ui.ctx());
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        if self.toolbar_is_default() {
            self.toolbar_builtin(ui);
        } else {
            self.toolbar_arranged(ui);
        }
    }

    fn toolbar_builtin(&mut self, ui: &mut egui::Ui) {
        let chrome_before = (self.show_sidebar, self.show_inspector, self.show_log);
        let pal = theme::palette(ui.visuals().dark_mode);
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
                            .map(|engine| show_system || !is_system_schema(engine, name))
                            .unwrap_or(true)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut open_diagram = false;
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
                if tab.kind == TabKind::Table && !tab.table.is_empty() {
                    tab.table.clone()
                } else {
                    tab.title.clone()
                }
            });
            let text = pill_text(
                &config,
                live.and_then(|live| live.server_version.clone()),
                live.and_then(|live| live.tls_version.clone()),
                object.as_deref(),
                active_schema.as_deref(),
            );
            (text, config.environment)
        });

        // Background interact first so empty chrome can drag the window; icons sit on top.
        let bar_rect = ui.max_rect();
        let chrome = ui.interact(
            bar_rect,
            ui.scope_id().with("toolbar-chrome"),
            Sense::click_and_drag(),
        );

        ui.horizontal_centered(|ui| {
            // 28 pt targets with an 8 pt gap → ~36 pt pitch. Group gaps add
            // another 10 pt between logical clusters.
            ui.spacing_mut().item_spacing.x = theme::TOOLBAR_ICON_GAP;
            // Only inset for traffic lights when they actually sit in this row.
            let lights = toolbar_traffic_light_inset(ui);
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
            if widgets::toolbar_clicked(&widgets::toolbar_icon(
                ui,
                Icon::Plug,
                "Open connection manager",
                false,
            )) {
                open_connections = true;
            }
            if widgets::toolbar_clicked(&widgets::toolbar_icon(
                ui,
                Icon::CircleX,
                "Disconnect from server",
                false,
            )) {
                disconnect = true;
            }
            ui.add_space(theme::TOOLBAR_GROUP_EXTRA);
            if widgets::toolbar_clicked(&widgets::toolbar_icon(
                ui,
                Icon::Eye,
                "Quick Look (preview table)",
                false,
            )) {
                quick_look = true;
            }
            if widgets::toolbar_clicked(&widgets::toolbar_icon(
                ui,
                Icon::ListArrow,
                "Import data (CSV, JSON, SQL)",
                false,
            )) {
                open_import = true;
            }
            ui.add_space(theme::TOOLBAR_GROUP_EXTRA);
            let lock_icon = if read_only { Icon::Lock } else { Icon::Unlock };
            let lock_tip = if read_only {
                "Read-only mode is on (click to unlock)"
            } else {
                "Enable read-only mode"
            };
            if widgets::toolbar_clicked(&widgets::toolbar_icon(ui, lock_icon, lock_tip, read_only))
            {
                toggle_read_only = true;
            }
            ui.add_space(theme::TOOLBAR_GROUP_EXTRA);
            let db_tip = if !databases.is_empty() {
                "See all databases & schemas"
            } else {
                "See all schemas"
            };
            let db_button =
                widgets::toolbar_icon(ui, Icon::Database, db_tip, self.schema_focus.is_some());
            egui::Popup::menu(&db_button).gap(6.0).show(|ui| {
                ui.set_min_width(200.0);
                if !databases.is_empty() {
                    ui.label(widgets::faint("Database", pal));
                    egui::ScrollArea::vertical()
                        .id_salt("toolbar-db-list")
                        .max_height(200.0)
                        .show(ui, |ui| {
                            for db in &databases {
                                let on = active_database.as_deref() == Some(db.as_str());
                                if ui.selectable_label(on, db).clicked() && !on {
                                    database_pick = Some(db.clone());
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
                ui.separator();
                if ui.button("View as ER Diagram").clicked() {
                    open_diagram = true;
                    ui.close();
                }
            });
            // SQL is its own button at the same pitch as eye | list, not a label on the database icon.
            if widgets::toolbar_clicked(&widgets::toolbar_sql(ui, new_sql_tip())) {
                new_sql = true;
            }
            let erd_active = self
                .tabs
                .get(self.active_tab)
                .is_some_and(|tab| tab.kind == super::TabKind::Diagram);
            if widgets::toolbar_clicked(&widgets::toolbar_erd(
                ui,
                "View as ER Diagram",
                erd_active,
            )) {
                open_diagram = true;
            }
            // 20 pt from the SQL button to the pill. The pill is the only flexible
            // item and shrinks before the right-side icons ever clip.
            ui.add_space(theme::toolbar_pill_leading());
            let right_w = theme::toolbar_right_cluster_width();
            let pill_w = (ui.available_width() - right_w).max(0.0);
            let (pill_rect, _) =
                ui.allocate_exact_size(egui::vec2(pill_w, theme::TOOLBAR_PILL_H), Sense::hover());
            if pill_w >= 24.0 {
                if let Some((text, environment)) = &pill {
                    paint_status_pill(
                        ui.painter(),
                        pill_rect,
                        text,
                        *environment,
                        ui.visuals().dark_mode,
                    );
                }
            }
            ui.add_space(theme::toolbar_pill_leading());
            if widgets::toolbar_clicked(&widgets::toolbar_icon(
                ui,
                Icon::BarChart,
                "Server metrics & activity",
                false,
            )) {
                metrics = true;
            }
            if widgets::toolbar_clicked(&widgets::toolbar_icon(
                ui,
                Icon::Refresh,
                "Refresh schemas & tables",
                false,
            )) {
                refresh = true;
            }
            if widgets::toolbar_clicked(&widgets::toolbar_icon(
                ui,
                Icon::Search,
                open_anything_tip(),
                false,
            )) {
                open_anything = true;
            }
            ui.add_space(theme::TOOLBAR_GROUP_EXTRA);
            let more = widgets::toolbar_icon(ui, Icon::More, "More actions & settings", false);
            let theme_label = format!("Theme: {}", theme_now.label());
            egui::Popup::menu(&more)
                .align(egui::RectAlign::BOTTOM_END)
                .gap(6.0)
                .width(268.0)
                .show(|ui| {
                    let (action, theme) = overflow_menu_rows(ui, &theme_label);
                    if action != OverflowAction::None {
                        overflow = action;
                    }
                    if theme {
                        toggle_theme = true;
                    }
                });
            ui.add_space(theme::TOOLBAR_GROUP_EXTRA);
            if widgets::toolbar_clicked(&widgets::panel_toggle(
                ui,
                Icon::SidebarLeft,
                "Toggle left sidebar",
                sidebar,
            )) {
                sidebar = !sidebar;
            }
            if widgets::toolbar_clicked(&widgets::panel_toggle(
                ui,
                Icon::PanelBottom,
                "Toggle statement log",
                self.show_log,
            )) {
                self.show_log = !self.show_log;
            }
            if widgets::toolbar_clicked(&widgets::panel_toggle(
                ui,
                Icon::SidebarRight,
                "Toggle right inspector",
                inspector,
            )) {
                inspector = !inspector;
            }
        });

        // Empty toolbar chrome moves the window; double-click zooms (macOS green-button).
        // Only treat it as chrome drag/double-click when no toolbar button was interacted with.
        let any_toolbar_action = open_connections
            || refresh
            || disconnect
            || open_import
            || toggle_theme
            || toggle_read_only
            || quick_look
            || open_anything
            || metrics
            || new_sql
            || open_diagram
            || back
            || forward
            || overflow != OverflowAction::None;
        if !any_toolbar_action {
            if chrome.double_clicked_by(egui::PointerButton::Primary) {
                let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if chrome.drag_started_by(egui::PointerButton::Primary)
                || chrome.dragged_by(egui::PointerButton::Primary)
            {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }

        self.show_sidebar = sidebar;
        self.show_inspector = inspector;
        if (self.show_sidebar, self.show_inspector, self.show_log) != chrome_before {
            self.persist_chrome();
            ui.ctx().request_repaint();
        }
        if open_diagram {
            overflow = OverflowAction::Diagram;
        }
        self.apply_toolbar_commands(ToolbarCommand {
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

    pub(super) fn paint_toast(&self) {
        let now = self.ctx.input(|input| input.time);
        if self.toast.is_empty() || now >= self.toast_until {
            return;
        }
        // Every toast goes through `push_toast`, so this covers commit, undo,
        // copy, and the rest. `request_repaint_after` only applies to the
        // current frame; a later 50ms tick (reload, query) replaces it. While
        // the toast is still on screen, schedule the wake that hides it even
        // if the pointer never moves.
        let remaining = (self.toast_until - now).max(0.0);
        self.ctx
            .request_repaint_after(std::time::Duration::from_secs_f64(remaining));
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
                    .corner_radius(CornerRadius::ZERO)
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
        if let Some(next) = segmented(ui, self.sidebar_tab) {
            self.sidebar_tab = next;
        }
        ui.add_space(8.0);

        // Footer is pinned under the tree. The scroll view only occupies the
        // rect above it, so labels never slide under the bar.
        let footer_h = SIDEBAR_FOOTER_H;
        let available = ui.available_rect_before_wrap();
        let footer_top = (available.max.y - footer_h).max(available.min.y);
        let body = Rect::from_min_max(available.min, egui::pos2(available.max.x, footer_top));
        let footer = Rect::from_min_max(egui::pos2(available.min.x, footer_top), available.max);
        let _ = ui.allocate_rect(body, Sense::hover());
        let _ = ui.allocate_rect(footer, Sense::hover());
        {
            let mut body_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(body)
                    .layout(Layout::top_down(egui::Align::Min)),
            );
            body_ui.shrink_clip_rect(body);
            match self.sidebar_tab {
                SidebarTab::Items => self.items_tab(&mut body_ui),
                SidebarTab::Queries => self.queries_tab(&mut body_ui),
                SidebarTab::History => self.history_tab(&mut body_ui),
            }
        }
        self.sidebar_footer(ui, footer);
    }

    fn items_tab(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let mut kind_tables = self.kind_tables;
        let mut kind_views = self.kind_views;
        let mut kind_functions = self.kind_functions;
        let mut kind_triggers = self.kind_triggers;
        let mut kind_sequences = self.kind_sequences;
        let mut nav_up = false;
        let mut nav_down = false;
        let mut nav_enter = false;
        let mut nav_escape = false;
        if self.item_search_focused {
            ui.input_mut(|input| {
                nav_up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                nav_down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                nav_enter = input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                nav_escape = input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
        }
        let grab_search = self.focus_item_search;
        self.focus_item_search = false;
        let mut search_response = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // Keep search + filter button within available_width — overflowing
            // by even 1–2 px per frame grows SidePanel via PanelState.
            let filter_btn = 24.0;
            let search_w =
                (ui.available_width() - filter_btn - ui.spacing().item_spacing.x).max(40.0);
            ui.allocate_ui_with_layout(
                egui::vec2(search_w, 28.0),
                Layout::top_down(egui::Align::Min),
                |ui| {
                    search_response = Some(widgets::search_field(
                        ui,
                        &mut self.item_filter,
                        "Search for item...",
                        grab_search,
                    ));
                },
            );
            let filter_button =
                widgets::icon_button(ui, Icon::Sliders, "Filter the list", false, filter_btn);
            egui::Popup::menu(&filter_button)
                .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
                .show(|ui| {
                    ui.set_min_width(160.0);
                    ui.checkbox(&mut kind_tables, "Tables");
                    ui.checkbox(&mut kind_views, "Views");
                    ui.checkbox(&mut kind_functions, "Functions");
                    ui.checkbox(&mut kind_triggers, "Triggers");
                    ui.checkbox(&mut kind_sequences, "Sequences");
                });
        });
        self.kind_tables = kind_tables;
        self.kind_views = kind_views;
        self.kind_functions = kind_functions;
        self.kind_triggers = kind_triggers;
        self.kind_sequences = kind_sequences;
        let mut searching = search_response
            .as_ref()
            .is_some_and(|response| grab_search || response.has_focus());
        if nav_escape {
            self.item_filter.clear();
            self.item_nav = 0;
            self.item_nav_query.clear();
            if let Some(response) = &search_response {
                response.surrender_focus();
            }
            searching = false;
        }
        self.item_search_focused = searching;
        if searching && self.item_filter != self.item_nav_query {
            self.item_nav = 0;
            self.item_nav_query = self.item_filter.clone();
            self.item_nav_follow = true;
        }
        if searching && nav_up {
            self.item_nav = self.item_nav.saturating_sub(1);
            self.item_nav_follow = true;
        }
        if searching && nav_down {
            let last = self.item_nav_len.saturating_sub(1);
            if self.item_nav < last {
                self.item_nav += 1;
            }
            self.item_nav_follow = true;
        }
        let mut opened_from_search = false;
        ui.add_space(6.0);

        let naming = self.naming_group;
        let bottom_h = if naming { 36.0 } else { 0.0 };
        let available = ui.available_rect_before_wrap();
        let tree_bottom = (available.max.y - bottom_h).max(available.min.y);
        let tree = Rect::from_min_max(available.min, egui::pos2(available.max.x, tree_bottom));
        let bottom = Rect::from_min_max(egui::pos2(available.min.x, tree_bottom), available.max);
        let _ = ui.allocate_rect(tree, Sense::hover());
        let _ = ui.allocate_rect(bottom, Sense::hover());

        let connection_id = self.focus_id();
        let engine = connection_id.and_then(|id| self.store.get(id).map(|config| config.engine));
        let live = connection_id.and_then(|id| {
            self.live.get(&id).map(|conn| match &conn.state {
                LiveState::Connecting => ItemLive::Connecting,
                LiveState::Failed(message) => ItemLive::Failed(message.clone()),
                LiveState::Connected => ItemLive::Connected,
            })
        });

        let mut load = Vec::new();
        let mut open_relation = None;
        let mut reconnect = false;
        let mut tables_open = self.show_tables;
        let mut views_open = self.show_views;
        let mut functions_open = self.show_functions;
        let mut triggers_open = self.show_triggers;
        let mut sequences_open = self.show_sequences;
        let mut collapsed = self.collapsed_item_groups.clone();
        let read_only = self.read_only;
        let mut menu_action = ItemAction::None;
        let mut selection = if self.sidebar_connection == connection_id {
            self.sidebar_selected.clone()
        } else {
            Vec::new()
        };
        let mut anchor = if self.sidebar_connection == connection_id {
            self.sidebar_anchor.clone()
        } else {
            None
        };

        {
            let mut tree_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(tree)
                    .layout(Layout::top_down(egui::Align::Min)),
            );
            tree_ui.shrink_clip_rect(tree);
            match (&connection_id, &live) {
                (None, _) | (Some(_), None) => {
                    tree_ui.label(widgets::faint("Connect to browse tables.", pal));
                }
                (_, Some(ItemLive::Connecting)) => {
                    tree_ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Connecting…");
                    });
                }
                (_, Some(ItemLive::Failed(message))) => {
                    let display = tablex_core::format_connect_error(message);
                    widgets::connect_error_banner(&mut tree_ui, &display.title, &display.detail);
                    if tree_ui.button("Reconnect").clicked() {
                        reconnect = true;
                    }
                }
                (Some(connection_id), Some(ItemLive::Connected)) => {
                    let snapshot = self
                        .live
                        .get(connection_id)
                        .map(|conn| conn.schemas.clone())
                        .unwrap_or_default();
                    let filter = self.item_filter.trim().to_ascii_lowercase();
                    let focus = self.schema_focus.clone();
                    let show_system = self.show_system_schemas;
                    let mut tables = Vec::new();
                    let mut views = Vec::new();
                    let mut triggers = Vec::new();
                    let mut sequences = Vec::new();
                    let mut shown_schemas = std::collections::HashSet::new();
                    for schema in &snapshot {
                        if !schema_row_visible(engine, &schema.name, show_system, focus.as_deref())
                        {
                            continue;
                        }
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
                                    shown_schemas.insert(schema.name.clone());
                                    let row = (schema.name.clone(), relation.name.clone());
                                    match relation.kind {
                                        RelationKind::View => views.push(row),
                                        RelationKind::Trigger => triggers.push(row),
                                        RelationKind::Sequence => sequences.push(row),
                                        _ => tables.push(row),
                                    }
                                }
                            }
                        }
                    }
                    // Item names are never schema-qualified. The schema picker
                    // already says which schema is on screen.
                    let qualify = sidebar_qualifies_names();
                    let active = self.tabs.get(self.active_tab).and_then(|tab| {
                        if tab.kind == TabKind::Table && tab.connection_id == Some(*connection_id) {
                            Some((tab.schema.clone(), tab.table.clone()))
                        } else {
                            None
                        }
                    });
                    let pins = self
                        .pinned_items
                        .get(connection_id)
                        .cloned()
                        .unwrap_or_default();
                    tables.sort_by_key(|(schema, name)| {
                        super::scripts::pin_order(schema, name, &pins)
                    });
                    views.sort_by_key(|(schema, name)| {
                        super::scripts::pin_order(schema, name, &pins)
                    });
                    triggers.sort_by_key(|(schema, name)| {
                        super::scripts::pin_order(schema, name, &pins)
                    });
                    sequences.sort_by_key(|(schema, name)| {
                        super::scripts::pin_order(schema, name, &pins)
                    });
                    let tables: Vec<_> = tables
                        .into_iter()
                        .map(|(schema, name)| {
                            let label = relation_label(&schema, &name, qualify);
                            (schema, name, label)
                        })
                        .collect();
                    let views: Vec<_> = views
                        .into_iter()
                        .map(|(schema, name)| {
                            let label = relation_label(&schema, &name, qualify);
                            (schema, name, label)
                        })
                        .collect();
                    let triggers: Vec<_> = triggers
                        .into_iter()
                        .map(|(schema, name)| {
                            let label = relation_label(&schema, &name, qualify);
                            (schema, name, label)
                        })
                        .collect();
                    let sequences: Vec<_> = sequences
                        .into_iter()
                        .map(|(schema, name)| {
                            let label = relation_label(&schema, &name, qualify);
                            (schema, name, label)
                        })
                        .collect();
                    let mut order = Vec::new();
                    for (schema, name, _) in &tables {
                        order.push(super::SidebarItem {
                            schema: schema.clone(),
                            name: name.clone(),
                            kind: RelationKind::Table,
                        });
                    }
                    for (schema, name, _) in &views {
                        order.push(super::SidebarItem {
                            schema: schema.clone(),
                            name: name.clone(),
                            kind: RelationKind::View,
                        });
                    }
                    for (schema, name, _) in &triggers {
                        order.push(super::SidebarItem {
                            schema: schema.clone(),
                            name: name.clone(),
                            kind: RelationKind::Trigger,
                        });
                    }
                    for (schema, name, _) in &sequences {
                        order.push(super::SidebarItem {
                            schema: schema.clone(),
                            name: name.clone(),
                            kind: RelationKind::Sequence,
                        });
                    }
                    // The highlighted row follows the active table tab. A multi-select
                    // (shift / command click) is left alone so bulk actions still see it.
                    if !searching {
                        if let Some((schema, name)) = &active {
                            if selection.len() <= 1
                                && !selection
                                    .first()
                                    .is_some_and(|item| item.same(schema, name))
                            {
                                let kind = if views.iter().any(|(s, n, _)| s == schema && n == name)
                                {
                                    RelationKind::View
                                } else {
                                    RelationKind::Table
                                };
                                selection = vec![super::SidebarItem {
                                    schema: schema.clone(),
                                    name: name.clone(),
                                    kind,
                                }];
                                anchor = Some((schema.clone(), name.clone()));
                            }
                        }
                    }
                    if searching {
                        tables_open = true;
                        views_open = true;
                    }
                    let mut nav_rows: Vec<(String, String)> = Vec::new();
                    let groups = self
                        .item_groups
                        .get(connection_id)
                        .cloned()
                        .unwrap_or_default();
                    let show_functions = self.kind_functions;
                    let show_tables = self.kind_tables;
                    let show_views = self.kind_views;
                    let show_triggers = self.kind_triggers;
                    let show_sequences = self.kind_sequences;
                    egui::ScrollArea::vertical()
                        .id_salt(("items", *connection_id))
                        .auto_shrink([false, false])
                        .show(&mut tree_ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            for name in &groups {
                                let key = format!("{connection_id}:{name}");
                                let open = !collapsed.contains(&key);
                                let now = group_header(ui, name, open);
                                if now != open {
                                    if now {
                                        collapsed.remove(&key);
                                    } else {
                                        collapsed.insert(key);
                                    }
                                }
                                if now {
                                    tree_child_faint(ui, "Empty", pal, 1);
                                }
                            }
                            if show_functions {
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
                            if show_tables {
                                tables_open = widgets::section_header(
                                    ui,
                                    ui.scope_id().with("tables"),
                                    "Tables",
                                    Icon::Table,
                                    tables_open,
                                );
                                if tables_open {
                                    if tables.is_empty() && load.is_empty() {
                                        tree_child_faint(ui, "No tables", pal, 1);
                                    }
                                    for (schema, name, label) in &tables {
                                        let keyboard_on =
                                            searching && nav_rows.len() == self.item_nav;
                                        paint_relation(
                                            ui,
                                            schema,
                                            name,
                                            label,
                                            RelationKind::Table,
                                            Icon::Table,
                                            &active,
                                            &pins,
                                            &order,
                                            engine,
                                            read_only,
                                            &mut selection,
                                            &mut anchor,
                                            &mut open_relation,
                                            &mut menu_action,
                                            1,
                                            searching,
                                            keyboard_on,
                                            keyboard_on && self.item_nav_follow,
                                        );
                                        nav_rows.push((schema.clone(), name.clone()));
                                    }
                                    if !load.is_empty() {
                                        ui.horizontal(|ui| {
                                            ui.add_space(tree_child_text_x(1));
                                            ui.spinner();
                                            ui.label(widgets::faint("Loading…", pal));
                                        });
                                    }
                                }
                            }
                            if show_views {
                                views_open = widgets::section_header(
                                    ui,
                                    ui.scope_id().with("views"),
                                    "Views",
                                    Icon::View,
                                    views_open,
                                );
                                if views_open {
                                    if views.is_empty() {
                                        tree_child_faint(ui, "No views", pal, 1);
                                    }
                                    for (schema, name, label) in &views {
                                        let keyboard_on =
                                            searching && nav_rows.len() == self.item_nav;
                                        paint_relation(
                                            ui,
                                            schema,
                                            name,
                                            label,
                                            RelationKind::View,
                                            Icon::View,
                                            &active,
                                            &pins,
                                            &order,
                                            engine,
                                            read_only,
                                            &mut selection,
                                            &mut anchor,
                                            &mut open_relation,
                                            &mut menu_action,
                                            1,
                                            searching,
                                            keyboard_on,
                                            keyboard_on && self.item_nav_follow,
                                        );
                                        nav_rows.push((schema.clone(), name.clone()));
                                    }
                                }
                            }
                            if show_triggers {
                                triggers_open = widgets::section_header(
                                    ui,
                                    ui.scope_id().with("triggers"),
                                    "Triggers",
                                    Icon::Play,
                                    triggers_open,
                                );
                                if triggers_open {
                                    if triggers.is_empty() {
                                        tree_child_faint(ui, "No triggers", pal, 1);
                                    }
                                    for (schema, name, label) in &triggers {
                                        let keyboard_on =
                                            searching && nav_rows.len() == self.item_nav;
                                        paint_relation(
                                            ui,
                                            schema,
                                            name,
                                            label,
                                            RelationKind::Trigger,
                                            Icon::Play,
                                            &active,
                                            &pins,
                                            &order,
                                            engine,
                                            read_only,
                                            &mut selection,
                                            &mut anchor,
                                            &mut open_relation,
                                            &mut menu_action,
                                            1,
                                            searching,
                                            keyboard_on,
                                            keyboard_on && self.item_nav_follow,
                                        );
                                        nav_rows.push((schema.clone(), name.clone()));
                                    }
                                }
                            }
                            if show_sequences {
                                sequences_open = widgets::section_header(
                                    ui,
                                    ui.scope_id().with("sequences"),
                                    "Sequences",
                                    Icon::ListArrow,
                                    sequences_open,
                                );
                                if sequences_open {
                                    if sequences.is_empty() {
                                        tree_child_faint(ui, "No sequences", pal, 1);
                                    }
                                    for (schema, name, label) in &sequences {
                                        let keyboard_on =
                                            searching && nav_rows.len() == self.item_nav;
                                        paint_relation(
                                            ui,
                                            schema,
                                            name,
                                            label,
                                            RelationKind::Sequence,
                                            Icon::ListArrow,
                                            &active,
                                            &pins,
                                            &order,
                                            engine,
                                            read_only,
                                            &mut selection,
                                            &mut anchor,
                                            &mut open_relation,
                                            &mut menu_action,
                                            1,
                                            searching,
                                            keyboard_on,
                                            keyboard_on && self.item_nav_follow,
                                        );
                                        nav_rows.push((schema.clone(), name.clone()));
                                    }
                                }
                            }
                            for schema in &snapshot {
                                if !schema_row_visible(
                                    engine,
                                    &schema.name,
                                    show_system,
                                    focus.as_deref(),
                                ) {
                                    continue;
                                }
                                if let Some(error) = &schema.error {
                                    widgets::error_banner(ui, error);
                                }
                            }
                        });
                    if nav_rows.is_empty() {
                        self.item_nav = 0;
                    } else if self.item_nav >= nav_rows.len() {
                        self.item_nav = nav_rows.len() - 1;
                    }
                    self.item_nav_len = nav_rows.len();
                    if nav_enter && searching {
                        if let Some((schema, name)) = nav_rows.get(self.item_nav).cloned() {
                            let kind = order
                                .iter()
                                .find(|item| item.same(&schema, &name))
                                .map(|item| item.kind)
                                .unwrap_or(RelationKind::Table);
                            selection = vec![super::SidebarItem {
                                schema: schema.clone(),
                                name: name.clone(),
                                kind,
                            }];
                            anchor = Some((schema.clone(), name.clone()));
                            open_relation = Some((schema, name));
                            self.item_filter.clear();
                            self.item_nav = 0;
                            self.item_nav_query.clear();
                            self.item_search_focused = false;
                            opened_from_search = true;
                        }
                    }
                }
            }
        }
        if opened_from_search {
            if let Some(response) = &search_response {
                response.surrender_focus();
            }
        }
        self.item_nav_follow = false;

        let mut commit_group = false;
        let mut cancel_group = false;
        let grab_group = self.focus_group_name;
        self.focus_group_name = false;
        if naming {
            let mut bar = ui.new_child(
                UiBuilder::new()
                    .max_rect(bottom)
                    .layout(Layout::top_down(egui::Align::Min)),
            );
            bar.horizontal(|ui| {
                let width = (ui.available_width() - 64.0).max(40.0);
                let response = ui
                    .allocate_ui_with_layout(
                        egui::vec2(width, 24.0),
                        Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.group_draft)
                                    .id(ui.make_persistent_id("new-group-name"))
                                    .hint_text("Group name")
                                    .desired_width(f32::INFINITY),
                            )
                        },
                    )
                    .inner;
                if grab_group {
                    response.request_focus();
                }
                if ui
                    .add(egui::Button::new(egui::RichText::new("Add").size(12.5)))
                    .clicked()
                {
                    commit_group = true;
                }
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    commit_group = true;
                }
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    cancel_group = true;
                }
            });
        }

        self.show_tables = tables_open;
        self.show_views = views_open;
        self.show_functions = functions_open;
        self.show_triggers = triggers_open;
        self.show_sequences = sequences_open;
        self.collapsed_item_groups = collapsed;
        if matches!(live, Some(ItemLive::Connected)) {
            self.sidebar_selected = selection;
            self.sidebar_anchor = anchor;
            self.sidebar_connection = connection_id;
        }
        if let Some(id) = connection_id {
            if reconnect {
                self.connect_id(id);
            }
            for schema in load {
                self.load_schema(id, &schema);
            }
            if let Some((schema, name)) = open_relation {
                let kind = self.sidebar_selected.first().map(|i| i.kind).unwrap_or(RelationKind::Table);
                match kind {
                    RelationKind::Trigger => {
                        if let Some(engine) = engine {
                            let sql = table_sql::trigger_def_sql(engine, &schema, &name).unwrap_or_else(|| {
                                format!("-- Trigger {schema}.{name}")
                            });
                            self.open_query(id, &format!("Trigger {name}"), &sql);
                        }
                    }
                    RelationKind::Sequence => {
                        if let Some(engine) = engine {
                            let sql = table_sql::sequence_list_sql(engine, &schema).unwrap_or_else(|| {
                                format!("-- Sequence {schema}.{name}")
                            });
                            self.open_query(id, &format!("Sequence {name}"), &sql);
                        }
                    }
                    _ => self.open_table(id, &schema, &name),
                }
            }
            self.apply_item_action(id, menu_action);
        }
        if cancel_group {
            self.naming_group = false;
            self.group_draft.clear();
        } else if commit_group {
            self.add_item_group();
        }
    }

    fn open_create(&mut self, kind: CreateKind) {
        let Some(id) = self.focus_id().filter(|id| self.is_connected(*id)) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        let Some(engine) = self.store.get(id).map(|config| config.engine) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        if kind == CreateKind::Function && !function_create_enabled(engine) {
            return;
        }
        let schema = self.template_schema(id);
        if kind == CreateKind::Table {
            self.open_table_designer(id, schema);
            return;
        }
        let sql = create_template(engine, kind, &schema);
        let title = match kind {
            CreateKind::Table => "New Table",
            CreateKind::View => "New View",
            CreateKind::Function => "New Function",
            CreateKind::Database => "New Database",
            CreateKind::Schema => "New Schema",
        };
        self.open_query(id, title, &sql);
    }

    fn template_schema(&self, connection_id: Uuid) -> String {
        if self.schema_focus_for == Some(connection_id) {
            if let Some(focus) = &self.schema_focus {
                if !focus.is_empty() {
                    return focus.clone();
                }
            }
        }
        if let Some(picked) = self.schema_picks.get(&connection_id) {
            if !picked.is_empty() {
                return picked.clone();
            }
        }
        if let Some(saved) = self.store.last_schema(connection_id) {
            if !saved.is_empty() {
                return saved.to_string();
            }
        }
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if tab.connection_id == Some(connection_id) && !tab.schema.is_empty() {
                return tab.schema.clone();
            }
        }
        if let Some(name) = self
            .live
            .get(&connection_id)
            .and_then(|conn| conn.schemas.first())
            .map(|schema| schema.name.clone())
            .filter(|name| !name.is_empty())
        {
            return name;
        }
        match self.store.get(connection_id).map(|config| config.engine) {
            Some(EngineKind::Postgres) => "public".into(),
            Some(EngineKind::Mysql) => self
                .store
                .get(connection_id)
                .map(|config| config.database.clone())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "database".into()),
            Some(EngineKind::SqlServer) => "dbo".into(),
            Some(EngineKind::Redis) => {
                let db = self
                    .store
                    .get(connection_id)
                    .map(|config| config.database.trim().to_string())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| "0".into());
                format!("db{db}")
            }
            _ => "main".into(),
        }
    }

    fn add_item_group(&mut self) {
        let name = self.group_draft.trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(id) = self.focus_id() else {
            self.push_toast("Connect to a database first.");
            return;
        };
        let groups = self.item_groups.entry(id).or_default();
        if !groups.iter().any(|existing| existing == &name) {
            groups.push(name);
        }
        self.group_draft.clear();
        self.naming_group = false;
    }

    fn sidebar_footer(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let pal = theme::palette(ui.visuals().dark_mode);
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, pal.separator));
        let connection_id = self.focus_id();
        let engine = connection_id.and_then(|id| self.store.get(id).map(|config| config.engine));
        let connected = connection_id.is_some_and(|id| self.is_connected(id));
        let schemas = connection_id
            .map(|id| self.picker_schemas(id))
            .unwrap_or_default();
        let (databases, active_database) = connection_id
            .and_then(|id| self.live.get(&id))
            .map(|live| (live.databases.clone(), live.active_database.clone()))
            .unwrap_or_default();
        let show_picker = engine.is_some_and(|engine| schema_picker_visible(engine, &schemas))
            || !databases.is_empty();
        let show_system_toggle = engine.is_some_and(system_schema_toggle);
        let schema_label = self.footer_schema_label(connection_id);
        let label = match active_database.as_deref().filter(|_| !databases.is_empty()) {
            Some(db) if !schema_label.is_empty() => format!("{db} / {schema_label}"),
            Some(db) => db.to_string(),
            None => schema_label.clone(),
        };
        let functions_on = engine.is_some_and(function_create_enabled);
        let mut show_system = self.show_system_schemas;
        let content = Rect::from_min_max(
            rect.min + egui::vec2(4.0, 10.0),
            rect.max - egui::vec2(4.0, 10.0),
        );

        let mut picked = None;
        let mut picked_db = None;
        let mut new_item = NewItem::None;
        let mut system_changed = false;
        {
            let mut bar = ui.new_child(
                UiBuilder::new()
                    .max_rect(content)
                    .layout(Layout::left_to_right(egui::Align::Center)),
            );
            bar.spacing_mut().item_spacing.x = 8.0;
            if show_picker {
                let button = schema_picker_button(&mut bar, &label, connected);
                let menu_width = button.rect.width().max(220.0);
                egui::Popup::menu(&button)
                    .align(egui::RectAlign::TOP_START)
                    .align_alternatives(&[egui::RectAlign::TOP_START, egui::RectAlign::TOP_END])
                    .gap(6.0)
                    .width(menu_width)
                    .show(|ui| {
                        ui.set_min_width(menu_width);
                        ui.set_max_width(menu_width.max(280.0));
                        ui.set_max_height(420.0);
                        egui::ScrollArea::vertical()
                            .id_salt("schema-picker-list")
                            .max_height(360.0)
                            .show(ui, |ui| {
                                if !databases.is_empty() {
                                    ui.label(widgets::faint("  Databases", pal));
                                    for db in &databases {
                                        let on = active_database.as_deref() == Some(db.as_str());
                                        if schema_menu_row(ui, db, on) && !on {
                                            picked_db = Some(db.clone());
                                        }
                                    }
                                    overflow_separator(ui);
                                    ui.label(widgets::faint("  Schemas", pal));
                                }
                                if schemas.is_empty() {
                                    ui.label(widgets::faint("No schemas", pal));
                                }
                                for name in &schemas {
                                    if schema_menu_row(ui, name, name == &schema_label) {
                                        picked = Some(name.clone());
                                    }
                                }
                                if engine.is_some_and(|e| e.is_sql() && e != EngineKind::Sqlite) {
                                    overflow_separator(ui);
                                    if menu_row(ui, "+ New Schema / Database…", true) {
                                        new_item = NewItem::Schema;
                                    }
                                }
                            });
                        if show_system_toggle {
                            overflow_separator(ui);
                            if ui
                                .checkbox(&mut show_system, "Show system schemas")
                                .changed()
                            {
                                system_changed = true;
                            }
                        }
                    });
            }
            let hits = new_item_control(&mut bar);
            if hits.plus {
                new_item = NewItem::Table;
            }
            egui::Popup::menu(&hits.menu)
                .align(egui::RectAlign::TOP_END)
                .align_alternatives(&[egui::RectAlign::TOP_START])
                .gap(6.0)
                .width(220.0)
                .show(|ui| {
                    ui.set_min_width(200.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if menu_row(ui, "Table", true) {
                        new_item = NewItem::Table;
                    }
                    if menu_row(ui, "View", true) {
                        new_item = NewItem::View;
                    }
                    if menu_row(ui, "Function/Procedure", functions_on) {
                        new_item = NewItem::Function;
                    }
                    if engine.is_some_and(|e| e.is_sql() && e != EngineKind::Sqlite) {
                        overflow_separator(ui);
                        if menu_row(ui, "Database", true) {
                            new_item = NewItem::Database;
                        }
                        if menu_row(ui, "Schema", true) {
                            new_item = NewItem::Schema;
                        }
                    }
                    overflow_separator(ui);
                    if menu_row(ui, "New Group", true) {
                        new_item = NewItem::Group;
                    }
                });
        }

        if system_changed {
            self.show_system_schemas = show_system;
            self.store.set_show_system_schemas(show_system);
            let _ = self.store.save();
        }
        if let Some(db) = picked_db {
            if let Some(id) = connection_id {
                self.switch_database(id, db);
            }
        }
        if let Some(name) = picked {
            if let Some(id) = connection_id {
                self.select_schema(id, name.clone());
                let word = engine.map(schema_noun).unwrap_or("schema");
                self.push_toast(format!("Using {word} {name}"));
            }
        }
        self.apply_new_item(new_item);
    }

    fn apply_new_item(&mut self, item: NewItem) {
        match item {
            NewItem::None => {}
            NewItem::Group => {
                if self.focus_id().is_some() {
                    self.naming_group = true;
                    self.group_draft.clear();
                    self.focus_group_name = true;
                } else {
                    self.push_toast("Connect to a database first.");
                }
            }
            NewItem::Table => self.open_create(CreateKind::Table),
            NewItem::View => self.open_create(CreateKind::View),
            NewItem::Function => self.open_create(CreateKind::Function),
            NewItem::Database => self.open_create(CreateKind::Database),
            NewItem::Schema => self.open_create(CreateKind::Schema),
        }
    }

    pub(super) fn adopt_connection_schema(&mut self, id: Uuid) {
        let schema = self.resolved_schema(id);
        self.select_schema(id, schema);
    }

    pub(super) fn reconcile_schema(&mut self, id: Uuid) {
        if let Some(current) = self.schema_picks.get(&id).cloned() {
            let exists = self
                .live
                .get(&id)
                .is_some_and(|live| live.schemas.iter().any(|schema| schema.name == current));
            if exists {
                return;
            }
        }
        let schema = self.resolved_schema(id);
        self.select_schema(id, schema);
    }

    pub(super) fn select_schema(&mut self, id: Uuid, schema: String) {
        if self.store.last_schema(id) != Some(schema.as_str()) {
            self.store.remember_schema(id, &schema);
            let _ = self.store.save();
        }
        self.schema_picks.insert(id, schema.clone());
        if self.focus_id() == Some(id) {
            self.schema_focus = Some(schema.clone());
            self.schema_focus_for = Some(id);
        }
        if self.is_connected(id) {
            self.load_schema(id, &schema);
            self.apply_session_schema(id, &schema);
        }
    }

    pub(super) fn sync_focused_schema(&mut self) {
        let Some(id) = self.focus_id() else {
            return;
        };
        if !self.is_connected(id) || self.schema_focus_for == Some(id) {
            return;
        }
        let schema = self
            .schema_picks
            .get(&id)
            .cloned()
            .or_else(|| self.store.last_schema(id).map(str::to_string))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.resolved_schema(id));
        self.schema_picks
            .entry(id)
            .or_insert_with(|| schema.clone());
        self.schema_focus = Some(schema);
        self.schema_focus_for = Some(id);
    }

    fn apply_session_schema(&mut self, id: Uuid, schema: &str) {
        let Some(engine) = self.store.get(id).map(|config| config.engine) else {
            return;
        };
        if let Ok(Some(sql)) = tablex_core::session_schema_sql(engine, schema) {
            self.log_on_connection(id, &sql);
        }
        self.engine.set_schema(id, schema);
    }

    pub(super) fn focused_schema_name(&self) -> Option<String> {
        let id = self.focus_id()?;
        self.schema_picks
            .get(&id)
            .cloned()
            .or_else(|| self.store.last_schema(id).map(str::to_string))
            .filter(|name| !name.is_empty())
    }

    fn footer_schema_label(&self, id: Option<Uuid>) -> String {
        let Some(id) = id else {
            return "schema".into();
        };
        if self.schema_focus_for == Some(id) && self.schema_focus.is_none() {
            return "All schemas".into();
        }
        if self.schema_focus_for == Some(id) {
            if let Some(name) = &self.schema_focus {
                if !name.is_empty() {
                    return name.clone();
                }
            }
        }
        self.schema_picks
            .get(&id)
            .cloned()
            .or_else(|| self.store.last_schema(id).map(str::to_string))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.resolved_schema(id))
    }

    fn picker_schemas(&self, id: Uuid) -> Vec<String> {
        let engine = self.store.get(id).map(|config| config.engine);
        let mut names = self
            .live
            .get(&id)
            .map(|live| {
                live.schemas
                    .iter()
                    .filter(|schema| {
                        engine
                            .map(|engine| {
                                self.show_system_schemas || !is_system_schema(engine, &schema.name)
                            })
                            .unwrap_or(true)
                    })
                    .map(|schema| schema.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let Some(current) = self.schema_picks.get(&id) {
            let listed = self
                .live
                .get(&id)
                .is_some_and(|live| live.schemas.iter().any(|schema| schema.name == *current));
            if listed && !names.iter().any(|name| name == current) {
                names.insert(0, current.clone());
            }
        }
        names
    }

    pub(super) fn resolved_schema(&self, id: Uuid) -> String {
        let engine = self.store.get(id).map(|config| config.engine);
        let config = self.store.get(id);
        let all: Vec<String> = self
            .live
            .get(&id)
            .map(|live| {
                live.schemas
                    .iter()
                    .map(|schema| schema.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let visible: Vec<String> = all
            .iter()
            .filter(|name| {
                engine
                    .map(|engine| self.show_system_schemas || !is_system_schema(engine, name))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        let remembered = self
            .schema_picks
            .get(&id)
            .cloned()
            .or_else(|| self.store.last_schema(id).map(str::to_string));
        if let Some(saved) = remembered {
            if all.is_empty() || all.iter().any(|name| name == &saved) {
                return saved;
            }
        }
        default_schema_name(engine, config, &visible)
    }

    fn queries_tab(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let mut create = false;
        let mut save_snippet = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().button_padding = egui::vec2(6.0, 4.0);
            let btn_w = ((ui.available_width() - 6.0) * 0.5).max(56.0);
            if ui
                .add_sized(
                    [btn_w, 26.0],
                    egui::Button::new(egui::RichText::new("New query").size(12.0)),
                )
                .clicked()
            {
                create = true;
            }
            if ui
                .add_sized(
                    [btn_w, 26.0],
                    egui::Button::new(egui::RichText::new("Save snippet").size(12.0)),
                )
                .clicked()
            {
                save_snippet = true;
            }
        });
        ui.add_space(6.0);
        let mut focus = None;
        let mut close = None;
        let mut open_snippet = None;
        let mut delete_snippet = None;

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

                ui.label(widgets::faint("OPEN TABS", pal));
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
                        let text_w = (ui.available_width() - 22.0).max(40.0);
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(text_w, 22.0), Sense::click());
                        if selected {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::ZERO, pal.selection);
                        } else if response.hovered() {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::ZERO, pal.hover);
                        }
                        let mut painter = ui.painter().clone();
                        painter.shrink_clip_rect(rect.shrink2(egui::vec2(4.0, 0.0)));
                        painter.text(
                            rect.left_center() + egui::vec2(4.0, 0.0),
                            Align2::LEFT_CENTER,
                            label,
                            theme::ui(12.5),
                            pal.text,
                        );
                        if response.clicked() {
                            focus = Some(index);
                        }
                        if widgets::icon_button(ui, Icon::Close, "Close query", false, 18.0)
                            .clicked()
                        {
                            close = Some(index);
                        }
                    });
                }

                ui.add_space(10.0);
                ui.label(widgets::faint("SAVED SNIPPETS", pal));
                let snippets = self.store.saved_queries().to_vec();
                if snippets.is_empty() {
                    ui.label(widgets::faint("No saved snippets yet.", pal));
                }
                for snippet in snippets {
                    let snippet_id = snippet.id;
                    let snippet_title = snippet.title.clone();
                    let snippet_sql = snippet.sql.clone();
                    ui.horizontal(|ui| {
                        let text_w = (ui.available_width() - 22.0).max(40.0);
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(text_w, 22.0), Sense::click());
                        if response.hovered() {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::ZERO, pal.hover);
                        }
                        let mut painter = ui.painter().clone();
                        painter.shrink_clip_rect(rect.shrink2(egui::vec2(4.0, 0.0)));
                        painter.text(
                            rect.left_center() + egui::vec2(4.0, 0.0),
                            Align2::LEFT_CENTER,
                            &snippet_title,
                            theme::ui(12.5),
                            pal.text,
                        );
                        if response.clicked() {
                            open_snippet = Some((snippet_title.clone(), snippet_sql));
                        }
                        if widgets::icon_button(ui, Icon::Close, "Delete snippet", false, 18.0)
                            .clicked()
                        {
                            delete_snippet = Some(snippet_id);
                        }
                    });
                }
            });

        if create {
            self.new_query();
        }
        if save_snippet {
            self.open_save_snippet();
        }
        if let Some((title, sql)) = open_snippet {
            if let Some(id) = self.focus_id().filter(|id| self.is_connected(*id)) {
                self.open_query(id, &title, &sql);
            } else {
                self.new_query();
                if let Some(tab) = self.tabs.last_mut() {
                    tab.sql = sql;
                    tab.title = title;
                }
            }
        }
        if let Some(id) = delete_snippet {
            self.store.remove_saved_query(id);
            let _ = self.store.save();
            self.push_toast("Deleted query snippet.");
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
        let entries: Vec<(String, String, bool)> = self
            .console
            .iter()
            .rev()
            .map(|entry| (entry.at.clone(), entry.sql.clone(), entry.failed))
            .collect();
        let mut clear_history = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !entries.is_empty(),
                    egui::Button::new(egui::RichText::new("Clear history").size(12.5)),
                )
                .clicked()
            {
                clear_history = true;
            }
        });
        ui.add_space(4.0);
        let mut open_sql = None;
        egui::ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if entries.is_empty() {
                    ui.label(widgets::faint("Statements you run are listed here.", pal));
                }
                for (at, sql, failed) in &entries {
                    let first = sql.lines().next().unwrap_or(sql);
                    let label = format!("{at}  {first}");
                    let width = ui.available_width();
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::click());
                    if response.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::ZERO, pal.hover);
                    }
                    let color = if *failed { pal.danger } else { pal.text };
                    let mut painter = ui.painter().clone();
                    painter.shrink_clip_rect(rect.shrink2(egui::vec2(4.0, 0.0)));
                    painter.text(
                        rect.left_center() + egui::vec2(4.0, 0.0),
                        Align2::LEFT_CENTER,
                        label,
                        theme::ui(12.0),
                        color,
                    );
                    if response.clicked() {
                        open_sql = Some(sql.clone());
                    }
                    response.on_hover_text(first);
                }
            });
        if clear_history {
            self.console.clear();
            self.store.clear_history();
            let _ = self.store.save();
            self.push_toast("Query history cleared.");
        }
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
        let footer_h = 24.0;
        let body = Rect::from_min_max(full.min, egui::pos2(full.max.x, full.max.y - footer_h));
        let footer = Rect::from_min_max(egui::pos2(full.min.x, body.max.y), full.max);
        ui.painter().hline(
            footer.x_range(),
            footer.top(),
            Stroke::new(1.0, pal.separator),
        );

        let connection_id = self.tabs.get(index).and_then(|tab| tab.connection_id);
        // (text, failed) — failed blocks render in the error color.
        let mut blocks: Vec<(String, bool)> = Vec::new();
        if let Some(id) = connection_id {
            if let Some(live) = self.live.get(&id) {
                for entry in &live.startup {
                    blocks.push((format_log_block(&entry.at, &entry.sql), entry.failed));
                }
            }
        }
        if let Some(tab) = self.tabs.get(index) {
            for entry in &tab.log {
                blocks.push((format_log_block(&entry.at, &entry.sql), entry.failed));
            }
        }
        let highlight = self.highlight_sql;
        let dark = ui.visuals().dark_mode;
        let tab_id = self.tabs.get(index).map(|tab| tab.id).unwrap_or(0);
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(body.shrink2(egui::vec2(10.0, 6.0)))
                .layout(Layout::top_down(egui::Align::Min)),
        );
        // Same as the grid: a wheel flick must not park the log in the empty
        // rubber-band region, which hides every statement until you scroll back.
        body_ui.spacing_mut().scroll.kinetic.rubber_band = false;
        let pane_id = self.panes.active_id();
        // Same id `ScrollArea` persists under, so we can see whether sticking
        // moved the offset after this frame's content was painted.
        let scroll_id = body_ui.make_persistent_id(("query-log", pane_id, tab_id));
        let offset_before = egui::scroll_area::State::load(body_ui.ctx(), scroll_id)
            .map(|state| state.clamped_offset().y)
            .unwrap_or(0.0);
        let output = ScrollArea::vertical()
            .id_salt(("query-log", pane_id, tab_id))
            .auto_shrink([false, false])
            // Stay pinned to the newest statement. Wheel, drag, and the bar
            // clear the stick until the user scrolls back to the end.
            .stick_to_bottom(true)
            .animated(false)
            .show(&mut body_ui, |ui| {
                if blocks.is_empty() {
                    let hint = match self.tabs.get(index).map(|tab| tab.kind) {
                        Some(TabKind::Table) => "SQL that loaded this table shows up here.",
                        _ => "Statements from this query show up here.",
                    };
                    ui.label(widgets::faint(hint, pal));
                } else {
                    ui.set_max_width(ui.available_width());
                    for (i, (text, failed)) in blocks.iter().enumerate() {
                        if i > 0 {
                            ui.add_space(10.0);
                        }
                        if *failed {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(text)
                                        .font(theme::mono(13.0))
                                        .color(pal.danger),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        } else if highlight {
                            let mut job = highlight::job(text, dark);
                            job.wrap.max_width = ui.available_width();
                            ui.add(egui::Label::new(job).wrap().selectable(true));
                        } else {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(text)
                                        .font(theme::mono(13.0))
                                        .color(pal.text),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        }
                    }
                }
            });
        // egui applies `stick_to_bottom` in `ScrollArea::end`, after this
        // frame already painted the old offset. When a new statement grows
        // the log and that moves the stuck offset, one more frame shows the
        // newest line while the pointer stays still. A log the user has
        // scrolled up does not move, so it is left where they put it.
        // Remember the height we already followed. Pixel-sized wrap changes
        // must not schedule a frame every frame.
        let after_y = output.state.clamped_offset().y;
        let content_h = output.content_size.y;
        let moved = (after_y - offset_before).abs() > 0.5;
        let mark_id = scroll_id.with("follow-bottom");
        let seen = ui
            .ctx()
            .data(|data| data.get_temp::<f32>(mark_id).unwrap_or(0.0));
        if seen - content_h > 40.0 {
            ui.ctx()
                .data_mut(|data| data.insert_temp(mark_id, content_h));
        } else if moved && content_h > seen + 0.5 {
            ui.ctx()
                .data_mut(|data| data.insert_temp(mark_id, content_h));
            ui.ctx().request_repaint();
        }

        let mut clear = false;
        let mut footer_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(footer.shrink2(egui::vec2(8.0, 1.0)))
                .id_salt(("log-footer", self.panes.active_id(), tab_id)),
        );
        footer_ui.horizontal(|ui| {
            if widgets::icon_button(ui, Icon::Trash, "Clear log", false, 20.0).clicked() {
                clear = true;
            }
        });
        if clear {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.log.clear();
            }
            if let Some(id) = connection_id {
                if let Some(live) = self.live.get_mut(&id) {
                    live.startup.clear();
                }
            }
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let redis = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.connection_id)
            .and_then(|id| self.store.get(id))
            .is_some_and(|config| config.engine.is_redis());
        if redis {
            self.redis_inspector(ui);
            return;
        }

        let rows = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| self.selected_rows.get(&tab.id).cloned())
            .unwrap_or_default();
        let fields = self.field_rows(&rows);
        let Some(mut fields) = fields else {
            let area = ui.available_rect_before_wrap();
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                "NO ROW SELECTED",
                theme::semi(13.0),
                pal.text_faint,
            );
            return;
        };

        let mut hide_null = self.hide_null_fields;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let filter_btn = 24.0;
            let search_w =
                (ui.available_width() - filter_btn - ui.spacing().item_spacing.x).max(40.0);
            ui.allocate_ui_with_layout(
                egui::vec2(search_w, 28.0),
                Layout::top_down(egui::Align::Min),
                |ui| {
                    widgets::search_field(ui, &mut self.field_filter, "Search for field...", false);
                },
            );
            let filter_button =
                widgets::icon_button(ui, Icon::Sliders, "Field options", false, filter_btn);
            egui::Popup::menu(&filter_button)
                .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
                .show(|ui| {
                    ui.set_min_width(180.0);
                    ui.checkbox(&mut hide_null, "Hide NULL fields");
                });
        });
        self.hide_null_fields = hide_null;
        ui.add_space(8.0);
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, pal.separator));
        ui.add_space(8.0);

        let filter = self.field_filter.trim().to_ascii_lowercase();
        let editable = self
            .tabs
            .get(self.active_tab)
            .is_some_and(|tab| tab.kind == TabKind::Table && tab.mode == TableMode::Data)
            && !self.read_only;
        let tab_id = self
            .tabs
            .get(self.active_tab)
            .map(|tab| tab.id)
            .unwrap_or(0);
        let focus_field = self.focus_field.clone();
        let mut clear_focus = false;
        let mut actions = Vec::new();
        let mut typed = Vec::new();
        egui::ScrollArea::vertical()
            .id_salt(("inspector-fields", tab_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut shown = 0;
                for field in &mut fields {
                    if hide_null && field.hidden_null {
                        continue;
                    }
                    if !filter.is_empty() && !field.name.to_ascii_lowercase().contains(&filter) {
                        continue;
                    }
                    shown += 1;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let ty = if field.type_name.is_empty() {
                            "—"
                        } else {
                            field.type_name.as_str()
                        };
                        let ty_w = 72.0;
                        let name_w = (ui.available_width() - ty_w).max(40.0);
                        ui.add_sized(
                            [name_w, 18.0],
                            egui::Label::new(
                                egui::RichText::new(&field.name).color(pal.text).size(12.0),
                            )
                            .truncate(),
                        );
                        ui.add_sized(
                            [ty_w, 18.0],
                            egui::Label::new(
                                egui::RichText::new(ty).color(pal.text_faint).size(11.0),
                            )
                            .truncate(),
                        );
                    });
                    let before = field.draft.clone();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let chevron_w = 22.0;
                        let width =
                            (ui.available_width() - chevron_w - ui.spacing().item_spacing.x)
                                .max(40.0);
                        if field.boolean {
                            let label = bool_field_label(field);
                            let (rect, response) =
                                ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::click());
                            let fill = if response.hovered() {
                                pal.hover
                            } else {
                                pal.input
                            };
                            ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
                            ui.painter().text(
                                rect.left_center() + egui::vec2(8.0, 0.0),
                                Align2::LEFT_CENTER,
                                &label,
                                theme::mono(13.0),
                                if label == "NULL" {
                                    pal.text_faint
                                } else {
                                    pal.text
                                },
                            );
                            if field.dirty {
                                ui.painter().rect_stroke(
                                    rect.expand(1.0),
                                    CornerRadius::ZERO,
                                    Stroke::new(1.0, pal.accent),
                                    StrokeKind::Inside,
                                );
                            }
                            let menu = widgets::icon_button(
                                ui,
                                Icon::ChevronDown,
                                "Value actions",
                                false,
                                22.0,
                            );
                            let anchor = rect;
                            if response.clicked() {
                                egui::Popup::open_id(
                                    ui.ctx(),
                                    egui::Popup::default_response_id(&menu),
                                );
                            }
                            let current = crate::value_menu::bool_token_of_text(&label);
                            let model = crate::value_menu::bool_menu(
                                field.nullable,
                                field.has_default,
                                editable,
                                current,
                            );
                            egui::Popup::menu(&menu)
                                .align(egui::RectAlign::BOTTOM_START)
                                .anchor(anchor)
                                .gap(4.0)
                                .width(crate::value_menu::BOOL_MENU_WIDTH)
                                .frame(crate::value_menu::bool_menu_frame(ui.style()))
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                                .show(|ui| {
                                    ui.set_min_width(crate::value_menu::BOOL_MENU_WIDTH - 8.0);
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    if let Some(entry) =
                                        crate::value_menu::show_bool_menu(ui, &model)
                                    {
                                        actions.push(FieldMenuAction {
                                            entry,
                                            name: field.name.clone(),
                                            index: field.index,
                                            draft: field.draft.clone(),
                                            copy: field.copy.clone(),
                                            type_name: field.type_name.clone(),
                                            anchor,
                                        });
                                    }
                                });
                        } else {
                            // INFINITY fills the allocated region without reporting a
                            // larger desired width back into the panel (growth loop).
                            let field_id =
                                ui.make_persistent_id(("row-field", tab_id, &field.name));
                            let punched =
                                crate::edit_keys::punch(ui.ctx(), field_id, &mut field.draft);
                            let response = ui
                                .allocate_ui_with_layout(
                                    egui::vec2(width, if field.multiline { 54.0 } else { 24.0 }),
                                    Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        let widget = if field.multiline {
                                            egui::TextEdit::multiline(&mut field.draft)
                                                .desired_rows(3)
                                        } else {
                                            egui::TextEdit::singleline(&mut field.draft)
                                        };
                                        ui.add(
                                            widget
                                                .font(theme::mono(13.0))
                                                .desired_width(f32::INFINITY)
                                                .hint_text(
                                                    egui::RichText::new(&field.hint)
                                                        .color(pal.text_faint)
                                                        .size(13.0),
                                                )
                                                .interactive(editable)
                                                .id(field_id),
                                        )
                                    },
                                )
                                .inner;
                            if focus_field
                                .as_ref()
                                .is_some_and(|(id, name)| *id == tab_id && name == &field.name)
                            {
                                response.request_focus();
                                clear_focus = true;
                            }
                            crate::edit_keys::finish(
                                ui.ctx(),
                                field_id,
                                response.has_focus(),
                                punched,
                            );
                            if field.dirty {
                                ui.painter().rect_stroke(
                                    response.rect.expand(1.0),
                                    CornerRadius::ZERO,
                                    Stroke::new(1.0, pal.accent),
                                    StrokeKind::Inside,
                                );
                            }
                            let menu = widgets::icon_button(
                                ui,
                                Icon::ChevronDown,
                                "Value actions",
                                false,
                                22.0,
                            );
                            let anchor = response.rect;
                            let model = sidebar_value_menu(&crate::value_menu::ValueMenuSpec {
                                type_name: &field.type_name,
                                nullable: field.nullable,
                                has_default: field.has_default,
                                editable,
                                foreign_key: None,
                            });
                            egui::Popup::menu(&menu)
                                .align(egui::RectAlign::BOTTOM_END)
                                .gap(2.0)
                                .width(crate::value_menu::MENU_WIDTH)
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                                .show(|ui| {
                                    ui.set_min_width(crate::value_menu::MENU_MIN_WIDTH);
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    if let Some(entry) =
                                        crate::value_menu::show_value_menu(ui, &model)
                                    {
                                        actions.push(FieldMenuAction {
                                            entry,
                                            name: field.name.clone(),
                                            index: field.index,
                                            draft: field.draft.clone(),
                                            copy: field.copy.clone(),
                                            type_name: field.type_name.clone(),
                                            anchor,
                                        });
                                    }
                                });
                        }
                    });
                    if field.draft != before {
                        typed.push((
                            field.name.clone(),
                            table_sql::PendingValue::Text(field.draft.clone()),
                        ));
                    }
                    ui.add_space(8.0);
                }
                if shown == 0 {
                    ui.label(widgets::faint("No matching fields.", pal));
                }
            });
        if clear_focus {
            self.focus_field = None;
        }
        let index = self.active_tab;
        let rows = rows.clone();
        let picker_row = rows.first().copied().unwrap_or(0);
        for action in actions {
            self.apply_field_menu(ui, tab_id, index, &rows, picker_row, action);
        }
        for (column, value) in typed {
            if !self.read_only {
                self.note_pane_edit(tab_id, &rows, &column, &value);
            }
            self.write_rows(index, &rows, &column, value);
        }
    }

    fn apply_field_menu(
        &mut self,
        ui: &egui::Ui,
        tab_id: u64,
        index: usize,
        rows: &[usize],
        picker_row: usize,
        action: FieldMenuAction,
    ) {
        use crate::value_menu::ValueMenuEntry;
        if let Some(value) = pending_for_entry(action.entry) {
            if !self.read_only {
                self.note_pane_edit(tab_id, rows, &action.name, &value);
            }
            self.write_rows(index, rows, &action.name, value);
            return;
        }
        match action.entry {
            ValueMenuEntry::ManualInput => {
                self.focus_field = Some((tab_id, action.name));
            }
            ValueMenuEntry::DatePicker => {
                let parts = temporal::parse_temporal(&action.draft, &action.type_name);
                self.date_picker = Some(temporal::DatePickerState {
                    tab_id,
                    row: picker_row,
                    column: action.index,
                    type_name: action.type_name,
                    parts,
                    anchor: action.anchor,
                });
            }
            ValueMenuEntry::JsonEditor => {
                self.field_editor = Some(super::FieldEditor {
                    tab_id,
                    row: picker_row,
                    column: action.name,
                    text: action.draft,
                    json_editor: true,
                    hex_view: false,
                });
            }
            ValueMenuEntry::Copy => {
                ui.ctx().copy_text(action.copy);
                self.push_toast("Copied.");
            }
            ValueMenuEntry::Paste => {
                let clipboard_text = super::edit_actions::read_clipboard(ui.ctx());
                if let Some(text) = clipboard_text {
                    let clean = if text.ends_with('\n') && !text[..text.len() - 1].contains('\n') {
                        text.trim_end_matches('\r').trim_end_matches('\n').to_string()
                    } else {
                        text
                    };
                    self.write_rows(index, rows, &action.name, table_sql::PendingValue::Text(clean));
                    self.push_toast("Pasted into cell.");
                } else {
                    self.push_toast("Clipboard is empty.");
                }
            }
            ValueMenuEntry::OpenEditor => {
                self.field_editor = Some(super::FieldEditor {
                    tab_id,
                    row: picker_row,
                    column: action.name,
                    text: action.draft,
                    json_editor: false,
                    hex_view: false,
                });
            }
            ValueMenuEntry::FollowForeignKey => {}
            ValueMenuEntry::Separator
            | ValueMenuEntry::Null
            | ValueMenuEntry::Empty
            | ValueMenuEntry::Default
            | ValueMenuEntry::Now
            | ValueMenuEntry::True
            | ValueMenuEntry::False
            | ValueMenuEntry::GenerateUuid => {}
        }
    }

    fn apply_cell_value_action(
        &mut self,
        ui: &egui::Ui,
        tab_id: u64,
        action: grid::CellValueAction,
        grid_edit: &mut Option<grid::GridEdit>,
    ) {
        use crate::value_menu::ValueMenuEntry;
        if let Some(value) = pending_for_entry(action.entry) {
            self.write_cell(tab_id, action.row, action.column, value);
            return;
        }
        match action.entry {
            ValueMenuEntry::ManualInput => {
                *grid_edit = Some(grid::GridEdit {
                    tab_id,
                    row: action.row,
                    column: action.column,
                    text: action.text,
                    focus: true,
                });
            }
            ValueMenuEntry::DatePicker => {
                let parts = temporal::parse_temporal(&action.text, &action.type_name);
                self.date_picker = Some(temporal::DatePickerState {
                    tab_id,
                    row: action.row,
                    column: action.column,
                    type_name: action.type_name,
                    parts,
                    anchor: action.anchor,
                });
            }
            ValueMenuEntry::JsonEditor | ValueMenuEntry::OpenEditor => {
                let json_editor = action.entry == ValueMenuEntry::JsonEditor;
                let column = self
                    .tabs
                    .iter()
                    .find(|tab| tab.id == tab_id)
                    .and_then(|tab| tab.result.as_ref())
                    .and_then(|set| set.columns.get(action.column))
                    .map(|column| column.name.clone())
                    .unwrap_or_default();
                if !column.is_empty() {
                    self.field_editor = Some(super::FieldEditor {
                        tab_id,
                        row: action.row,
                        column,
                        text: action.text,
                        json_editor,
                        hex_view: false,
                    });
                }
            }
            ValueMenuEntry::Copy => {
                ui.ctx().copy_text(action.copy_text);
                self.push_toast("Copied.");
            }
            ValueMenuEntry::Paste => {
                let clipboard_text = super::edit_actions::read_clipboard(ui.ctx());
                if let Some(text) = clipboard_text {
                    let clean = if text.ends_with('\n') && !text[..text.len() - 1].contains('\n') {
                        text.trim_end_matches('\r').trim_end_matches('\n').to_string()
                    } else {
                        text
                    };
                    self.write_cell(tab_id, action.row, action.column, table_sql::PendingValue::Text(clean));
                    self.push_toast("Pasted into cell.");
                } else {
                    self.push_toast("Clipboard is empty.");
                }
            }
            ValueMenuEntry::FollowForeignKey => {
                let tab_info = self.tabs.iter().find(|t| t.id == tab_id).map(|t| {
                    let col_name = t
                        .result
                        .as_ref()
                        .and_then(|r| r.columns.get(action.column))
                        .map(|c| c.name.as_str());
                    let fk = col_name
                        .and_then(|name| t.column_meta.get(name))
                        .and_then(|m| m.foreign_key.clone())
                        .or_else(|| t.column_meta.values().find_map(|m| m.foreign_key.clone()));
                    (t.connection_id, t.schema.clone(), fk)
                });
                if let Some((Some(conn_id), schema, Some(fk_str))) = tab_info {
                    // fk_str is e.g. "users(id)" or "other_schema.users(id)"
                    if let Some((target_tbl, target_col)) = fk_str.split_once('(') {
                        let target_tbl = target_tbl.trim();
                        let target_col = target_col.trim_end_matches(')').trim();
                        let cell_val = action.text.trim();
                        if !target_tbl.is_empty() && !cell_val.is_empty() {
                            let (target_schema, target_table) = if let Some((s, t)) = target_tbl.split_once('.') {
                                (s.to_string(), t.to_string())
                            } else {
                                (schema.clone(), target_tbl.to_string())
                            };
                            self.open_table(conn_id, &target_schema, &target_table);
                            // Apply filter on the opened table tab
                            if let Some(active_idx) = self.active_table_index() {
                                let fk_filters = vec![
                                    table_sql::RowFilter {
                                        on: true,
                                        column: target_col.to_string(),
                                        op: table_sql::FilterOp::Eq,
                                        value: cell_val.to_string(),
                                    }
                                ];
                                self.tabs[active_idx].filters = fk_filters.clone();
                                self.tabs[active_idx].applied_filters = fk_filters;
                                self.tabs[active_idx].offset = 0;
                                self.tabs[active_idx].filters_open = true;
                                self.reload_table(active_idx);
                                self.push_toast(format!("Jumped to {target_table} where {target_col} = {cell_val}"));
                            }
                        }
                    }
                }
            }
            ValueMenuEntry::Separator
            | ValueMenuEntry::Null
            | ValueMenuEntry::Empty
            | ValueMenuEntry::Default
            | ValueMenuEntry::Now
            | ValueMenuEntry::True
            | ValueMenuEntry::False
            | ValueMenuEntry::GenerateUuid => {}
        }
    }

    fn redis_inspector(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        ui.label(egui::RichText::new("Redis key").color(pal.text).size(13.0));
        ui.add_space(6.0);
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, pal.separator));
        ui.add_space(8.0);

        let tab = self.tabs.get(self.active_tab);
        let Some(tab) = tab else {
            ui.label(widgets::faint("No key selected", pal));
            return;
        };
        let tab_id = tab.id;
        let connection_id = tab.connection_id;
        let rows = self.selected_rows.get(&tab_id).cloned().unwrap_or_default();
        let Some(row_index) = rows.first().copied() else {
            ui.label(widgets::faint("Select a key in the grid.", pal));
            return;
        };
        let Some(result) = tab.result.as_ref() else {
            ui.label(widgets::faint("No keys loaded.", pal));
            return;
        };
        let Some(row) = result.rows.get(row_index) else {
            ui.label(widgets::faint("No key selected", pal));
            return;
        };
        let cell = |name: &str| -> String {
            result
                .columns
                .iter()
                .position(|column| column.name.eq_ignore_ascii_case(name))
                .and_then(|index| row.get(index))
                .map(|cell| match cell {
                    CellValue::Text(text) => text.clone(),
                    CellValue::Null => String::new(),
                })
                .unwrap_or_default()
        };
        let key = cell("key");
        let type_name = cell("type");
        let ttl = cell("ttl");
        let preview = cell("preview");
        if key.is_empty() {
            ui.label(widgets::faint("Select a key in the grid.", pal));
            return;
        }

        let needs_reset = self
            .redis_draft
            .as_ref()
            .is_none_or(|draft| draft.tab_id != tab_id || draft.key != key);
        if needs_reset {
            let (body, readonly) = redis_initial_body(&type_name, &preview);
            self.redis_draft = Some(super::RedisKeyDraft {
                tab_id,
                key: key.clone(),
                type_name: type_name.clone(),
                ttl: ttl.clone(),
                body,
                readonly,
                dirty: false,
            });
        }

        let mut load_cmd = None;
        let mut commit_cmd = None;
        let editable = !self.read_only;
        if let Some(draft) = self.redis_draft.as_mut() {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Key").color(pal.text_muted).size(12.0));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&draft.key)
                            .color(pal.text)
                            .monospace()
                            .size(12.5),
                    )
                    .truncate(),
                );
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Type").color(pal.text_muted).size(12.0));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&draft.type_name)
                            .color(pal.text)
                            .size(12.5),
                    )
                    .truncate(),
                );
                ui.add_space(12.0);
                ui.label(egui::RichText::new("TTL").color(pal.text_muted).size(12.0));
                ui.label(egui::RichText::new(&draft.ttl).color(pal.text).size(12.5));
            });
            ui.add_space(8.0);
            let hint = match draft.type_name.as_str() {
                "string" => "String value",
                "hash" => "field\\tvalue per line",
                "list" | "set" => "one member per line",
                "zset" => "member\\tscore per line",
                "stream" => "Stream entries are read-only",
                _ => "Value",
            };
            ui.add(
                egui::Label::new(egui::RichText::new(hint).color(pal.text_faint).size(11.0))
                    .truncate(),
            );
            let before = draft.body.clone();
            let edit_w = ui.available_width();
            let response = ui
                .allocate_ui_with_layout(
                    egui::vec2(edit_w, 12.0 * 18.0),
                    Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut draft.body)
                                .desired_rows(12)
                                .desired_width(f32::INFINITY)
                                .font(theme::mono(12.5))
                                .interactive(editable && !draft.readonly),
                        )
                    },
                )
                .inner;
            if draft.body != before {
                draft.dirty = true;
            }
            if draft.dirty {
                ui.painter().rect_stroke(
                    response.rect.expand(1.0),
                    CornerRadius::ZERO,
                    Stroke::new(1.0, pal.accent),
                    StrokeKind::Inside,
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if !matches!(draft.type_name.as_str(), "string" | "stream")
                    && ui.button("Load value").clicked()
                {
                    load_cmd = Some(redis_load_command(&draft.type_name, &draft.key));
                }
                if editable
                    && !draft.readonly
                    && draft.dirty
                    && ui.add_enabled(true, egui::Button::new("Commit")).clicked()
                {
                    commit_cmd = redis_commit_commands(&draft.type_name, &draft.key, &draft.body);
                }
            });
        }

        if let (Some(connection_id), Some(cmd)) = (connection_id, load_cmd) {
            let request = self.alloc_request();
            self.note_table_sql(self.active_tab, &cmd);
            self.side_queries.insert(
                request,
                super::SideQuery {
                    connection_id,
                    kind: super::SideKind::RedisLoad,
                },
            );
            self.engine
                .execute(request, connection_id, cmd, QUERY_ROW_CAP);
            self.status = "Loading Redis value…".into();
            self.request_tick();
        }
        if let (Some(connection_id), Some(cmds)) = (connection_id, commit_cmd) {
            for cmd in cmds {
                let request = self.alloc_request();
                self.note_table_sql(self.active_tab, &cmd);
                self.engine.execute(request, connection_id, cmd, 1);
            }
            if let Some(draft) = self.redis_draft.as_mut() {
                draft.dirty = false;
            }
            self.status = "Redis key updated.".into();
            self.push_toast("Redis key updated.");
            self.request_tick();
        }
    }

    fn field_rows(&self, rows: &[usize]) -> Option<Vec<FieldRow>> {
        if rows.is_empty() {
            return None;
        }
        let tab = self.tabs.get(self.active_tab)?;
        let result = tab.result.as_ref()?;
        let base = result.rows.len();
        let mut fields = Vec::new();
        for (col, column) in result.columns.iter().enumerate() {
            let mut values = Vec::new();
            let mut any_null = true;
            for row in rows {
                let (cell, pending) = if *row >= base {
                    let map = tab.pending_inserts.get(*row - base);
                    let pending = map.and_then(|cells| cells.get(&column.name)).cloned();
                    (CellValue::Null, pending)
                } else {
                    let cell = result
                        .rows
                        .get(*row)
                        .and_then(|cells| cells.get(col))
                        .cloned()
                        .unwrap_or(CellValue::Null);
                    let pending = tab
                        .pending
                        .get(row)
                        .and_then(|cells| cells.get(&column.name))
                        .cloned();
                    (cell, pending)
                };
                let value = pending.unwrap_or_else(|| table_sql::cell_pending(&cell));
                any_null &= matches!(value, table_sql::PendingValue::Null);
                values.push(value);
            }
            let agreed = table_sql::consensus(&values);
            let live = self.grid_edit.as_ref().filter(|edit| {
                edit.tab_id == tab.id && edit.column == col && rows.contains(&edit.row)
            });
            let (draft, hint, copy, mut dirty) = match agreed {
                Some(table_sql::Consensus::Same(value)) => {
                    let dirty = rows
                        .iter()
                        .any(|row| field_is_dirty(tab, base, *row, &column.name));
                    let copy = match &value {
                        table_sql::PendingValue::Null => "NULL".into(),
                        other => table_sql::pending_display(other),
                    };
                    let hint = match &value {
                        table_sql::PendingValue::Null => "NULL".to_string(),
                        _ => String::new(),
                    };
                    (table_sql::pending_display(&value), hint, copy, dirty)
                }
                Some(table_sql::Consensus::Multiple) | None => (
                    String::new(),
                    "(multiple values)".into(),
                    "(multiple values)".into(),
                    rows.iter()
                        .any(|row| field_is_dirty(tab, base, *row, &column.name)),
                ),
            };
            let draft = if let Some(edit) = live {
                dirty = true;
                edit.text.clone()
            } else {
                draft
            };
            let multiline =
                draft.chars().count() > 48 || draft.contains('\n') || draft.contains("://");
            let meta = tab
                .column_meta
                .get(&column.name)
                .cloned()
                .unwrap_or_default();
            let boolean = meta.boolean || crate::value_menu::is_bool_column(&column.type_name);
            fields.push(FieldRow {
                name: column.name.clone(),
                type_name: column.type_name.clone(),
                index: col,
                draft,
                hint,
                copy,
                dirty,
                multiline,
                nullable: meta.nullable,
                has_default: meta.has_default,
                hidden_null: any_null,
                boolean,
            });
        }
        Some(fields)
    }

    fn show_field_editor(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.field_editor.clone() else {
            return;
        };
        let pal = theme::palette(ctx.theme() == egui::Theme::Dark);
        let mut text = editor.text.clone();
        let editor_key = (editor.tab_id, editor.column.clone());
        let mut apply = false;
        let mut close = false;
        let editable = !self.read_only;
        let title = if editor.json_editor {
            format!("JSON Viewer & Editor — {}", editor.column)
        } else {
            format!("Content Viewer & Editor — {}", editor.column)
        };
        egui::Window::new(title)
            .id(egui::Id::unique("field-editor"))
            .collapsible(false)
            .resizable(true)
            .default_width(580.0)
            .min_width(400.0)
            .max_width(960.0)
            .default_height(440.0)
            .min_height(320.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let mut switch_hex = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui.selectable_label(!editor.hex_view, "Text / JSON").clicked() {
                        switch_hex = Some(false);
                    }
                    if ui.selectable_label(editor.hex_view, "Hex Dump").clicked() {
                        switch_hex = Some(true);
                    }
                    ui.separator();
                    if !editor.hex_view {
                        if ui.button("Format JSON").clicked() {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                                if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                                    text = pretty;
                                }
                            }
                        }
                        if ui.button("Minify JSON").clicked() {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                                if let Ok(compact) = serde_json::to_string(&val) {
                                    text = compact;
                                }
                            }
                        }
                    }
                    if ui.button("Copy").clicked() {
                        if editor.hex_view {
                            let raw = decode_hex_dump_bytes(&text);
                            ui.ctx().copy_text(format_hex_dump(&raw));
                        } else {
                            ui.ctx().copy_text(text.clone());
                        }
                    }
                    if !editor.hex_view {
                        let is_json = serde_json::from_str::<serde_json::Value>(&text).is_ok();
                        if is_json && !text.trim().is_empty() {
                            ui.label(
                                egui::RichText::new("✓ Valid JSON")
                                    .color(theme::hex(0x2e7d32))
                                    .size(11.5),
                            );
                        }
                    }
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} chars · {} bytes",
                                text.chars().count(),
                                text.len()
                            ))
                            .color(pal.text_muted)
                            .size(11.5),
                        );
                    });
                });
                if let Some(h) = switch_hex {
                    if let Some(slot) = &mut self.field_editor {
                        slot.hex_view = h;
                    }
                }
                ui.add_space(4.0);

                if editor.hex_view {
                    let raw = decode_hex_dump_bytes(&text);
                    let hex_string = format_hex_dump(&raw);
                    egui::ScrollArea::vertical()
                        .max_height(280.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut hex_string.as_str())
                                    .desired_width(ui.available_width())
                                    .font(theme::mono(12.5))
                                    .interactive(false),
                            );
                        });
                } else {
                    let is_image = text.starts_with("data:image/")
                        || (text.starts_with("http")
                            && (text.ends_with(".png")
                                || text.ends_with(".jpg")
                                || text.ends_with(".svg")
                                || text.ends_with(".webp")));
                    if is_image {
                        ui.collapsing("🖼 Image Preview", |ui| {
                            ui.add(egui::Image::new(&text).max_height(200.0));
                        });
                        ui.add_space(4.0);
                    }

                    let id = ui.make_persistent_id(("field-editor-body", editor_key.0, &editor_key.1));
                    let punched = crate::edit_keys::punch(ui.ctx(), id, &mut text);
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .id(id)
                            .desired_rows(16)
                            .desired_width(ui.available_width())
                            .font(theme::mono(13.0))
                            .interactive(editable),
                    );
                    crate::edit_keys::finish(ui.ctx(), id, response.has_focus(), punched);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(editable, egui::Button::new("Apply"))
                        .clicked()
                    {
                        apply = true;
                    }
                });
            });
        if let Some(slot) = &mut self.field_editor {
            slot.text = text.clone();
        }
        if apply {
            let selected = self
                .selected_rows
                .get(&editor.tab_id)
                .cloned()
                .unwrap_or_default();
            let rows = field_editor_rows(editor.row, &selected);
            if let Some(index) = self.tabs.iter().position(|tab| tab.id == editor.tab_id) {
                self.write_rows(
                    index,
                    &rows,
                    &editor.column,
                    table_sql::PendingValue::Text(text),
                );
            }
            self.field_editor = None;
        } else if close {
            self.field_editor = None;
        }
    }

    fn main_area(&mut self, ui: &mut egui::Ui) {
        if let Some(idx) = self.pane_close_after.take() {
            self.close_pane_at(idx);
        }
        self.panes
            .collapse_empty(&mut self.tabs, &mut self.active_tab);
        if self.panes.len() <= 1 {
            let pane_id = self.panes.active_id();
            let tab_id = self
                .tabs
                .get(self.active_tab)
                .map(|tab| tab.id)
                .unwrap_or(0);
            ui.push_id(("pane", pane_id, tab_id), |ui| self.paint_pane_body(ui));
            if let Some(idx) = self.pane_close_after.take() {
                self.close_pane_at(idx);
                ui.ctx().request_repaint();
            }
            return;
        }
        let full = ui.available_rect_before_wrap();
        let count = self.panes.len();
        let axis = self.panes.axis;
        let saved = self.panes.active();
        let mut clicked = None;
        for index in 0..count {
            let rect = super::panes::pane_rect(full, count, index, 1.0, axis);
            self.panes
                .focus(index, &mut self.tabs, &mut self.active_tab);
            let pane_id = self.panes.active_id();
            let tab_id = self
                .tabs
                .get(self.active_tab)
                .map(|tab| tab.id)
                .unwrap_or(0);
            // Pane id and tab id salt every widget painted in this child, including
            // Areas, ScrollAreas, and grids that only add their own relative salt.
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .id_salt(("pane", pane_id, tab_id)),
            );
            child.set_clip_rect(rect);
            self.paint_pane_body(&mut child);
            if ui.input(|input| input.pointer.primary_clicked()) {
                if let Some(pos) = ui.input(|input| input.pointer.interact_pos()) {
                    if rect.contains(pos) {
                        clicked = Some(index);
                    }
                }
            }
            if self.pane_close_after.is_some() {
                break;
            }
        }
        if let Some(idx) = self.pane_close_after.take() {
            self.close_pane_at(idx);
            ui.ctx().request_repaint();
            return;
        }
        let focus = self
            .pane_focus_after
            .take()
            .or(clicked)
            .unwrap_or(saved)
            .min(self.panes.len().saturating_sub(1));
        self.panes
            .focus(focus, &mut self.tabs, &mut self.active_tab);
        let pal = theme::palette(ui.visuals().dark_mode);
        for index in 0..self.panes.len() {
            let rect = super::panes::pane_rect(full, self.panes.len(), index, 1.0, axis);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.separator),
                StrokeKind::Inside,
            );
        }
    }

    fn paint_pane_body(&mut self, ui: &mut egui::Ui) {
        // Keep tab_strip flush with query_view / table_view (no 4 pt vertical gap).
        ui.spacing_mut().item_spacing.y = 0.0;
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
            TabKind::Diagram => self.diagram_view(ui, index),
        }
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        if self.tabs.is_empty() {
            return;
        }
        let width = ui.available_width();
        let height = 36.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.sidebar);
        let strip_rect = Rect::from_min_max(
            egui::pos2(rect.min.x + 6.0, rect.min.y + 4.0),
            egui::pos2(rect.max.x - 6.0, rect.max.y - 4.0),
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(strip_rect)
                .id_salt(("tab-strip", self.panes.active_id())),
        );
        let mut close = None;
        let mut close_others = None;
        let mut close_right = None;
        let mut close_all = false;
        let mut split = false;
        let mut close_pane = false;
        let has_splits = self.panes.len() > 1;
        child.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            const ACTION_BTN: f32 = 26.0;
            let tab_h = strip_rect.height();
            let spacing = ui.spacing().item_spacing.x;
            let actions_w = if has_splits {
                2.0 * ACTION_BTN + spacing
            } else {
                ACTION_BTN
            };
            let count = self.tabs.len().max(1) as f32;
            let inter_tab_gaps = (count - 1.0).max(0.0) * spacing;
            let tabs_w = (ui.available_width() - actions_w - spacing - inter_tab_gaps).max(40.0);
            let tab_w = (tabs_w / count).max(28.0);
            let tab_radius = CornerRadius::same(4);
            for index in 0..self.tabs.len() {
                let selected = index == self.active_tab;
                let env = self.tabs[index]
                    .connection_id
                    .and_then(|id| self.store.get(id))
                    .map(|c| c.environment)
                    .unwrap_or(tablex_core::Environment::Local);
                let title = if self.tabs[index].loading {
                    format!("{} …", self.tabs[index].title)
                } else if env == tablex_core::Environment::Production {
                    format!("[PROD] {}", self.tabs[index].title)
                } else {
                    self.tabs[index].title.clone()
                };
                let (tab_rect, response) =
                    ui.allocate_exact_size(egui::vec2(tab_w, tab_h), Sense::click());
                let pointer = ui.input(|i| i.pointer.hover_pos());
                let pointer_in_tab = pointer.is_some_and(|pos| tab_rect.contains(pos));
                let fill = if selected {
                    pal.canvas
                } else if pointer_in_tab {
                    pal.hover
                } else {
                    pal.chrome
                };
                let draw_rect = tab_rect;
                ui.painter().rect_filled(draw_rect, tab_radius, fill);

                if selected {
                    ui.painter().rect_stroke(
                        draw_rect,
                        tab_radius,
                        Stroke::new(1.0, pal.separator),
                        StrokeKind::Inside,
                    );
                }

                let show_close = pointer_in_tab || selected;
                let text_rect = if show_close {
                    Rect::from_min_max(
                        egui::pos2(draw_rect.left() + 10.0, draw_rect.top() + 2.0),
                        egui::pos2(draw_rect.right() - 24.0, draw_rect.bottom() - 2.0),
                    )
                } else {
                    draw_rect.shrink2(egui::vec2(10.0, 2.0))
                };
                let has_dot = env != tablex_core::Environment::Local;
                let font = if selected {
                    theme::semi(12.5)
                } else {
                    theme::ui(12.5)
                };
                let text_color = if selected { pal.text } else { pal.text_muted };
                let galley = ui.painter().layout_no_wrap(title, font, text_color);
                let dot_gap = if has_dot { 14.0 } else { 0.0 };
                let content_w = (dot_gap + galley.size().x).min(text_rect.width().max(0.0));
                let start_x = (text_rect.center().x - content_w * 0.5).max(text_rect.left());
                let mut text_painter = ui.painter().clone();
                text_painter.shrink_clip_rect(text_rect);
                if has_dot {
                    let dot_color = theme::environment_color(env, ui.visuals().dark_mode);
                    let dot_color = if selected {
                        dot_color
                    } else {
                        dot_color.linear_multiply(0.65)
                    };
                    text_painter.circle_filled(
                        egui::pos2(start_x + 3.5, text_rect.center().y),
                        3.5,
                        dot_color,
                    );
                }
                let text_pos = egui::pos2(
                    start_x + dot_gap,
                    text_rect.center().y - galley.size().y * 0.5,
                );
                text_painter.galley(text_pos, galley, text_color);

                let mut close_clicked = false;
                if show_close {
                    let close_rect = Rect::from_center_size(
                        egui::pos2(draw_rect.right() - 13.0, draw_rect.center().y),
                        egui::vec2(16.0, 16.0),
                    );
                    let mut close_hit = ui
                        .interact(
                            close_rect,
                            ui.scope_id()
                                .with(("tab-close", self.panes.active_id(), index)),
                            Sense::click(),
                        )
                        .on_hover_text("Close tab");
                    let close_hovered = close_hit.hovered();
                    if close_hovered {
                        close_hit = close_hit.on_hover_cursor(egui::CursorIcon::PointingHand);
                    }
                    let color = if close_hovered {
                        pal.text
                    } else if selected {
                        pal.text_muted
                    } else {
                        pal.text_faint
                    };
                    icons::paint(ui.painter(), close_rect, Icon::Close, color);
                    if close_hit.clicked() {
                        close_clicked = true;
                        close = Some(index);
                    }
                }
                if response.clicked() && !close_clicked {
                    self.active_tab = index;
                }
                if response.middle_clicked() {
                    close = Some(index);
                }
                let tab_count = self.tabs.len();
                egui::Popup::context_menu(&response).show(|ui| {
                    if ui.button("Close Tab").clicked() {
                        close = Some(index);
                        ui.close();
                    }
                    if ui
                        .add_enabled(tab_count > 1, egui::Button::new("Close Other Tabs"))
                        .clicked()
                    {
                        close_others = Some(index);
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            index + 1 < tab_count,
                            egui::Button::new("Close Tabs to the Right"),
                        )
                        .clicked()
                    {
                        close_right = Some(index);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Close All Tabs").clicked() {
                        close_all = true;
                        ui.close();
                    }
                });
            }
            if widgets::icon_button(ui, Icon::Split, "Split pane right", false, ACTION_BTN)
                .clicked()
            {
                split = true;
            }
            if has_splits
                && widgets::icon_button(
                    ui,
                    Icon::Close,
                    "Close this split pane",
                    false,
                    ACTION_BTN,
                )
                .clicked()
            {
                close_pane = true;
            }
        });
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            Stroke::new(1.0, pal.separator),
        );
        if split {
            self.apply_menu(super::menu::MenuAction::SplitRight);
        }
        if close_pane {
            self.pane_close_after = Some(self.panes.active());
        }
        if close_all {
            self.close_all_tabs();
        } else if let Some(keep) = close_others {
            self.close_other_tabs(keep);
        } else if let Some(index) = close_right {
            self.close_tabs_to_right(index);
        } else if let Some(index) = close {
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
        let page_h = if self.tabs[index].pages.len() > 1 {
            30.0
        } else {
            0.0
        };
        let sql_params = super::query_pages::extract_sql_parameters(&self.tabs[index].sql);
        let params_h = if !sql_params.is_empty() { 32.0 } else { 0.0 };
        let split_h = 5.0;
        let ratio = self.editor_ratio;
        let editor_h = (avail.height() * ratio)
            .clamp(160.0, (avail.height() - strip_h - params_h - 140.0).max(160.0));
        let editor_rect = Rect::from_min_size(avail.min, egui::vec2(avail.width(), editor_h));
        let splitter = Rect::from_min_size(
            egui::pos2(avail.min.x, editor_rect.max.y),
            egui::vec2(avail.width(), split_h),
        );
        let params_rect = Rect::from_min_size(
            egui::pos2(avail.min.x, splitter.max.y),
            egui::vec2(avail.width(), params_h),
        );
        let strip = Rect::from_min_size(
            egui::pos2(avail.min.x, params_rect.max.y),
            egui::vec2(avail.width(), strip_h),
        );
        let pages = Rect::from_min_size(
            egui::pos2(avail.min.x, strip.max.y),
            egui::vec2(avail.width(), page_h),
        );
        let lower = Rect::from_min_max(egui::pos2(avail.min.x, pages.max.y), avail.max);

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

        if params_h > 0.0 {
            let mut child = ui.new_child(UiBuilder::new().max_rect(params_rect));
            let r = child.max_rect();
            child
                .painter()
                .rect_filled(r, CornerRadius::ZERO, pal.chrome);
            child
                .painter()
                .hline(r.x_range(), r.bottom(), Stroke::new(1.0, pal.separator));
            egui::ScrollArea::horizontal()
                .id_salt(("query-params-scroll", tab_id))
                .auto_shrink([false, false])
                .show(&mut child, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(
                            egui::RichText::new("PARAMS:")
                                .color(pal.text_muted)
                                .size(11.0)
                                .strong(),
                        );
                        for param in &sql_params {
                            ui.label(
                                egui::RichText::new(format!(":{param}"))
                                .color(pal.accent)
                                .size(12.0)
                                .monospace(),
                            );
                            let val = self.tabs[index]
                                .query_params
                                .entry(param.clone())
                                .or_default();
                            ui.add(egui::TextEdit::singleline(val).desired_width(110.0));
                        }
                    });
                });
        }

        {
            let mut child = ui.new_child(UiBuilder::new().max_rect(strip));
            self.query_strip(&mut child, index);
        }
        if page_h > 0.0 {
            let mut child = ui.new_child(UiBuilder::new().max_rect(pages));
            self.query_page_strip(&mut child, index);
        }

        let has_rows = self.tabs[index]
            .result
            .as_ref()
            .is_some_and(|set| !set.columns.is_empty());
        let error = self.tabs[index].error.clone();
        let loading = self.tabs[index].loading;
        let selected = self.selected_rows.get(&tab_id).cloned().unwrap_or_default();
        let anchor = self.selection_anchor.get(&tab_id).copied().unwrap_or(0);

        let show_results = self.show_results && has_rows;
        if show_results {
            let grid_rect = lower;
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
            let mut new_sel = selected.clone();
            let mut new_anchor = anchor;
            let mut value_action = None;
            let mut row_action = None;
            if let Some(result) = self.tabs[index].result.as_ref() {
                let pane_id = self.panes.active_id();
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(grid_body)
                        .layout(Layout::top_down(egui::Align::Min))
                        .id_salt(("grid", pane_id, tab_id)),
                );
                child.shrink_clip_rect(grid_body);
                let output = grid::data_grid(
                    &mut child,
                    tab_id,
                    result,
                    &selected,
                    anchor,
                    None,
                    &std::collections::HashSet::new(),
                    &std::collections::HashMap::new(),
                    None,
                    false,
                    &[],
                    true,
                    &[],
                    &std::collections::HashSet::new(),
                    self.encoding_focus
                        .and_then(|(id, row, col)| (id == tab_id).then_some((row, col))),
                );
                value_action = output.value_action;
                row_action = output.row_action;
                new_sel = output.selected;
                new_anchor = output.anchor;
                self.note_clicked_cell(tab_id, output.clicked_cell);
            }
            if let Some(action) = value_action {
                let mut ignored = None;
                self.apply_cell_value_action(ui, tab_id, action, &mut ignored);
            }
            if new_sel != selected {
                if new_sel.is_empty() {
                    self.selected_rows.remove(&tab_id);
                    self.selection_anchor.remove(&tab_id);
                } else {
                    self.selected_rows.insert(tab_id, new_sel);
                    self.selection_anchor.insert(tab_id, new_anchor);
                }
            }
            if let Some(action) = row_action {
                self.apply_row_context_action(action);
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
            if error.is_none() && !loading {
                let message = self.tabs[index].message.clone();
                if !message.is_empty() {
                    let mut note = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
                        egui::pos2(lower.min.x, lower.min.y + banner_h),
                        egui::vec2(lower.width(), 28.0),
                    )));
                    note.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(message)
                                .color(pal.text_muted)
                                .size(12.5),
                        );
                    });
                }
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
        let tab_id = self.tabs[index].id;
        let selected_rows = self.selected_rows.get(&tab_id).cloned().unwrap_or_default();
        let focused_col = self
            .encoding_focus
            .and_then(|(id, _, col)| (id == tab_id).then_some(col));
        let agg_str = if !selected_rows.is_empty() {
            calculate_selection_aggregates(self.tabs[index].result.as_ref(), &selected_rows, focused_col)
                .map(|a| {
                    format!(
                        " · {} rows · Sum: {} · Avg: {} · Min: {} · Max: {}",
                        selected_rows.len(),
                        format_aggregate_num(a.sum),
                        format_aggregate_num(a.avg),
                        format_aggregate_num(a.min),
                        format_aggregate_num(a.max),
                    )
                })
                .unwrap_or_else(|| format!(" · {} rows selected", selected_rows.len()))
        } else {
            String::new()
        };
        let result_str = if let Some(set) = self.tabs[index].result.as_ref() {
            let count = set.rows.len();
            let noun = if count == 1 { "row" } else { "rows" };
            let trunc = if set.truncated { "+" } else { "" };
            let elapsed = self.tabs[index]
                .elapsed_ms
                .map(|ms| format!(" ({ms} ms)"))
                .unwrap_or_default();
            format!(" · {count}{trunc} {noun}{elapsed}")
        } else if !self.tabs[index].message.is_empty() {
            format!(" · {}", self.tabs[index].message)
        } else {
            String::new()
        };
        let status = format!(
            "line {line}, column {column}, location {location}{result_str}{agg_str}"
        );
        let mut run = false;
        let mut stop = false;
        let mut beautify = false;
        let mut save_query = false;
        let mut explain = false;
        let mut explain_analyze = false;
        let mut export_fmt: Option<&'static str> = None;
        let mut copy_fmt: Option<&'static str> = None;
        let mut limit = self.tabs[index].row_limit;
        let loading = self.tabs[index].loading;
        let has_rows = self.tabs[index]
            .result
            .as_ref()
            .is_some_and(|set| !set.columns.is_empty());

        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))));
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
            icons::paint(ui.painter(), icon_rect, Icon::Query, pal.text_faint);
            ui.label(egui::RichText::new(status).color(pal.text_muted).size(12.0));
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if loading && strip_button(ui, "Stop", true).clicked() {
                    stop = true;
                }
                if strip_button(ui, "Run Current", !loading).clicked() {
                    run = true;
                }
                if strip_button(ui, "Beautify", false).clicked() {
                    beautify = true;
                }
                if strip_button(ui, "Save", false).clicked() {
                    save_query = true;
                }
                ui.menu_button("Explain", |ui| {
                    if ui.button("Explain Plan").clicked() {
                        explain = true;
                        ui.close();
                    }
                    if ui.button("Explain Analyze").clicked() {
                        explain_analyze = true;
                        ui.close();
                    }
                });
                if has_rows {
                    ui.menu_button("Export", |ui| {
                        if ui.button("Export to CSV...").clicked() {
                            export_fmt = Some("csv");
                            ui.close();
                        }
                        if ui.button("Export to TSV...").clicked() {
                            export_fmt = Some("tsv");
                            ui.close();
                        }
                        if ui.button("Export to JSON...").clicked() {
                            export_fmt = Some("json");
                            ui.close();
                        }
                        if ui.button("Export to Excel (.xlsx)...").clicked() {
                            export_fmt = Some("xlsx");
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Copy as CSV").clicked() {
                            copy_fmt = Some("csv");
                            ui.close();
                        }
                        if ui.button("Copy as TSV").clicked() {
                            copy_fmt = Some("tsv");
                            ui.close();
                        }
                        if ui.button("Copy as JSON").clicked() {
                            copy_fmt = Some("json");
                            ui.close();
                        }
                    });
                }
                let label = match limit {
                    None => "No limit".to_string(),
                    Some(rows) => format!("{rows} rows"),
                };
                egui::ComboBox::from_id_salt(("query-limit", self.panes.active_id(), tab_id))
                    .selected_text(label)
                    .width(108.0)
                    .show_ui(ui, |ui| {
                        crate::widgets::combo_select(ui, &mut limit, None, "No limit");
                        for rows in [100u64, 500, 1_000, 5_000] {
                            crate::widgets::combo_select(
                                ui,
                                &mut limit,
                                Some(rows),
                                format!("{rows} rows"),
                            );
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
        if stop {
            self.cancel_running_queries();
        }
        if explain {
            self.explain_query(index, false);
        }
        if explain_analyze {
            self.explain_query(index, true);
        }
        if save_query {
            self.open_save_snippet();
        }
        if let Some(fmt) = export_fmt {
            self.export_query_results_to_file(index, fmt);
        }
        if let Some(fmt) = copy_fmt {
            self.copy_query_results_to_clipboard(index, fmt);
        }
    }

    fn query_page_strip(&mut self, ui: &mut egui::Ui, index: usize) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.sidebar);
        let labels: Vec<(String, bool)> = self.tabs[index]
            .pages
            .iter()
            .enumerate()
            .map(|(page_index, page)| {
                let mark = if page.loading {
                    " …".to_string()
                } else if page.error.is_some() {
                    " ⚠️".to_string()
                } else if let Some(res) = &page.result {
                    format!(" ({} rows)", res.rows.len())
                } else if !page.message.is_empty() {
                    format!(" ({})", page.message)
                } else {
                    String::new()
                };
                (
                    format!("Result {}{mark}", page_index + 1),
                    page_index == self.tabs[index].active_page,
                )
            })
            .collect();
        let mut pick = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 2.0))));
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (page_index, (label, active)) in labels.iter().enumerate() {
                if ui.selectable_label(*active, label.as_str()).clicked() {
                    pick = Some(page_index);
                }
            }
        });
        if let Some(page_index) = pick {
            self.tabs[index].active_page = page_index;
            self.sync_query_page(index);
        }
    }

    fn sql_editor(&mut self, ui: &mut egui::Ui, index: usize, highlight: bool) {
        let pal = theme::palette(ui.visuals().dark_mode);
        let tab_id = self.tabs[index].id;
        let full = ui.max_rect();
        let find_h = if self.find_open { 64.0 } else { 0.0 };
        if self.find_open {
            let bar = Rect::from_min_size(full.min, egui::vec2(full.width(), find_h));
            self.paint_sql_find_bar(ui, bar);
        }
        let rect = Rect::from_min_max(egui::pos2(full.min.x, full.min.y + find_h), full.max);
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

        if let Some(connection_id) = self.tabs[index].connection_id {
            self.ensure_column_catalog(connection_id);
        }
        let font = theme::mono(13.0);
        let row_h = ui.ctx().fonts_mut(|fonts| fonts.row_height(&font));
        let line_count = self.tabs[index].sql.split('\n').count().max(1);
        let content_h = row_h * line_count as f32 + 12.0;
        let pane_id = self.panes.active_id();
        let scroll_id = ui.scope_id().with(("sql-y", pane_id, tab_id));
        let scroll_y = ui
            .data(|data| data.get_temp::<f32>(scroll_id))
            .unwrap_or(0.0);

        let mut gutter_ui = ui.new_child(UiBuilder::new().max_rect(gutter_rect).id_salt((
            "sql-gutter",
            pane_id,
            tab_id,
        )));
        ScrollArea::vertical()
            .id_salt(("gutter", pane_id, tab_id))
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
        let mut edit_ui = ui.new_child(UiBuilder::new().max_rect(edit_rect).id_salt((
            "sql-editor",
            pane_id,
            tab_id,
        )));
        let output = ScrollArea::both()
            .id_salt(("sql-scroll", pane_id, tab_id))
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
                let edit_id = ui.make_persistent_id(("sql-body", pane_id, tab_id));
                let focused = ui.memory(|memory| memory.has_focus(edit_id));
                let mut force_complete = self.complete_force;
                self.complete_force = false;
                let mut accept_complete = false;
                let mut close_complete = false;
                let mut nudge_complete = 0i32;
                let popup = self.complete_open && self.complete_for == tab_id;
                if popup {
                    ui.input_mut(|input| {
                        if input.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                            close_complete = true;
                        }
                    });
                }
                if focused {
                    ui.input_mut(|input| {
                        if input.consume_key(egui::Modifiers::COMMAND, egui::Key::Space) {
                            force_complete = true;
                        }
                        if popup && !close_complete {
                            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                                nudge_complete = 1;
                            }
                            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                                nudge_complete = -1;
                            }
                            if input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                                accept_complete = true;
                            }
                        }
                    });
                }
                let jumped = self.find_jump.is_some();
                if let Some((start, end)) = self.find_jump.take() {
                    let mut state =
                        egui::text_edit::TextEditState::load(ui.ctx(), edit_id).unwrap_or_default();
                    let range = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(start),
                        egui::text::CCursor::new(end),
                    );
                    state.cursor.set_char_range(Some(range));
                    state.store(ui.ctx(), edit_id);
                }
                let punched = crate::edit_keys::punch(ui.ctx(), edit_id, &mut self.tabs[index].sql);
                let edited = egui::TextEdit::multiline(&mut self.tabs[index].sql)
                    .id(edit_id)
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
                if jumped {
                    edited.response.request_focus();
                }
                crate::edit_keys::finish(ui.ctx(), edit_id, edited.response.has_focus(), punched);
                if let Some(index_at) = punched {
                    self.tabs[index].cursor = index_at;
                } else if let Some(range) = edited.cursor_range {
                    self.tabs[index].cursor = range.primary.index.into();
                }
                let editor_focus = edited.response.has_focus();
                if accept_complete {
                    self.accept_completion(index);
                    ui.ctx().request_repaint();
                } else if close_complete {
                    self.complete_open = false;
                    self.complete_dismissed = true;
                    ui.ctx().request_repaint();
                } else if editor_focus || force_complete {
                    self.refresh_completion(index, force_complete);
                    if nudge_complete != 0 {
                        self.nudge_completion(nudge_complete);
                        ui.ctx().request_repaint();
                    }
                } else if self.complete_open && self.complete_for == tab_id && !ui.input(|i| i.pointer.any_down() || i.pointer.primary_clicked()) {
                    self.complete_open = false;
                    ui.ctx().request_repaint();
                }
            });
        ui.data_mut(|data| data.insert_temp(scroll_id, output.state.clamped_offset().y));
        if self.complete_open && self.complete_for == tab_id {
            self.paint_completion(ui, edit_rect.min, index);
        }
        let _ = dark;
    }

    fn paint_completion(&mut self, ui: &mut egui::Ui, origin: egui::Pos2, index: usize) {
        let items: Vec<(String, bool)> = self
            .complete_items
            .iter()
            .enumerate()
            .map(|(item_index, item)| (item.label.clone(), item_index == self.complete_index))
            .collect();
        if items.is_empty() {
            return;
        }
        let row_h = 26.0;
        let pal = theme::palette(ui.visuals().dark_mode);
        let max_label_w = items
            .iter()
            .map(|(label, _)| {
                let (head, tail) = label
                .split_once("·")
                .map(|(h, t)| (h.trim(), t.trim()))
                .unwrap_or((label.as_str(), ""));
                let head_w = head.len() as f32 * 7.6;
                let tail_w = if tail.is_empty() {
                    0.0
                } else {
                    tail.len() as f32 * 6.8 + 20.0
                };
                head_w + tail_w + 58.0
            })
            .fold(260.0_f32, f32::max)
            .clamp(260.0, 440.0);
        let popup_h = 8.0 + items.len() as f32 * row_h;
        let screen = ui.ctx().content_rect();
        let mut pos = origin + egui::vec2(8.0, 22.0);
        if pos.x + max_label_w > screen.right() - 8.0 {
            pos.x = (screen.right() - 8.0 - max_label_w).max(screen.left() + 8.0);
        }
        if pos.y + popup_h > screen.bottom() - 8.0 {
            pos.y = (origin.y - popup_h - 4.0).max(screen.top() + 8.0);
        }
        let rect = Rect::from_min_size(pos, egui::vec2(max_label_w, popup_h));
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            ui.scope_id().with(("sql-complete", self.complete_for)),
        ));
        let shadow = Rect::from_min_size(rect.min + egui::vec2(0.0, 2.0), rect.size());
        painter.rect_filled(
            shadow,
            CornerRadius::same(6),
            egui::Color32::from_black_alpha(64),
        );
        painter.rect_filled(rect, CornerRadius::same(6), pal.elevated);
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, pal.separator),
            StrokeKind::Inside,
        );
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let clicked = ui.input(|input| input.pointer.primary_clicked());
        let mut picked = None;
        for (item_index, (label, selected)) in items.iter().enumerate() {
            let row = Rect::from_min_size(
                rect.min + egui::vec2(4.0, 4.0 + item_index as f32 * row_h),
                egui::vec2(rect.width() - 8.0, row_h),
            );
            let hot = pointer.is_some_and(|p| row.contains(p));
            if *selected {
                painter.rect_filled(row, CornerRadius::same(4), pal.selection);
            } else if hot {
                painter.rect_filled(row, CornerRadius::same(4), pal.hover);
            }
            let (head, tail) = label
                .split_once("·")
                .map(|(h, t)| (h.trim(), t.trim()))
                .unwrap_or((label.as_str(), ""));
            let is_kw = tail.is_empty()
                && head.chars().all(|c| c.is_ascii_uppercase() || c == '_');
            let (badge, badge_color) = if !tail.is_empty() {
                ("COL", pal.accent)
            } else if is_kw {
                ("KW", pal.ok)
            } else {
                ("TBL", pal.text_muted)
            };
            let badge_rect = Rect::from_min_size(
                egui::pos2(row.left() + 6.0, row.center().y - 8.0),
                egui::vec2(26.0, 16.0),
            );
            painter.rect_filled(
                badge_rect,
                CornerRadius::same(3),
                badge_color.linear_multiply(0.18),
            );
            painter.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                badge,
                theme::semi(9.5),
                badge_color,
            );
            let text_x = badge_rect.right() + 8.0;
            let text_color = if *selected {
                egui::Color32::WHITE
            } else {
                pal.text
            };
            painter.text(
                egui::pos2(text_x, row.center().y),
                Align2::LEFT_CENTER,
                head,
                theme::mono(12.5),
                text_color,
            );
            if !tail.is_empty() {
                painter.text(
                    egui::pos2(row.right() - 8.0, row.center().y),
                    Align2::RIGHT_CENTER,
                    tail,
                    theme::ui(11.5),
                    if *selected {
                        egui::Color32::from_white_alpha(200)
                    } else {
                        pal.text_muted
                    },
                );
            }
            if clicked && hot {
                picked = Some(item_index);
            }
        }
        if let Some(item_index) = picked {
            self.accept_completion_at(index, item_index);
        }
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
        let selected = self.selected_rows.get(&tab_id).cloned().unwrap_or_default();
        let anchor = self.selection_anchor.get(&tab_id).copied().unwrap_or(0);
        // Avoid cloning the ResultSet every frame — that deep-copies every cell
        // string and was the main UI-thread hitch during scroll/hover.
        let dirty_count = self.tabs[index]
            .pending
            .values()
            .map(|cells| cells.len())
            .sum::<usize>()
            + self.tabs[index].pending_deletes.len()
            + self.tabs[index].pending_inserts.len();
        let mode = self.tabs[index].mode;
        let mut filters_open = self.tabs[index].filters_open;
        let mut columns_open = self.tabs[index].columns_open;
        let mut quick_find_open = self.tabs[index].quick_find_open;
        let mut quick_find = self.tabs[index].quick_find.clone();
        let mut limit_open = self.tabs[index].limit_open;
        let mut limit_draft = self.tabs[index].limit_draft.clone();
        let mut offset_draft = self.tabs[index].offset_draft.clone();
        let mut filters = self.tabs[index].filters.clone();
        let mut column_draft = self.tabs[index].column_draft.clone();
        let known = self.tabs[index].known_columns.clone();
        let sort_desc = self.tabs[index].sort_desc;
        let sort_name = self.tabs[index].sort_column.clone();
        let allow_structure = self.tabs[index]
            .connection_id
            .and_then(|id| self.store.get(id))
            .is_some_and(|config| config.engine.is_sql());
        let is_redis = self.tabs[index]
            .connection_id
            .and_then(|id| self.store.get(id))
            .is_some_and(|config| config.engine.is_redis());
        // Take the in-cell editor before borrowing the tab for the grid paint.
        let mut grid_edit = self.grid_edit.take();

        if filters_open && filters.is_empty() {
            let column = known.first().cloned().unwrap_or_default();
            filters.push(RowFilter::new(column));
        }

        let footer_h = 36.0;
        let quick_find_h = if quick_find_open { 34.0 } else { 0.0 };
        let filters_h = if filters_open {
            filter_panel_height(filters.len())
        } else {
            0.0
        };
        let columns_h = if columns_open {
            (68.0 + known.len().max(1) as f32 * 24.0).clamp(112.0, 230.0)
        } else {
            0.0
        };
        let banner_h = if error.is_some() { 40.0 } else { 0.0 };
        let footer_top = avail.max.y - footer_h;
        let filters_top = footer_top - filters_h;
        let columns_top = filters_top - columns_h;
        let quick_find_top = columns_top - quick_find_h;
        let grid_rect = Rect::from_min_max(
            egui::pos2(avail.min.x, avail.min.y + banner_h),
            egui::pos2(avail.max.x, quick_find_top),
        );
        let quick_find_rect = Rect::from_min_max(
            egui::pos2(avail.min.x, quick_find_top),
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
            avail.max,
        );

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
        let mut new_sel = selected.clone();
        let mut new_anchor = anchor;
        let mut header_clicked = None;
        let mut started_edit = None;
        let mut edit_commit = false;
        let mut edit_cancel = false;
        let mut edit_move = None;
        let mut value_action = None;

        if let Some(tab) = self.tabs.get_mut(index) {
            let fallback = if !tab.structure_columns.is_empty() {
                Some(tab.structure_columns.clone())
            } else if !tab.known_columns.is_empty() {
                Some(
                    tab.known_columns
                        .iter()
                        .map(|name| tablex_core::ColumnInfo {
                            name: name.clone(),
                            type_name: "text".into(),
                        })
                        .collect(),
                )
            } else {
                None
            };
            if let Some(cols) = fallback {
                if let Some(set) = tab.result.as_mut() {
                    if set.columns.is_empty() {
                        set.columns = cols;
                    }
                }
            }
        }

        let (dirty, overlay) =
            cell_overlay(self.tabs[index].result.as_ref(), &self.tabs[index].pending);
        let meta_map = self.tabs[index].column_meta.clone();
        let column_meta: Vec<crate::value_menu::ColumnMeta> = self.tabs[index]
            .result
            .as_ref()
            .map(|set| {
                set.columns
                    .iter()
                    .map(|column| meta_map.get(&column.name).cloned().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default();
        let is_structure = mode == TableMode::Structure || mode == TableMode::Index || mode == TableMode::Relation;
        let is_data = mode == TableMode::Data;
        let can_edit_grid = (is_data || is_structure) && !self.read_only;
        let edit_for_tab = grid_edit
            .as_mut()
            .filter(|edit| edit.tab_id == tab_id && (is_data || is_structure));
        let deleted = self.tabs[index].pending_deletes.clone();
        let trailing = insert_display_rows(
            self.tabs[index].result.as_ref(),
            &self.tabs[index].pending_inserts,
        );
        let mut dirty = dirty;
        if let Some(result) = self.tabs[index].result.as_ref() {
            let base = result.rows.len();
            for (offset, map) in self.tabs[index].pending_inserts.iter().enumerate() {
                for name in map.keys() {
                    if let Some(column) = result
                        .columns
                        .iter()
                        .position(|column| &column.name == name)
                    {
                        dirty.insert((base + offset, column));
                    }
                }
            }
        }
            let mut row_action = None;
            if let Some(result) = self.tabs[index].result.as_ref() {
            let pane_id = self.panes.active_id();
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(grid_rect)
                    .layout(Layout::top_down(egui::Align::Min))
                    .id_salt(("grid", pane_id, tab_id)),
            );
            child.shrink_clip_rect(grid_rect);
            let output = grid::data_grid(
                &mut child,
                tab_id,
                result,
                &selected,
                anchor,
                sort,
                &dirty,
                &overlay,
                edit_for_tab,
                can_edit_grid,
                &column_meta,
                true,
                &trailing,
                &deleted,
                self.encoding_focus
                    .and_then(|(id, row, col)| (id == tab_id).then_some((row, col))),
            );
            new_sel = output.selected;
            new_anchor = output.anchor;
            header_clicked = output.header_clicked;
            started_edit = output.started_edit;
            edit_commit = output.edit_commit;
            edit_cancel = output.edit_cancel;
            edit_move = output.edit_move;
            value_action = output.value_action;
            row_action = output.row_action;
            self.note_clicked_cell(tab_id, output.clicked_cell);
        } else if loading {
            let mut child = ui.new_child(UiBuilder::new().max_rect(grid_rect));
            child.horizontal(|ui| {
                ui.add_space(12.0);
                ui.spinner();
                ui.label("Loading rows…");
            });
        }
        if new_sel != selected {
            if new_sel.is_empty() {
                self.selected_rows.remove(&tab_id);
                self.selection_anchor.remove(&tab_id);
            } else {
                self.selected_rows.insert(tab_id, new_sel.clone());
                self.selection_anchor.insert(tab_id, new_anchor);
            }
        }
        if let Some(action) = row_action {
            self.apply_row_context_action(action);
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
            let mut move_col = None;
            ScrollArea::vertical()
                .id_salt(("columns-panel", self.panes.active_id(), tab_id))
                .max_height((columns_h - 64.0).max(36.0))
                .auto_shrink([false, false])
                .show(&mut panel, |ui| {
                    for (i, name) in known.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let mut visible = !column_draft.iter().any(|hidden| hidden == name);
                            if ui.checkbox(&mut visible, name).changed() {
                                if visible {
                                    column_draft.retain(|hidden| hidden != name);
                                } else if !column_draft.iter().any(|hidden| hidden == name) {
                                    column_draft.push(name.clone());
                                }
                            }
                            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                                if i + 1 < known.len()
                                    && ui
                                        .small_button("▼")
                                        .on_hover_text("Move column down")
                                        .clicked()
                                {
                                    move_col = Some((i, i + 1));
                                }
                                if i > 0
                                    && ui
                                        .small_button("▲")
                                        .on_hover_text("Move column up")
                                        .clicked()
                                {
                                    move_col = Some((i, i - 1));
                                }
                            });
                        });
                    }
                });
            if let Some((from, to)) = move_col {
                self.tabs[index].known_columns.swap(from, to);
                if let Some(res) = self.tabs[index].result.as_mut() {
                    if from < res.columns.len() && to < res.columns.len() {
                        res.columns.swap(from, to);
                        for row in &mut res.rows {
                            if from < row.len() && to < row.len() {
                                row.swap(from, to);
                            }
                        }
                    }
                }
            }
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
            let mut panel = ui.new_child(
                UiBuilder::new().max_rect(
                    filters_rect.shrink2(egui::vec2(FILTER_PANEL_PAD_X, FILTER_PANEL_PAD_Y)),
                ),
            );
            panel.spacing_mut().item_spacing = egui::vec2(8.0, FILTER_ACTIONS_GAP);
            panel.painter().hline(
                filters_rect.x_range(),
                filters_rect.top(),
                Stroke::new(1.0, pal.separator),
            );
            let scroll_max_h = (filters_h
                - (FILTER_PANEL_PAD_Y * 2.0 + FILTER_ACTIONS_GAP + FILTER_ACTIONS_H))
                .max(FILTER_ROW_H);
            ScrollArea::vertical()
                .id_salt(("filters-panel", self.panes.active_id(), tab_id))
                .max_height(scroll_max_h)
                .auto_shrink([false, true])
                .show(&mut panel, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, FILTER_ROW_GAP);
                    let row_w = ui.max_rect().width();
                    let col_w = (row_w * 0.22).clamp(150.0, 220.0);
                    let op_w = 124.0;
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
                        ui.allocate_ui_with_layout(
                            egui::vec2(row_w, FILTER_ROW_H),
                            Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.checkbox(&mut filter.on, "");
                                let column_label = if filter.column.is_empty() {
                                    "Column".to_string()
                                } else {
                                    filter.column.clone()
                                };
                                egui::ComboBox::from_id_salt((
                                    "filter-col",
                                    self.panes.active_id(),
                                    tab_id,
                                    row_index,
                                ))
                                .selected_text(column_label)
                                .width(col_w)
                                .show_ui(ui, |ui| {
                                    for name in &names {
                                        crate::widgets::combo_select(
                                            ui,
                                            &mut filter.column,
                                            name.clone(),
                                            name,
                                        );
                                    }
                                });
                                egui::ComboBox::from_id_salt((
                                    "filter-op",
                                    self.panes.active_id(),
                                    tab_id,
                                    row_index,
                                ))
                                .selected_text(filter.op.label())
                                .width(op_w)
                                // Default combo height clips the last operator (Raw SQL).
                                .height(360.0)
                                .show_ui(ui, |ui| {
                                    for op in FilterOp::ALL {
                                        crate::widgets::combo_select(
                                            ui,
                                            &mut filter.op,
                                            op,
                                            op.label(),
                                        );
                                    }
                                });
                                if filter.op.needs_value() {
                                    let value_id = ui.make_persistent_id((
                                        "filter-value",
                                        self.panes.active_id(),
                                        tab_id,
                                        row_index,
                                    ));
                                    if filter_value_editor(ui, value_id, &mut filter.value) {
                                        apply_filters = true;
                                    }
                                }
                                if small_mark(ui, "+").clicked() {
                                    add_filter = Some(row_index);
                                }
                                if small_mark(ui, "−").clicked() {
                                    remove_filter = Some(row_index);
                                }
                            },
                        );
                    }
                });
            panel.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if footer_button(ui, "Apply", true).clicked() {
                    apply_filters = true;
                }
                if footer_button(ui, "Clear", false).clicked() {
                    clear_filters = true;
                }
            });
        }

        if quick_find_open {
            let mut panel =
                ui.new_child(UiBuilder::new().max_rect(quick_find_rect.shrink2(egui::vec2(8.0, 4.0))));
            panel.painter().rect_filled(quick_find_rect, CornerRadius::ZERO, pal.chrome);
            panel.painter().hline(
                quick_find_rect.x_range(),
                quick_find_rect.top(),
                Stroke::new(1.0, pal.separator),
            );
            panel.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
                icons::paint(ui.painter(), icon_rect, Icon::Search, pal.text_faint);
                ui.label(egui::RichText::new("Quick Find:").color(pal.text_muted).size(12.0));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut quick_find)
                        .hint_text("Find in loaded rows...")
                        .desired_width(180.0)
                        .font(theme::mono(12.5)),
                );
                let (matches, first_match) = find_row_matches(self.tabs[index].result.as_ref(), &quick_find);
                if !quick_find.is_empty() {
                    ui.label(
                        egui::RichText::new(format!("{matches} match{}", if matches == 1 { "" } else { "es" }))
                            .color(pal.accent)
                            .size(12.0),
                    );
                    if let Some(r) = first_match {
                        if ui.button("Jump").clicked()
                            || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            new_sel = vec![r];
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::icon_button(ui, Icon::Close, "Close Find", false, 18.0).clicked() {
                        quick_find_open = false;
                        quick_find.clear();
                    }
                });
            });
        }

        // Structure and Index grids are the definition rows, not the data page.
        // Reusing the data-table total made "1-12 of 48 rows" on a 12-column table.
        let data_page = mode == TableMode::Data;
        let page_offset = if data_page { offset } else { 0 };
        let page_total = if data_page {
            row_total
        } else {
            Some(row_count as u64)
        };
        let can_prev = data_page && offset > 0;
        let can_next = if data_page {
            match row_total {
                Some(total) => offset + (row_count as u64) < total,
                None => row_count as u64 >= limit,
            }
        } else {
            false
        };
        let mut go = false;
        let mut page_delta = 0i64;
        let mut filters_clicked = false;
        let mut columns_clicked = false;
        let mut mode_pick = None;
        let mut structure_pick = None;
        let mut add_clicked = false;
        let mut commit_clicked = false;
        let mut discard_clicked = false;
        let focused_col = self
            .encoding_focus
            .and_then(|(id, _, col)| (id == tab_id).then_some(col));
        let base_count = footer_status(
            if data_page { new_sel.len() } else { 0 },
            page_offset,
            row_count,
            page_total,
        );
        let agg_str = if data_page && !new_sel.is_empty() {
            calculate_selection_aggregates(self.tabs[index].result.as_ref(), &new_sel, focused_col)
                .map(|a| {
                    format!(
                        " · Sum: {} · Avg: {} · Min: {} · Max: {}",
                        format_aggregate_num(a.sum),
                        format_aggregate_num(a.avg),
                        format_aggregate_num(a.min),
                        format_aggregate_num(a.max),
                    )
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        let count = format!("{base_count}{agg_str}");
        {
            ui.painter()
                .rect_filled(footer, CornerRadius::ZERO, pal.chrome);
            ui.painter().hline(
                footer.x_range(),
                footer.top(),
                Stroke::new(1.0, pal.separator),
            );
            let mut footer_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(footer.shrink2(egui::vec2(8.0, 4.0)))
                    .id_salt(("table-footer", self.panes.active_id(), tab_id)),
            );
            let add_label = match mode {
                TableMode::Data => {
                    if is_redis {
                        "Key"
                    } else {
                        "Row"
                    }
                }
                TableMode::Structure => "Column",
                TableMode::Index => "Index",
                TableMode::Relation => "Constraint",
            };
            let pane_id = self.panes.active_id();
            let budget = footer_budget(
                &footer_ui,
                mode,
                allow_structure,
                dirty_count,
                &count,
                add_label,
            );
            let fit = footer_fit(footer_ui.max_rect().width(), &budget);
            // A single pane always uses the centered-count row, so its spacing
            // stays put. Split panes take that same row only while the count fits.
            if self.panes.len() <= 1 || fit == FooterFit::Full {
                footer_ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    mode_pick = mode_control(ui, mode, allow_structure, pane_id, tab_id);
                    if allow_structure && plus_button(ui, add_label).clicked() {
                        add_clicked = true;
                    }
                    if allow_structure && mode == TableMode::Data && !is_redis {
                        let mut generate_count = None;
                        ui.menu_button("⚡ Mock Data", |ui| {
                            ui.set_min_width(140.0);
                            if ui.button("Generate 5 Rows").clicked() {
                                generate_count = Some(5);
                                ui.close();
                            }
                            if ui.button("Generate 10 Rows").clicked() {
                                generate_count = Some(10);
                                ui.close();
                            }
                            if ui.button("Generate 25 Rows").clicked() {
                                generate_count = Some(25);
                                ui.close();
                            }
                            if ui.button("Generate 50 Rows").clicked() {
                                generate_count = Some(50);
                                ui.close();
                            }
                        });
                        if let Some(c) = generate_count {
                            self.generate_mock_rows(index, c);
                        }
                    }
                    if dirty_count > 0 && mode == TableMode::Data {
                        if footer_button(ui, "Commit", true).clicked() {
                            commit_clicked = true;
                        }
                        if footer_button(ui, "Discard", false).clicked() {
                            discard_clicked = true;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let hits =
                            pager_control(ui, can_prev, can_next, limit_open, pane_id, tab_id);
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
                        if footer_button(ui, "Columns", columns_open).clicked() {
                            columns_clicked = true;
                        }
                        if filters_button(ui, filters_open).clicked() {
                            filters_clicked = true;
                        }
                        if footer_button(ui, "Find", quick_find_open).clicked() {
                            quick_find_open = !quick_find_open;
                        }
                        // Whatever is left sits between the row actions and Filters.
                        // Centering here keeps the count off Commit and Discard.
                        let gap = ui.available_size();
                        if gap.x > 8.0 {
                            let (rect, _) = ui.allocate_exact_size(gap, Sense::hover());
                            let mut label = ui.painter().clone();
                            label.shrink_clip_rect(rect);
                            label.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                &count,
                                theme::ui(12.5),
                                pal.text_muted,
                            );
                        }
                    });
                });
            } else {
                let hits = paint_compact_table_footer(
                    &mut footer_ui,
                    fit,
                    &budget,
                    mode,
                    allow_structure,
                    add_label,
                    &mut CompactFooterInput {
                        dirty_count,
                        can_prev,
                        can_next,
                        filters_open,
                        columns_open,
                        limit_open: &mut limit_open,
                        limit_draft: &mut limit_draft,
                        offset_draft: &mut offset_draft,
                        limit,
                        offset,
                        pane_id,
                        tab_id,
                        pal,
                    },
                );
                mode_pick = hits.mode_pick;
                structure_pick = hits.structure_pick;
                add_clicked = hits.add_clicked;
                commit_clicked = hits.commit_clicked;
                discard_clicked = hits.discard_clicked;
                page_delta = hits.page_delta;
                go = hits.go;
                filters_clicked = hits.filters_clicked;
                columns_clicked = hits.columns_clicked;
            }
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
        let mut leaving_data = false;
        let mut returning_data = false;
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.filters = filters.clone();
            tab.filters_open = filters_open;
            tab.columns_open = columns_open;
            tab.column_draft = column_draft.clone();
            tab.limit_open = limit_open;
            tab.limit_draft = limit_draft.clone();
            tab.offset_draft = offset_draft.clone();
            tab.quick_find = quick_find;
            tab.quick_find_open = quick_find_open;
            if let Some(next_mode) = mode_pick.or(structure_pick) {
                if next_mode != tab.mode {
                    leaving_data = tab.mode == TableMode::Data && next_mode != TableMode::Data;
                    returning_data = next_mode == TableMode::Data && tab.mode != TableMode::Data;
                    tab.mode = next_mode;
                    reload = true;
                }
            }
            if apply_filters {
                tab.applied_filters = filters
                    .into_iter()
                    .filter(|filter| {
                        filter.on
                            && (filter.op == FilterOp::Raw || !filter.column.trim().is_empty())
                    })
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
        if edit_cancel {
            grid_edit = None;
        } else if edit_commit {
            if let Some(edit) = grid_edit.take() {
                let tab_id = edit.tab_id;
                let row = edit.row as i32;
                let column = edit.column as i32;
                if mode == TableMode::Structure {
                    // Column 0 is name, column 1 is type
                    let old_name = self.tabs[index]
                        .result
                        .as_ref()
                        .and_then(|r| r.rows.get(edit.row))
                        .and_then(|cells| cells.first())
                        .and_then(|c| match c {
                            CellValue::Text(t) => Some(t.clone()),
                            _ => None,
                        })
                        .unwrap_or_default();
                    if edit.column == 0 && !old_name.is_empty() && old_name != edit.text.trim() {
                        self.schema_edit = Some(super::edit_actions::SchemaEdit {
                            kind: super::edit_actions::SchemaKind::RenameColumn,
                            name: old_name,
                            type_name: "TEXT".into(),
                            extra: edit.text.trim().to_string(),
                            not_null: false,
                            default_val: String::new(),
                            is_pk: false,
                            is_unique: false,
                        });
                    }
                } else {
                    self.write_cell(
                        edit.tab_id,
                        edit.row,
                        edit.column,
                        table_sql::PendingValue::Text(edit.text),
                    );
                }
                if let Some((row_delta, col_delta)) = edit_move {
                    if let Some(tab) = self.tabs.get(index) {
                        if let Some(result) = tab.result.as_ref() {
                            let cols = result.columns.len() as i32;
                            let rows = (result.rows.len() + tab.pending_inserts.len()) as i32;
                            if cols > 0 && rows > 0 {
                                let (next_row, next_col) =
                                    next_cell(row, column, row_delta, col_delta, rows, cols);
                                if next_row != row || next_col != column {
                                    let text = super::edit_actions::grid_cell_text(
                                        tab,
                                        next_row as usize,
                                        next_col as usize,
                                    );
                                    grid_edit = Some(grid::GridEdit {
                                        tab_id,
                                        row: next_row as usize,
                                        column: next_col as usize,
                                        text,
                                        focus: true,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some((row, column, text)) = started_edit {
            grid_edit = Some(grid::GridEdit {
                tab_id,
                row,
                column,
                text,
                focus: true,
            });
        }
        if let Some(action) = value_action {
            self.apply_cell_value_action(ui, tab_id, action, &mut grid_edit);
        }
        if let Some(mut picker) = self.date_picker.take() {
            if picker.tab_id == tab_id {
                match temporal::show_date_picker(ui, &mut picker) {
                    DatePickerOutcome::Ok => {
                        let text = temporal::format_temporal(&picker.parts);
                        self.write_cell(
                            picker.tab_id,
                            picker.row,
                            picker.column,
                            table_sql::PendingValue::Text(text),
                        );
                    }
                    DatePickerOutcome::Cancel => {}
                    DatePickerOutcome::None => {
                        self.date_picker = Some(picker);
                    }
                }
            } else {
                self.date_picker = Some(picker);
            }
        }
        self.grid_edit = grid_edit;
        if new_sel != selected {
            if new_sel.is_empty() {
                self.selected_rows.remove(&tab_id);
                self.selection_anchor.remove(&tab_id);
            } else {
                self.selected_rows.insert(tab_id, new_sel);
                self.selection_anchor.insert(tab_id, new_anchor);
            }
        }
        if commit_clicked {
            self.commit_table_edits();
        }
        if discard_clicked {
            self.discard_table_edits();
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
            self.stage_insert_row();
        }
        if leaving_data {
            self.flush_grid_edit();
            self.stash_data_edits(index);
        }
        if returning_data {
            self.tabs[index].restore_held = self.tabs[index].held_edits.is_some();
        }
        if reload {
            self.reload_table(index);
        }
    }

    fn apply_item_action(&mut self, connection_id: Uuid, action: ItemAction) {
        match action {
            ItemAction::None => {}
            ItemAction::OpenNew(schema, name) => {
                self.open_table_mode(connection_id, &schema, &name, TableMode::Data, true);
            }
            ItemAction::OpenStructure(schema, name) => {
                self.open_table_mode(connection_id, &schema, &name, TableMode::Structure, false);
            }
            ItemAction::Overview(schema, name, kind) => {
                self.open_overview(connection_id, &schema, &name, kind);
            }
            ItemAction::CopyNames => self.copy_sidebar_names(connection_id),
            ItemAction::Pin(schema, name) => self.toggle_pin(connection_id, &schema, &name),
            ItemAction::ExportTables(schema, name) => {
                self.open_export_dialog(Some((schema, name)), false);
            }
            ItemAction::ExportColumns(schema, name) => {
                self.open_export_dialog(Some((schema, name)), true);
            }
            ItemAction::ImportCsv(schema, name) => {
                self.import
                    .prepare_csv_target(Some(connection_id), &schema, &name);
                self.open_import();
                self.prompt_import_file();
            }
            ItemAction::ExportAdvanced(schema, name) => {
                self.open_table_export(connection_id, &schema, &name);
            }
            ItemAction::ImportDump => self.open_sql_dump(),
            ItemAction::New(kind) => self.open_create(kind),
            ItemAction::NewGroup => {
                self.naming_group = true;
                self.group_draft.clear();
                self.focus_group_name = true;
            }
            ItemAction::CopyCreation(schema, name, kind) => {
                self.copy_creation(connection_id, &schema, &name, kind);
            }
            ItemAction::CopyDrop(schema, name, kind) => {
                let engine = self.engine_of(connection_id);
                self.copy_generated(engine.and_then(|engine| {
                    scripts::drop_script(engine, &schema, &name, kind, false).ok()
                }));
            }
            ItemAction::CopyTruncate(schema, name) => {
                let engine = self.engine_of(connection_id);
                self.copy_generated(engine.and_then(|engine| {
                    scripts::truncate_script(engine, &schema, &name, false).ok()
                }));
            }
            ItemAction::CopyLaravel(schema, name) => {
                self.fetch_catalog(connection_id, &schema, &name, CatalogUse::Laravel);
            }
            ItemAction::Rename(schema, name, kind) => {
                self.open_rename(connection_id, &schema, &name, kind);
            }
            ItemAction::Clone(schema, name) => self.open_clone(connection_id, &schema, &name),
            ItemAction::Truncate => self.open_truncate_confirm(),
            ItemAction::Delete => self.open_delete_confirm(),
            ItemAction::Diagram => self.open_diagram(),
        }
    }

    pub(super) fn engine_of(&self, connection_id: Uuid) -> Option<EngineKind> {
        self.store.get(connection_id).map(|config| config.engine)
    }

    fn copy_generated(&mut self, sql: Option<String>) {
        match sql {
            Some(sql) => self.copy_text_toast(&sql),
            None => self.push_toast("Could not build that script."),
        }
    }

    fn copy_creation(&mut self, connection_id: Uuid, schema: &str, name: &str, kind: RelationKind) {
        let Some(engine) = self.engine_of(connection_id) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        match scripts::ddl_source(engine, schema, name, kind) {
            DdlSource::Query(sql) => self.run_side(connection_id, sql, SideKind::CopyDdl, 8),
            DdlSource::Reconstruct => {
                self.fetch_catalog(connection_id, schema, name, CatalogUse::Create);
            }
        }
    }

    fn fetch_catalog(
        &mut self,
        connection_id: Uuid,
        schema: &str,
        name: &str,
        purpose: CatalogUse,
    ) {
        let Some(engine) = self.engine_of(connection_id) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        match scripts::column_catalog_sql(engine, schema, name) {
            Ok(sql) => self.run_side(
                connection_id,
                sql,
                SideKind::Catalog {
                    schema: schema.to_string(),
                    name: name.to_string(),
                    purpose,
                },
                500,
            ),
            Err(_) => self.push_toast("Could not read the column catalog."),
        }
    }

    fn open_overview(&mut self, connection_id: Uuid, schema: &str, name: &str, kind: RelationKind) {
        let Some(engine) = self.engine_of(connection_id) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        self.overview = Some(super::ItemOverview {
            schema: schema.to_string(),
            name: name.to_string(),
            kind,
            engine,
            rows: None,
            meta: super::TableMeta::default(),
            ddl: String::new(),
        });
        if let Ok(sql) = scripts::count_sql(engine, schema, name) {
            self.run_side(
                connection_id,
                sql,
                SideKind::OverviewCount {
                    schema: schema.to_string(),
                    name: name.to_string(),
                },
                1,
            );
        }
        if let Some(sql) = super::table_meta_sql(engine, schema, name) {
            self.run_side(
                connection_id,
                sql,
                SideKind::OverviewMeta {
                    schema: schema.to_string(),
                    name: name.to_string(),
                },
                1,
            );
        } else if engine == EngineKind::Sqlite {
            let path = self
                .store
                .get(connection_id)
                .map(|config| config.file_path.clone());
            if let Some(overview) = self.overview.as_mut() {
                super::fill_sqlite_file_size(path.as_deref(), &mut overview.meta);
            }
        }
        match scripts::ddl_source(engine, schema, name, kind) {
            DdlSource::Query(sql) => self.run_side(
                connection_id,
                sql,
                SideKind::OverviewDdl {
                    schema: schema.to_string(),
                    name: name.to_string(),
                },
                8,
            ),
            DdlSource::Reconstruct => {
                self.fetch_catalog(connection_id, schema, name, CatalogUse::Overview);
            }
        }
    }

    fn copy_sidebar_names(&mut self, connection_id: Uuid) {
        let Some(engine) = self.engine_of(connection_id) else {
            return;
        };
        let text = self
            .sidebar_selected
            .iter()
            .map(|item| scripts::display_name(engine, &item.schema, &item.name))
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            self.push_toast("Select a table first.");
            return;
        }
        self.copy_text_toast(&text);
    }

    fn toggle_pin(&mut self, connection_id: Uuid, schema: &str, name: &str) {
        let pins = self.pinned_items.entry(connection_id).or_default();
        if let Some(index) = pins
            .iter()
            .position(|(pinned_schema, pinned_name)| pinned_schema == schema && pinned_name == name)
        {
            pins.remove(index);
        } else {
            pins.insert(0, (schema.to_string(), name.to_string()));
        }
    }

    pub(super) fn open_truncate_confirm(&mut self) {
        self.open_destructive(DestructiveAction::Truncate);
    }

    pub(super) fn open_delete_confirm(&mut self) {
        self.open_destructive(DestructiveAction::Delete);
    }

    fn open_destructive(&mut self, action: DestructiveAction) {
        let prompt = match action {
            DestructiveAction::Truncate => "Select a table to truncate.",
            DestructiveAction::Delete => "Select a table to delete.",
        };
        if self.screen != super::Screen::Workspace {
            self.push_toast(prompt);
            return;
        }
        let Some(connection_id) = self.focus_id() else {
            self.push_toast(prompt);
            return;
        };
        if self.sidebar_connection != Some(connection_id) || self.sidebar_selected.is_empty() {
            self.push_toast(prompt);
            return;
        }
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(engine) = self.engine_of(connection_id) else {
            return;
        };
        let items: Vec<SidebarItem> = if action == DestructiveAction::Truncate {
            self.sidebar_selected
                .iter()
                .filter(|item| item.kind != RelationKind::View)
                .cloned()
                .collect()
        } else {
            self.sidebar_selected.clone()
        };
        if items.is_empty() {
            self.push_toast("Views can't be truncated.");
            return;
        }
        self.destructive = Some(super::DestructiveDialog {
            connection_id,
            engine,
            action,
            items,
            cascade: false,
        });
    }

    fn open_rename(
        &mut self,
        connection_id: Uuid,
        schema: &str,
        name: &str,
        kind: RelationKind,
    ) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(engine) = self.engine_of(connection_id) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        if engine == EngineKind::Redis {
            self.push_toast("Redis does not support renaming tables.");
            return;
        }
        self.rename_dialog = Some(super::RenameDialog {
            connection_id,
            engine,
            schema: schema.to_string(),
            name: name.to_string(),
            new_name: name.to_string(),
            kind,
        });
    }

    fn open_clone(&mut self, connection_id: Uuid, schema: &str, table: &str) {
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let Some(engine) = self.engine_of(connection_id) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        self.clone_dialog = Some(super::CloneDialog {
            connection_id,
            engine,
            schema: schema.to_string(),
            table: table.to_string(),
            name: format!("{table}_copy"),
            include_data: false,
        });
    }

    fn run_destructive(&mut self) {
        let Some(dialog) = self.destructive.clone() else {
            return;
        };
        self.destructive = None;
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let mut statements = Vec::new();
        for item in &dialog.items {
            let sql = match dialog.action {
                DestructiveAction::Truncate => scripts::truncate_script(
                    dialog.engine,
                    &item.schema,
                    &item.name,
                    dialog.cascade,
                ),
                DestructiveAction::Delete => scripts::drop_script(
                    dialog.engine,
                    &item.schema,
                    &item.name,
                    item.kind,
                    dialog.cascade,
                ),
            };
            match sql {
                Ok(sql) => statements.push(sql),
                Err(_) => {
                    self.push_toast("Could not build that statement.");
                    return;
                }
            }
        }
        let mut schemas = Vec::new();
        for item in &dialog.items {
            if !schemas.iter().any(|schema| schema == &item.schema) {
                schemas.push(item.schema.clone());
            }
        }
        let names: Vec<(String, String)> = dialog
            .items
            .iter()
            .map(|item| (item.schema.clone(), item.name.clone()))
            .collect();
        let (toast, deleted, refresh) = match dialog.action {
            DestructiveAction::Truncate => ("Truncated.".to_string(), Vec::new(), names),
            DestructiveAction::Delete => ("Deleted.".to_string(), names, Vec::new()),
        };
        self.start_script(
            ScriptBatch {
                connection_id: dialog.connection_id,
                remaining: Default::default(),
                failed: false,
                message: String::new(),
                schemas,
                toast,
                deleted,
                refresh,
                rename_tabs: Vec::new(),
                user_admin: false,
            },
            statements,
        );
    }

    fn run_rename(&mut self) {
        let Some(dialog) = self.rename_dialog.clone() else {
            return;
        };
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let new_name = dialog.new_name.trim().to_string();
        if new_name.is_empty() || new_name == dialog.name {
            self.push_toast("Choose a new name.");
            return;
        }
        match scripts::rename_relation_script(
            dialog.engine,
            &dialog.schema,
            &dialog.name,
            &new_name,
            dialog.kind,
        ) {
            Ok(sql) => {
                self.rename_dialog = None;
                self.start_script(
                    ScriptBatch {
                        connection_id: dialog.connection_id,
                        remaining: Default::default(),
                        failed: false,
                        message: String::new(),
                        schemas: vec![dialog.schema.clone()],
                        toast: format!("Renamed {} to {new_name}.", dialog.name),
                        deleted: vec![(dialog.schema.clone(), dialog.name.clone())],
                        refresh: vec![(dialog.schema.clone(), new_name.clone())],
                        rename_tabs: vec![(dialog.schema, dialog.name, new_name)],
                        user_admin: false,
                    },
                    scripts::split_sql(&sql),
                );
            }
            Err(err) => self.push_toast(format!("Rename failed: {err}")),
        }
    }

    fn run_clone(&mut self) {
        let Some(dialog) = self.clone_dialog.clone() else {
            return;
        };
        if self.read_only {
            self.push_toast("Read-only is on. This statement was not run.");
            return;
        }
        let name = dialog.name.trim().to_string();
        if name.is_empty() || name == dialog.table {
            self.push_toast("Choose a new name.");
            return;
        }
        match scripts::clone_script(
            dialog.engine,
            &dialog.schema,
            &dialog.table,
            &name,
            dialog.include_data,
        ) {
            Ok(sql) => {
                self.clone_dialog = None;
                self.start_script(
                    ScriptBatch {
                        connection_id: dialog.connection_id,
                        remaining: Default::default(),
                        failed: false,
                        message: String::new(),
                        schemas: vec![dialog.schema.clone()],
                        toast: format!("Cloned {name}."),
                        deleted: Vec::new(),
                        refresh: vec![(dialog.schema, name)],
                        rename_tabs: Vec::new(),
                        user_admin: false,
                    },
                    scripts::split_sql(&sql),
                );
            }
            Err(err) => self.push_toast(format!("Clone failed: {err}")),
        }
    }

    fn show_item_dialogs(&mut self, ctx: &egui::Context) {
        self.show_overview(ctx);
        self.show_rename_dialog(ctx);
        self.show_clone_dialog(ctx);
        self.show_destructive_dialog(ctx);
        self.show_export_dialog(ctx);
        self.show_dump_import(ctx);
        self.show_confirm_query_dialog(ctx);
        self.show_shortcuts_dialog(ctx);
    }

    fn show_overview(&mut self, ctx: &egui::Context) {
        if self.overview.is_none() {
            return;
        }
        let mut open = true;
        egui::Window::new("Item overview")
            .id(egui::Id::unique("item-overview"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(480.0)
            .min_width(400.0)
            .max_width(720.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let Some(overview) = self.overview.as_ref() else {
                    return;
                };
                let pal = theme::palette(ui.visuals().dark_mode);
                ui.set_max_width(700.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(overview.name.clone())
                            .strong()
                            .size(16.0)
                            .color(pal.text),
                    )
                    .wrap(),
                );
                ui.label(
                    egui::RichText::new(overview.kind.label())
                        .color(pal.text_muted)
                        .size(12.0),
                );
                ui.add_space(8.0);
                let rows = overview
                    .rows
                    .map(|count| count.to_string())
                    .unwrap_or_else(|| "…".into());
                let size = overview
                    .meta
                    .total_size
                    .map(format_bytes)
                    .unwrap_or_else(|| "…".into());
                let comment = if overview.meta.comment.is_empty() {
                    "—".to_string()
                } else {
                    overview.meta.comment.clone()
                };
                let engine = overview.engine.label().to_string();
                overview_line(ui, "Rows", &rows);
                overview_line(ui, "Size", &size);
                overview_line(ui, "Engine", &engine);
                overview_line(ui, "Comment", &comment);
                ui.add_space(8.0);
                ui.label(egui::RichText::new("DDL").color(pal.text_muted).size(12.0));
                let ddl = if overview.ddl.is_empty() {
                    "Loading…".to_string()
                } else {
                    overview.ddl.clone()
                };
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(ddl)
                                    .font(theme::mono(12.0))
                                    .color(pal.text),
                            )
                            .wrap(),
                        );
                    });
            });
        if !open {
            self.overview = None;
        }
    }

    fn show_rename_dialog(&mut self, ctx: &egui::Context) {
        if self.rename_dialog.is_none() {
            return;
        }
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new("Rename")
            .id(egui::Id::unique("rename-relation"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .min_width(360.0)
            .max_width(360.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let Some(dialog) = self.rename_dialog.as_mut() else {
                    return;
                };
                let kind_str = match dialog.kind {
                    RelationKind::View => "view",
                    _ => "table",
                };
                ui.label(format!("New name for {kind_str} {}", dialog.name));
                ui.add_space(6.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut dialog.new_name)
                        .desired_width(320.0)
                        .font(theme::mono(13.0)),
                );
                response.request_focus();
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui
                        .add_enabled(!self.read_only, egui::Button::new("Rename"))
                        .clicked()
                    {
                        go = true;
                    }
                });
            });
        if cancel || !open {
            self.rename_dialog = None;
        } else if go {
            self.run_rename();
        }
    }

    fn show_clone_dialog(&mut self, ctx: &egui::Context) {
        if self.clone_dialog.is_none() {
            return;
        }
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new("Clone")
            .id(egui::Id::unique("clone-table"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .min_width(360.0)
            .max_width(360.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let Some(dialog) = self.clone_dialog.as_mut() else {
                    return;
                };
                ui.label(format!("New name for {}", dialog.table));
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut dialog.name)
                        .desired_width(320.0)
                        .font(theme::mono(13.0)),
                );
                ui.add_space(6.0);
                ui.checkbox(&mut dialog.include_data, "Include data");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui
                        .add_enabled(!self.read_only, egui::Button::new("Clone"))
                        .clicked()
                    {
                        go = true;
                    }
                });
            });
        if cancel || !open {
            self.clone_dialog = None;
        } else if go {
            self.run_clone();
        }
    }

    fn show_destructive_dialog(&mut self, ctx: &egui::Context) {
        if self.destructive.is_none() {
            return;
        }
        if super::menu::consume_escape(ctx) {
            self.destructive = None;
            return;
        }
        let Some(action) = self.destructive.as_ref().map(|dialog| dialog.action) else {
            return;
        };
        let title = match action {
            DestructiveAction::Truncate => "Truncate",
            DestructiveAction::Delete => "Delete",
        };
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new(title)
            .id(egui::Id::unique(("destructive", title)))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .min_width(420.0)
            .max_width(640.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let Some(dialog) = self.destructive.as_mut() else {
                    return;
                };
                let pal = theme::palette(ui.visuals().dark_mode);
                ui.set_max_width(620.0);
                ui.label("This runs the statement below.");
                if dialog.engine == EngineKind::Postgres {
                    ui.checkbox(&mut dialog.cascade, "CASCADE");
                }
                let sql = destructive_sql(dialog);
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(pal.input)
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(220.0)
                            .show(ui, |ui| {
                                ui.set_max_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(sql)
                                            .font(theme::mono(12.5))
                                            .color(pal.text),
                                    )
                                    .wrap(),
                                );
                            });
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui
                        .add_enabled(!self.read_only, egui::Button::new(title))
                        .clicked()
                    {
                        go = true;
                    }
                });
            });
        if cancel || !open {
            self.destructive = None;
        } else if go {
            self.run_destructive();
        }
    }

    fn show_confirm_query_dialog(&mut self, ctx: &egui::Context) {
        if self.confirm_query.is_none() {
            return;
        }
        if super::menu::consume_escape(ctx) {
            self.confirm_query = None;
            return;
        }
        let mut open = true;
        let mut proceed = false;
        let mut cancel = false;
        let pal = theme::palette(ctx.theme() == egui::Theme::Dark);

        egui::Window::new("⚠️ Production Safe Mode Warning")
            .id(egui::Id::unique("confirm-query-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .min_width(420.0)
            .max_width(680.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                let Some(dialog) = self.confirm_query.as_ref() else {
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("⚠️ CRITICAL SAFETY NOTICE")
                            .color(theme::hex(0xff5d5d))
                            .strong()
                            .size(13.0),
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    "You are connected to a database flagged as PRODUCTION.\nThis statement was intercepted because it performs a potentially destructive operation:",
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(&dialog.warning)
                        .color(theme::hex(0xff5d5d))
                        .strong()
                        .size(12.5),
                );
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(pal.input)
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(160.0)
                            .show(ui, |ui| {
                                ui.set_max_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&dialog.sql_preview)
                                            .font(theme::mono(12.5))
                                            .color(pal.text),
                                    )
                                    .wrap(),
                                );
                            });
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel (Esc)").clicked() {
                        cancel = true;
                    }
                    ui.add_space(8.0);
                    let button = egui::Button::new(
                        egui::RichText::new("Execute Anyway on Production")
                            .color(Color32::WHITE)
                            .strong(),
                    )
                    .fill(theme::hex(0xd1242f));
                    if ui.add(button).clicked() {
                        proceed = true;
                    }
                });
            });

        if cancel || !open {
            self.confirm_query = None;
        } else if proceed {
            if let Some(dialog) = self.confirm_query.take() {
                if let Some(tab) = self.tabs.get(dialog.tab_index) {
                    let script = if dialog.all {
                        tab.sql.trim().to_string()
                    } else {
                        super::statement_at(&tab.sql, tab.cursor)
                    };
                    let statements = if dialog.all {
                        tablex_core::split_statements(&script)
                    } else {
                        vec![script]
                    };
                    self.execute_editor_pages(dialog.tab_index, statements);
                }
            }
        }
    }

    fn show_shortcuts_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts {
            return;
        }
        if super::menu::consume_escape(ctx) {
            self.show_shortcuts = false;
            return;
        }
        let mut open = true;
        let pal = theme::palette(ctx.theme() == egui::Theme::Dark);

        egui::Window::new("Keyboard Shortcuts")
            .id(egui::Id::unique("shortcuts-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .min_width(450.0)
            .max_width(700.0)
            .default_height(500.0)
            .min_height(350.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .title_frame(theme::sheet_title_frame(ctx))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Search:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.shortcut_filter)
                            .desired_width(260.0)
                            .hint_text("Filter shortcuts…"),
                    );
                    if !self.shortcut_filter.is_empty() && ui.small_button("Clear").clicked() {
                        self.shortcut_filter.clear();
                    }
                });
                ui.add_space(8.0);

                let shortcuts = [
                    ("Query Editor", "⌘ Return", "Run current statement under cursor"),
                    ("Query Editor", "⇧ ⌘ Return", "Run all statements in query"),
                    ("Query Editor", "⌘ I", "Beautify / format SQL query"),
                    ("Query Editor", "⌘ /", "Toggle line comment"),
                    ("Query Editor", "⌥ ⌘ /", "Toggle block comment"),
                    ("Query Editor", "⌘ F", "Find in editor / quick find"),
                    ("Query Editor", "⌘ E", "New SQL Query tab"),
                    ("Data Grid", "⌘ S", "Commit pending edits to database"),
                    ("Data Grid", "⌘ Z", "Undo cell edit"),
                    ("Data Grid", "⇧ ⌘ Z", "Redo cell edit"),
                    ("Data Grid", "⌘ D", "Duplicate selected row"),
                    ("Data Grid", "⌘ Backspace", "Delete selected row(s)"),
                    ("Data Grid", "⌘ C", "Copy cell / row as TSV"),
                    ("Data Grid", "⌘ V", "Paste clipboard text into cell"),
                    ("Data Grid", "⇧ ⌘ E", "Export table (CSV, JSON, Excel, SQL Dump)"),
                    ("Navigation", "⌘ T", "New tab"),
                    ("Navigation", "⌘ W", "Close active tab"),
                    ("Navigation", "⌘ P", "Open Anything (search tables, views, columns)"),
                    ("Navigation", "⌘ R", "Reload workspace"),
                    ("Navigation", "⌥ ⌘ R", "Reload active tab"),
                    ("Navigation", "⌘ [ / ⌘ ]", "Select previous / next tab"),
                    ("Navigation", "⇧ ⌘ D", "Split pane right"),
                    ("Navigation", "⌥ ⌘ D", "Split pane down"),
                    ("Navigation", "⇧ ⌘ W", "Close split pane"),
                    ("General", "⌘ ,", "Open Settings"),
                    ("General", "⇧ ⌘ /  or  F1", "Open this Keyboard Shortcuts cheat sheet"),
                ];

                let filter = self.shortcut_filter.to_lowercase();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut current_group = "";
                    for (group, raw_key, desc) in shortcuts {
                        #[cfg(target_os = "macos")]
                        let key = raw_key.to_string();
                        #[cfg(not(target_os = "macos"))]
                        let key = raw_key
                            .replace("⇧ ", "Shift+")
                            .replace("⌥ ", "Alt+")
                            .replace("⌘ ", "Ctrl+");
                        if !filter.is_empty()
                            && !key.to_lowercase().contains(&filter)
                            && !desc.to_lowercase().contains(&filter)
                            && !group.to_lowercase().contains(&filter)
                        {
                            continue;
                        }

                        if group != current_group {
                            current_group = group;
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(group)
                                    .strong()
                                    .color(pal.accent)
                                    .size(13.0),
                            );
                            ui.separator();
                        }

                        ui.horizontal(|ui| {
                            let (badge_rect, _) = ui.allocate_exact_size(
                                egui::vec2(120.0, 22.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                badge_rect,
                                CornerRadius::same(4),
                                pal.input,
                            );
                            ui.painter().rect_stroke(
                                badge_rect,
                                CornerRadius::same(4),
                                Stroke::new(1.0, pal.separator),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().text(
                                badge_rect.center(),
                                Align2::CENTER_CENTER,
                                key,
                                theme::mono(11.5),
                                pal.text,
                            );
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(desc).color(pal.text).size(12.0));
                        });
                        ui.add_space(2.0);
                    }
                });
            });

        if !open {
            self.show_shortcuts = false;
        }
    }
}

enum ItemLive {
    Connecting,
    Connected,
    Failed(String),
}

enum NewItem {
    None,
    Table,
    View,
    Function,
    Group,
    Database,
    Schema,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CreateKind {
    Table,
    View,
    Function,
    Database,
    Schema,
}

fn function_create_enabled(engine: EngineKind) -> bool {
    matches!(engine, EngineKind::Postgres | EngineKind::Mysql)
}

fn create_template(engine: EngineKind, kind: CreateKind, schema: &str) -> String {
    if engine.is_redis() {
        return String::new();
    }
    let object = match kind {
        CreateKind::Table => "new_table",
        CreateKind::View => "new_view",
        CreateKind::Function => "new_function",
        CreateKind::Database => "new_database",
        CreateKind::Schema => "new_schema",
    };
    let qualify =
        |ident: &str| qualified_name(engine, schema, ident).unwrap_or_else(|_| ident.to_string());
    let qualified = qualify(object);
    match kind {
        CreateKind::Table => {
            let (id_ty, name_ty) = match engine {
                EngineKind::Mysql => ("BIGINT NOT NULL PRIMARY KEY", "VARCHAR(255)"),
                EngineKind::Postgres => ("integer PRIMARY KEY", "text"),
                EngineKind::Sqlite => ("INTEGER PRIMARY KEY", "TEXT"),
                EngineKind::SqlServer => ("BIGINT NOT NULL PRIMARY KEY", "NVARCHAR(255)"),
                EngineKind::Redis => ("", ""),
            };
            format!("CREATE TABLE {qualified} (\n    id {id_ty},\n    name {name_ty}\n);")
        }
        CreateKind::View => {
            let source = qualify("new_table");
            format!("CREATE VIEW {qualified} AS\nSELECT\n    *\nFROM\n    {source};")
        }
        CreateKind::Function => match engine {
            EngineKind::Postgres => format!(
                "CREATE OR REPLACE FUNCTION {qualified}()\nRETURNS text\nLANGUAGE sql\nAS $$\nSELECT 'ok';\n$$;"
            ),
            EngineKind::Mysql => format!(
                "CREATE FUNCTION {qualified}()\nRETURNS VARCHAR(255)\nDETERMINISTIC\nBEGIN\n    RETURN 'ok';\nEND;"
            ),
            EngineKind::Sqlite | EngineKind::SqlServer | EngineKind::Redis => String::new(),
        },
        CreateKind::Database => match engine {
            EngineKind::Mysql => "CREATE DATABASE `new_database` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;".to_string(),
            EngineKind::Postgres => "CREATE DATABASE new_database ENCODING 'UTF8';".to_string(),
            EngineKind::SqlServer => "CREATE DATABASE new_database;".to_string(),
            EngineKind::Sqlite => "-- SQLite databases are created automatically when opening a file path.".to_string(),
            EngineKind::Redis => "-- Redis databases are numbered 0 to 15 (e.g. SELECT 1).".to_string(),
        },
        CreateKind::Schema => match engine {
            EngineKind::Postgres => "CREATE SCHEMA new_schema;".to_string(),
            EngineKind::SqlServer => "CREATE SCHEMA new_schema;".to_string(),
            EngineKind::Mysql => "CREATE SCHEMA `new_schema`;".to_string(),
            EngineKind::Sqlite => "-- SQLite schemas: ATTACH DATABASE 'path/to/db' AS new_schema;".to_string(),
            EngineKind::Redis => String::new(),
        },
    }
}

fn format_log_block(at: &str, sql: &str) -> String {
    let body = if sql.trim_start().starts_with("--") {
        sql.trim().to_string()
    } else {
        super::beautify_sql(sql)
    };
    format!("-- {at}\n{body}")
}

fn pending_for_entry(entry: crate::value_menu::ValueMenuEntry) -> Option<table_sql::PendingValue> {
    use crate::value_menu::ValueMenuEntry;
    match entry {
        ValueMenuEntry::Null => Some(table_sql::PendingValue::Null),
        ValueMenuEntry::Empty => Some(table_sql::PendingValue::Text(String::new())),
        ValueMenuEntry::Default => Some(table_sql::PendingValue::Default),
        ValueMenuEntry::Now => Some(table_sql::PendingValue::Now),
        ValueMenuEntry::True => Some(table_sql::PendingValue::Bool(true)),
        ValueMenuEntry::False => Some(table_sql::PendingValue::Bool(false)),
        ValueMenuEntry::GenerateUuid => Some(table_sql::PendingValue::Text(
            uuid::Uuid::new_v4().to_string(),
        )),
        ValueMenuEntry::Separator
        | ValueMenuEntry::DatePicker
        | ValueMenuEntry::JsonEditor
        | ValueMenuEntry::ManualInput
        | ValueMenuEntry::Copy
        | ValueMenuEntry::Paste
        | ValueMenuEntry::OpenEditor
        | ValueMenuEntry::FollowForeignKey => None,
    }
}

fn menu_row(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    if !enabled {
        let pal = theme::palette(ui.visuals().dark_mode);
        let width = ui.available_width().max(220.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::hover());
        ui.painter().text(
            rect.left_center() + egui::vec2(10.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            theme::ui(13.0),
            pal.text_faint,
        );
        return false;
    }
    overflow_row(ui, label).clicked()
}

fn group_header(ui: &mut egui::Ui, title: &str, open: bool) -> bool {
    let pal = theme::palette(ui.visuals().dark_mode);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.hover);
    }
    let chevron = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    icons::paint(
        ui.painter(),
        Rect::from_min_size(rect.min + egui::vec2(2.0, 4.0), egui::vec2(16.0, 16.0)),
        chevron,
        pal.text_faint,
    );
    let mut painter = ui.painter().clone();
    painter.shrink_clip_rect(rect.shrink2(egui::vec2(22.0, 0.0)));
    painter.text(
        rect.left_center() + egui::vec2(22.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        theme::semi(12.0),
        pal.text,
    );
    if response.clicked() {
        !open
    } else {
        open
    }
}

struct FieldMenuAction {
    entry: crate::value_menu::ValueMenuEntry,
    name: String,
    index: usize,
    draft: String,
    copy: String,
    type_name: String,
    anchor: egui::Rect,
}

/// Sidebar call site for the shared value menu. The grid builds the same model.
pub(crate) fn sidebar_value_menu(
    spec: &crate::value_menu::ValueMenuSpec<'_>,
) -> Vec<crate::value_menu::ValueMenuItem> {
    crate::value_menu::items(spec)
}

fn field_is_dirty(tab: &super::Tab, base: usize, row: usize, column: &str) -> bool {
    if row >= base {
        tab.pending_inserts
            .get(row - base)
            .is_some_and(|cells| cells.contains_key(column))
    } else {
        tab.pending
            .get(&row)
            .is_some_and(|cells| cells.contains_key(column))
    }
}

fn bool_field_label(field: &FieldRow) -> String {
    if field.hint == "(multiple values)" {
        return "(multiple values)".into();
    }
    if let Some(token) = crate::value_menu::bool_token_of_text(&field.draft) {
        return match token {
            crate::value_menu::BoolToken::True => "TRUE".into(),
            crate::value_menu::BoolToken::False => "FALSE".into(),
            crate::value_menu::BoolToken::Null => "NULL".into(),
            crate::value_menu::BoolToken::Default => "DEFAULT".into(),
        };
    }
    if field.draft.is_empty() {
        "NULL".into()
    } else {
        field.draft.clone()
    }
}

struct FieldRow {
    name: String,
    type_name: String,
    index: usize,
    draft: String,
    hint: String,
    copy: String,
    dirty: bool,
    multiline: bool,
    nullable: bool,
    has_default: bool,
    hidden_null: bool,
    boolean: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OverflowAction {
    None,
    Backup,
    Restore,
    Cancel,
    Users,
    Overview,
    Customize,
    Diagram,
}

pub(super) struct ToolbarCommand {
    pub open_connections: bool,
    pub refresh: bool,
    pub disconnect: bool,
    pub open_import: bool,
    pub toggle_theme: bool,
    pub toggle_read_only: bool,
    pub quick_look: bool,
    pub open_anything: bool,
    pub metrics: bool,
    pub new_sql: bool,
    pub back: bool,
    pub forward: bool,
    pub overflow: OverflowAction,
    pub schema_pick: Option<Option<String>>,
    pub database_pick: Option<String>,
}

impl TableXApp {
    pub(super) fn switch_database(&mut self, connection_id: Uuid, database: String) {
        let Some(mut config) = self.store.get(connection_id).cloned() else {
            return;
        };
        if self
            .live
            .get(&connection_id)
            .and_then(|live| live.active_database.as_deref())
            == Some(database.as_str())
        {
            return;
        }
        super::hydrate_connection(self.store.path(), &mut config);
        self.status = format!("Switching to database {database}…");
        self.engine.switch_database(config, database);
        self.request_tick();
    }

    pub(super) fn apply_toolbar_commands(&mut self, command: ToolbarCommand) {
        if let Some(db) = command.database_pick {
            if let Some(id) = self.focus_id() {
                self.switch_database(id, db);
            }
        }
        if let Some(focus) = command.schema_pick {
            match focus {
                Some(name) => {
                    if let Some(id) = self.focus_id() {
                        self.select_schema(id, name.clone());
                    }
                    self.push_toast(format!("Showing schema {name}"));
                }
                None => {
                    self.schema_focus = None;
                    if let Some(id) = self.focus_id() {
                        self.schema_focus_for = Some(id);
                    }
                    self.push_toast("Showing every schema");
                }
            }
        }
        if command.open_connections {
            self.screen = super::Screen::Welcome;
            self.status = "Choose a connection".into();
        }
        if command.quick_look {
            self.toggle_quick_look();
        }
        if command.metrics {
            self.show_metrics();
        }
        if command.open_anything {
            self.apply_menu(super::menu::MenuAction::OpenAnything);
        }
        if command.new_sql {
            self.new_query();
        }
        if command.back {
            self.apply_menu(super::menu::MenuAction::Back);
        }
        if command.forward {
            self.apply_menu(super::menu::MenuAction::Forward);
        }
        match command.overflow {
            OverflowAction::None => {}
            OverflowAction::Backup => self.backup_selected(),
            OverflowAction::Restore => self.restore_selected(),
            OverflowAction::Cancel => self.cancel_running_queries(),
            OverflowAction::Users => self.open_user_admin(),
            OverflowAction::Overview => self.show_workspace_overview(),
            OverflowAction::Customize => self.open_toolbar_custom(),
            OverflowAction::Diagram => self.open_diagram(),
        }
        if command.toggle_read_only {
            self.read_only = !self.read_only;
            let message = if self.read_only {
                "Read-only is on. Changes are blocked."
            } else {
                "Read-only is off."
            };
            self.push_toast(message);
        }
        if command.refresh {
            if let Some(id) = self.focus_id() {
                if self.is_connected(id) {
                    if let Some(live) = self.live.get_mut(&id) {
                        for node in &mut live.schemas {
                            node.relations = None;
                            node.loading = false;
                            node.error = None;
                        }
                    }
                    self.log_schema_list(id);
                    self.engine.refresh_schemas(id);
                    self.request_tick();
                }
            }
        }
        if command.disconnect {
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
        if command.open_import {
            self.open_import();
        }
        if command.toggle_theme {
            self.set_theme(self.store.theme().toggled());
        }
    }

    fn note_clicked_cell(&mut self, tab_id: u64, cell: Option<(usize, usize)>) {
        if let Some((row, column)) = cell {
            self.encoding_focus = Some((tab_id, row, column));
        }
    }
}

pub(super) fn overflow_menu_rows(ui: &mut egui::Ui, theme_label: &str) -> (OverflowAction, bool) {
    ui.set_min_width(252.0);
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut action = OverflowAction::None;
    let mut theme = false;
    if overflow_row(ui, "Backup database…").clicked() {
        action = OverflowAction::Backup;
    }
    if overflow_row(ui, "Restore database…").clicked() {
        action = OverflowAction::Restore;
    }
    overflow_separator(ui);
    if overflow_row(ui, "Cancel running queries…").clicked() {
        action = OverflowAction::Cancel;
    }
    if overflow_row(ui, "Database user management…").clicked() {
        action = OverflowAction::Users;
    }
    overflow_separator(ui);
    if overflow_row(ui, "Workspace overview").clicked() {
        action = OverflowAction::Overview;
    }
    if overflow_row(ui, "View as ER Diagram").clicked() {
        action = OverflowAction::Diagram;
    }
    if overflow_row(ui, "Customize Toolbar…").clicked() {
        action = OverflowAction::Customize;
    }
    overflow_separator(ui);
    if overflow_row(ui, theme_label).clicked() {
        theme = true;
    }
    (action, theme)
}

fn overflow_row(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let width = ui.available_width().max(240.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.accent);
    }
    ui.painter().text(
        rect.left_center() + egui::vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::ui(13.0),
        if response.hovered() {
            Color32::WHITE
        } else {
            pal.text
        },
    );
    response
}

fn overflow_separator(ui: &mut egui::Ui) {
    let pal = theme::palette(ui.visuals().dark_mode);
    ui.add_space(4.0);
    let rect = ui.available_rect_before_wrap();
    let (line, _) = ui.allocate_exact_size(egui::vec2(rect.width(), 1.0), Sense::hover());
    ui.painter().hline(
        line.x_range().shrink(8.0),
        line.center().y,
        Stroke::new(1.0, pal.separator),
    );
    ui.add_space(4.0);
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

const FOOTER_GAP: f32 = 8.0;
const FOOTER_ICON: f32 = 28.0;
const FOOTER_PAGER_W: f32 = 34.0 * 3.0;
const FOOTER_MODE_SEG: f32 = 62.0;

/// How a table footer spends a narrow row. The wide row (count included) is
/// [`FooterFit::Full`] and keeps the original centered layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FooterFit {
    Full,
    NoCount,
    Icons,
    Clip,
}

struct FooterBudget {
    left: f32,
    right_text: f32,
    right_icons: f32,
    count: f32,
}

struct CompactFooterHits {
    mode_pick: Option<TableMode>,
    structure_pick: Option<TableMode>,
    add_clicked: bool,
    commit_clicked: bool,
    discard_clicked: bool,
    page_delta: i64,
    go: bool,
    filters_clicked: bool,
    columns_clicked: bool,
}

struct CompactFooterInput<'a> {
    dirty_count: usize,
    can_prev: bool,
    can_next: bool,
    filters_open: bool,
    columns_open: bool,
    limit_open: &'a mut bool,
    limit_draft: &'a mut String,
    offset_draft: &'a mut String,
    limit: u64,
    offset: u64,
    pane_id: u64,
    tab_id: u64,
    pal: theme::Palette,
}

enum FooterGlyph {
    Filter,
    Columns,
}

fn footer_text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), theme::ui(12.5), Color32::WHITE)
        .size()
        .x
}

fn footer_button_width(ui: &egui::Ui, label: &str) -> f32 {
    footer_text_width(ui, label) + 28.0
}

fn plus_button_width(ui: &egui::Ui, label: &str) -> f32 {
    footer_text_width(ui, label) + 40.0
}

fn sum_with_gaps(widths: &[f32], gap: f32) -> f32 {
    if widths.is_empty() {
        0.0
    } else {
        widths.iter().sum::<f32>() + gap * (widths.len() - 1) as f32
    }
}

fn filters_button_width(ui: &egui::Ui) -> f32 {
    footer_text_width(ui, "Filters") + 38.0
}

fn footer_budget(
    ui: &egui::Ui,
    mode: TableMode,
    allow_structure: bool,
    dirty_count: usize,
    count: &str,
    add_label: &str,
) -> FooterBudget {
    let mut left = Vec::new();
    let segments = if allow_structure { 4.0 } else { 1.0 };
    left.push(FOOTER_MODE_SEG * segments);
    if allow_structure {
        left.push(plus_button_width(ui, add_label));
    }
    if dirty_count > 0 && mode == TableMode::Data {
        left.push(footer_button_width(ui, "Commit"));
        left.push(footer_button_width(ui, "Discard"));
    }
    FooterBudget {
        left: sum_with_gaps(&left, FOOTER_GAP),
        right_text: sum_with_gaps(
            &[
                filters_button_width(ui),
                footer_button_width(ui, "Columns"),
                FOOTER_PAGER_W,
            ],
            FOOTER_GAP,
        ),
        right_icons: sum_with_gaps(&[FOOTER_ICON, FOOTER_ICON, FOOTER_PAGER_W], FOOTER_GAP),
        count: footer_text_width(ui, count),
    }
}

fn footer_fit(available: f32, budget: &FooterBudget) -> FooterFit {
    let gap = FOOTER_GAP;
    // Half a point absorbs font rounding so a row that actually fits stays full.
    let available = available + 0.5;
    if budget.left + gap + budget.count + gap + budget.right_text <= available {
        FooterFit::Full
    } else if budget.left + gap + budget.right_text <= available {
        FooterFit::NoCount
    } else if budget.left + gap + budget.right_icons <= available {
        FooterFit::Icons
    } else {
        FooterFit::Clip
    }
}

/// Visible widths measured from the left of the footer content.
/// The left lane ends at or before the right lane starts.
fn footer_lanes(available: f32, left: f32, right: f32, gap: f32) -> (f32, f32) {
    let available = available.max(0.0);
    let left = left.max(0.0);
    let right = right.max(0.0);
    let gap = gap.max(0.0);
    if left + gap + right <= available {
        (left, (available - right).max(left + gap))
    } else if left + gap < available {
        (left, left + gap)
    } else {
        (available, available)
    }
}

fn footer_lane(
    ui: &mut egui::Ui,
    rect: Rect,
    salt: impl std::hash::Hash + std::fmt::Debug,
    rtl: bool,
) -> egui::Ui {
    let layout = if rtl {
        Layout::right_to_left(egui::Align::Center)
    } else {
        Layout::left_to_right(egui::Align::Center)
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout).id_salt(salt));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.x = FOOTER_GAP;
    child
}

fn paint_compact_table_footer(
    ui: &mut egui::Ui,
    fit: FooterFit,
    budget: &FooterBudget,
    mode: TableMode,
    allow_structure: bool,
    add_label: &str,
    input: &mut CompactFooterInput<'_>,
) -> CompactFooterHits {
    let mut hits = CompactFooterHits {
        mode_pick: None,
        structure_pick: None,
        add_clicked: false,
        commit_clicked: false,
        discard_clicked: false,
        page_delta: 0,
        go: false,
        filters_clicked: false,
        columns_clicked: false,
    };
    let icons = fit != FooterFit::NoCount;
    let right_nat = if icons {
        budget.right_icons
    } else {
        budget.right_text
    };
    let origin = ui.max_rect();
    let (left_end, right_start) = footer_lanes(origin.width(), budget.left, right_nat, FOOTER_GAP);
    let left_rect = Rect::from_min_size(origin.min, egui::vec2(left_end, origin.height()));
    if left_rect.width() >= 1.0 {
        let mut left = footer_lane(
            ui,
            left_rect,
            ("footer-left", input.pane_id, input.tab_id),
            false,
        );
        hits.mode_pick = mode_control(
            &mut left,
            mode,
            allow_structure,
            input.pane_id,
            input.tab_id,
        );
        if allow_structure && plus_button(&mut left, add_label).clicked() {
            hits.add_clicked = true;
        }
        if input.dirty_count > 0 && mode == TableMode::Data {
            if footer_button(&mut left, "Commit", true).clicked() {
                hits.commit_clicked = true;
            }
            if footer_button(&mut left, "Discard", false).clicked() {
                hits.discard_clicked = true;
            }
        }
    }
    let right_rect = Rect::from_min_max(
        egui::pos2(origin.min.x + right_start, origin.min.y),
        origin.max,
    );
    if right_rect.width() >= 1.0 {
        let mut right = footer_lane(
            ui,
            right_rect,
            ("footer-right", input.pane_id, input.tab_id),
            true,
        );
        let pager = pager_control(
            &mut right,
            input.can_prev,
            input.can_next,
            *input.limit_open,
            input.pane_id,
            input.tab_id,
        );
        if pager.prev.clicked() && input.can_prev {
            hits.page_delta = -1;
        }
        if pager.next.clicked() && input.can_next {
            hits.page_delta = 1;
        }
        if pager.gear.clicked() {
            *input.limit_open = !*input.limit_open;
            if *input.limit_open {
                *input.limit_draft = input.limit.to_string();
                *input.offset_draft = if input.offset == 0 {
                    String::new()
                } else {
                    input.offset.to_string()
                };
            }
        }
        if *input.limit_open {
            let pal = input.pal;
            egui::Popup::from_response(&pager.gear)
                .open_bool(input.limit_open)
                .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
                .align(egui::RectAlign::TOP_END)
                .gap(8.0)
                .width(236.0)
                .show(|ui| {
                    ui.set_min_width(220.0);
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [64.0, 24.0],
                            egui::Label::new(egui::RichText::new("Limit").color(pal.text)),
                        );
                        ui.add(
                            egui::TextEdit::singleline(input.limit_draft)
                                .desired_width(128.0)
                                .font(theme::mono(13.0)),
                        );
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [64.0, 24.0],
                            egui::Label::new(egui::RichText::new("Offset").color(pal.text)),
                        );
                        ui.add(
                            egui::TextEdit::singleline(input.offset_draft)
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
                        hits.go = true;
                    }
                });
        }
        if icons {
            if footer_icon_button(
                &mut right,
                FooterGlyph::Columns,
                "Columns",
                input.columns_open,
            )
            .clicked()
            {
                hits.columns_clicked = true;
            }
            if footer_icon_button(
                &mut right,
                FooterGlyph::Filter,
                "Filters",
                input.filters_open,
            )
            .clicked()
            {
                hits.filters_clicked = true;
            }
        } else {
            if footer_button(&mut right, "Columns", input.columns_open).clicked() {
                hits.columns_clicked = true;
            }
            if footer_button(&mut right, "Filters", input.filters_open).clicked() {
                hits.filters_clicked = true;
            }
        }
    }
    hits
}

fn footer_icon_button(
    ui: &mut egui::Ui,
    glyph: FooterGlyph,
    tip: &str,
    active: bool,
) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(FOOTER_ICON, FOOTER_ICON), Sense::click());
    let fill = if active {
        pal.elevated
    } else if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0));
    paint_footer_glyph(ui.painter(), icon_rect, glyph, pal.text);
    response.on_hover_text(tip)
}

fn paint_footer_glyph(painter: &egui::Painter, rect: Rect, glyph: FooterGlyph, color: Color32) {
    let stroke_w = (rect.width() * (2.0 / 24.0)).max(1.15);
    let stroke = Stroke::new(stroke_w, color);
    let map =
        |x: f32, y: f32| rect.min + egui::vec2(x / 24.0 * rect.width(), y / 24.0 * rect.height());
    match glyph {
        FooterGlyph::Filter => {
            let points = [
                (22.0, 3.0),
                (2.0, 3.0),
                (10.0, 12.46),
                (10.0, 19.0),
                (14.0, 21.0),
                (14.0, 12.46),
                (22.0, 3.0),
            ];
            for pair in points.windows(2) {
                painter.line_segment(
                    [map(pair[0].0, pair[0].1), map(pair[1].0, pair[1].1)],
                    stroke,
                );
            }
        }
        FooterGlyph::Columns => {
            let bounds = Rect::from_min_max(map(3.0, 3.0), map(21.0, 21.0));
            painter.rect_stroke(bounds, CornerRadius::ZERO, stroke, StrokeKind::Inside);
            painter.line_segment([map(9.0, 3.0), map(9.0, 21.0)], stroke);
            painter.line_segment([map(15.0, 3.0), map(15.0, 21.0)], stroke);
        }
    }
}

const FILTER_PANEL_PAD_X: f32 = 14.0;
const FILTER_PANEL_PAD_Y: f32 = 14.0;
const FILTER_ROW_H: f32 = 28.0;
const FILTER_ROW_GAP: f32 = 8.0;
const FILTER_ACTIONS_GAP: f32 = 12.0;
const FILTER_ACTIONS_H: f32 = 28.0;
const FILTER_PANEL_MAX_H: f32 = 240.0;

fn filter_panel_height(row_count: usize) -> f32 {
    let rows = row_count.max(1) as f32;
    let rows_h = rows * FILTER_ROW_H + (rows - 1.0) * FILTER_ROW_GAP;
    let total = FILTER_PANEL_PAD_Y * 2.0 + rows_h + FILTER_ACTIONS_GAP + FILTER_ACTIONS_H;
    total.min(FILTER_PANEL_MAX_H)
}

/// Filter value field. Enter applies the row and leaves the caret here
/// until the user clicks somewhere else.
fn filter_value_editor(ui: &mut egui::Ui, id: egui::Id, value: &mut String) -> bool {
    // Leave room for the "+" and "−" row buttons plus spacing.
    let reserve = FILTER_ROW_H * 2.0 + 16.0;
    let width = (ui.available_width() - reserve).clamp(120.0, 380.0);
    let response = ui.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .desired_width(width)
            .margin(Margin::symmetric(8, 5))
            .hint_text("Value")
            // Default single-line behavior surrenders focus on Enter. TablePlus
            // keeps the caret in the value so the next key does not hit the grid.
            // Do not call `request_focus` here: that replaces the field's arrow
            // and Escape filter with an empty one, so the next arrow moves focus
            // onto chrome (and Space then toggles that control).
            .return_key(None),
    );
    // A click on the grid (or any other control) gives the grid the keyboard.
    // This runs after the grid paints, so it still wins if an earlier widget
    // left the caret here.
    if pointer_click_outside(ui, response.rect) {
        response.surrender_focus();
        return false;
    }
    table_sql::filter_value_enter_applies(
        response.has_focus(),
        ui.input(|input| input.key_pressed(egui::Key::Enter)),
    )
}

fn pointer_click_outside(ui: &egui::Ui, rect: egui::Rect) -> bool {
    ui.input(|input| {
        input.pointer.primary_clicked()
            && input
                .pointer
                .interact_pos()
                .is_some_and(|pos| !rect.contains(pos))
    })
}

fn footer_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::ui(12.5);
    let color = pal.text;
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let width = galley.size().x + 28.0;
    // Not focusable. A focused Commit button treats Space as a click, which
    // after a save toasts "Nothing to commit." and never toggles the cell.
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::CLICK);
    let fill = if active {
        pal.elevated
    } else if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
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

fn pager_control(
    ui: &mut egui::Ui,
    can_prev: bool,
    can_next: bool,
    gear_open: bool,
    pane_id: u64,
    tab_id: u64,
) -> PagerHits {
    let pal = theme::palette(ui.visuals().dark_mode);
    let height = 28.0;
    let seg = 34.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(seg * 3.0, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, pal.button);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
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
        let tip = match index {
            0 => "Previous page",
            1 => "Next page",
            _ => "Page limit & offset",
        };
        let response = ui
            .interact(
                piece,
                ui.scope_id().with(("pager", pane_id, tab_id, index)),
                Sense::click(),
            )
            .on_hover_text(tip);
        let enabled = match index {
            0 => can_prev,
            1 => can_next,
            _ => true,
        };
        if index == 2 && (gear_open || response.hovered()) {
            ui.painter()
                .rect_filled(piece.shrink(2.0), CornerRadius::ZERO, pal.hover);
        } else if response.hovered() && enabled {
            ui.painter()
                .rect_filled(piece.shrink(2.0), CornerRadius::ZERO, pal.hover);
        }
        let color = if enabled { pal.text } else { pal.text_faint };
        let icon_rect = Rect::from_center_size(piece.center(), egui::vec2(16.0, 16.0));
        let icon = match index {
            0 => Icon::ChevronLeft,
            1 => Icon::ChevronRight,
            _ => Icon::Sliders,
        };
        icons::paint(ui.painter(), icon_rect, icon, color);
        hits.push(response);
    }
    PagerHits {
        prev: hits.remove(0),
        next: hits.remove(0),
        gear: hits.remove(0),
    }
}

fn filters_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let font = theme::ui(12.5);
    let color = pal.text;
    let galley = ui.painter().layout_no_wrap("Filters".to_owned(), font, color);
    let width = galley.size().x + 38.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::CLICK);
    let fill = if active {
        pal.elevated
    } else if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.min.x + 14.0, rect.center().y),
        egui::vec2(14.0, 14.0),
    );
    icons::paint(ui.painter(), icon_rect, Icon::Search, color);
    ui.painter().galley(
        egui::pos2(rect.min.x + 24.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    response.on_hover_text("Filter table rows")
}

fn mode_control(
    ui: &mut egui::Ui,
    current: TableMode,
    allow_structure: bool,
    pane_id: u64,
    tab_id: u64,
) -> Option<TableMode> {
    let pal = theme::palette(ui.visuals().dark_mode);
    let modes: &[TableMode] = if allow_structure {
        &[TableMode::Data, TableMode::Structure, TableMode::Index, TableMode::Relation]
    } else {
        &[TableMode::Data]
    };
    let labels: &[&str] = if allow_structure {
        &["Data", "Structure", "Index", "Relation"]
    } else {
        &["Keys"]
    };
    let height = 28.0;
    let seg = FOOTER_MODE_SEG;
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(seg * modes.len() as f32, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, pal.input);
    let mut picked = None;
    for (index, mode) in modes.iter().enumerate() {
        let piece = Rect::from_min_size(
            egui::pos2(rect.min.x + seg * index as f32, rect.min.y),
            egui::vec2(seg, height),
        )
        .shrink(2.0);
        let response = ui.interact(
            piece,
            ui.scope_id().with(("table-mode", pane_id, tab_id, index)),
            Sense::click(),
        );
        if *mode == current {
            ui.painter()
                .rect_filled(piece, CornerRadius::ZERO, pal.elevated);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(piece, CornerRadius::ZERO, pal.hover);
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
        if response.clicked() && allow_structure {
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
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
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
    response.on_hover_text(format!("Add new {}", label.to_lowercase()))
}

fn small_mark(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(FILTER_ROW_H, FILTER_ROW_H), Sense::click());
    let fill = if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::ui(14.0),
        pal.text,
    );
    response
}

fn next_cell(
    row: i32,
    column: i32,
    row_delta: i32,
    col_delta: i32,
    rows: i32,
    cols: i32,
) -> (i32, i32) {
    if cols <= 0 || rows <= 0 {
        return (row, column);
    }
    let mut next_row = row + row_delta;
    let mut next_col = column + col_delta;
    if col_delta > 0 && next_col >= cols {
        next_col = 0;
        next_row += 1;
    } else if col_delta < 0 && next_col < 0 {
        next_col = cols - 1;
        next_row -= 1;
    }
    if next_row < 0 || next_row >= rows || next_col < 0 || next_col >= cols {
        return (row, column);
    }
    (next_row, next_col)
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
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    if !primary {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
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

pub(super) fn paint_status_pill(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    environment: Environment,
    dark: bool,
) {
    let (fill, fg) = theme::tag_pill_colors(environment, dark);
    let mut painter = painter.clone();
    painter.shrink_clip_rect(rect);
    // Crisp rect for toolbar status chip (no rounded corners).
    painter.rect_filled(rect, CornerRadius::ZERO, fill);
    painter.shrink_clip_rect(rect.shrink2(egui::vec2(10.0, 2.0)));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::mono(12.0),
        fg,
    );
}

/// `PRODUCTION | MySQL 8.0.42 : TLSv1.3 : user : database : table`
///
/// `active` is the sidebar schema. MySQL and Redis replace the database
/// segment with it. Postgres and SQL Server append it after the database.
pub(super) fn pill_text(
    config: &ConnectionConfig,
    version: Option<String>,
    tls: Option<String>,
    object: Option<&str>,
    active: Option<&str>,
) -> String {
    let env = config.environment.label().to_ascii_uppercase();
    let engine = match config.engine {
        EngineKind::Postgres => "PostgreSQL",
        EngineKind::Mysql => "MySQL",
        EngineKind::Sqlite => "SQLite",
        EngineKind::SqlServer => "SQL Server",
        EngineKind::Redis => "Redis",
    };
    let engine = match version.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        Some(version) => format!("{engine} {version}"),
        None => engine.to_string(),
    };
    let mut parts = vec![engine];
    if let Some(tls) = tls.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        parts.push(tls.to_string());
    }
    if config.engine != EngineKind::Sqlite {
        let user = config.username.trim();
        if !user.is_empty() {
            parts.push(user.to_string());
        }
    }
    let active = active.map(str::trim).filter(|name| !name.is_empty());
    let database = match config.engine {
        EngineKind::Sqlite => file_name(&config.file_path),
        EngineKind::Mysql => match active {
            Some(name) => name.to_string(),
            None => config.database.trim().to_string(),
        },
        EngineKind::Postgres | EngineKind::SqlServer => config.database.trim().to_string(),
        EngineKind::Redis => match active {
            Some(name) if name.starts_with("db") => name.to_string(),
            Some(name) => format!("db{name}"),
            None => {
                let db = config.database.trim();
                if db.is_empty() {
                    "db0".into()
                } else if db.starts_with("db") {
                    db.to_string()
                } else {
                    format!("db{db}")
                }
            }
        },
    };
    if !database.is_empty() && database != "sqlite" {
        parts.push(database);
    }
    if matches!(config.engine, EngineKind::Postgres | EngineKind::SqlServer) {
        if let Some(schema) = active {
            parts.push(schema.to_string());
        }
    } else if config.engine == EngineKind::Sqlite {
        if let Some(schema) = active.filter(|name| !name.eq_ignore_ascii_case("main")) {
            parts.push(schema.to_string());
        }
    }
    if let Some(object) = object.map(str::trim).filter(|name| !name.is_empty()) {
        parts.push(object.to_string());
    }
    format!("{env} | {}", parts.join(" : "))
}

fn find_row_matches(result: Option<&tablex_core::ResultSet>, needle: &str) -> (usize, Option<usize>) {
    let Some(result) = result else { return (0, None); };
    let trimmed = needle.trim();
    if trimmed.is_empty() { return (0, None); };
    let lower = trimmed.to_ascii_lowercase();
    let mut matches = 0;
    let mut first = None;
    for (r, row) in result.rows.iter().enumerate() {
        let mut matched = false;
        for cell in row {
            if let CellValue::Text(text) = cell {
                if text.to_ascii_lowercase().contains(&lower) {
                    matched = true;
                    break;
                }
            }
        }
        if matched {
            matches += 1;
            if first.is_none() {
                first = Some(r);
            }
        }
    }
    (matches, first)
}

fn footer_status(
    selected_count: usize,
    offset: u64,
    row_count: usize,
    row_total: Option<u64>,
) -> String {
    let total = row_total.unwrap_or(offset + row_count as u64);
    if selected_count > 0 {
        format!("{selected_count} of {total} rows selected")
    } else if row_count == 0 {
        format!("0 of {total} rows")
    } else {
        let start = offset + 1;
        let end = offset + row_count as u64;
        format!("{start}-{end} of {total} rows")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionAggregates {
    pub count: usize,
    pub sum: f64,
    pub avg: f64,
    pub min: f64,
    pub max: f64,
}

pub fn calculate_selection_aggregates(
    result: Option<&tablex_core::ResultSet>,
    selected_rows: &[usize],
    focused_col: Option<usize>,
) -> Option<SelectionAggregates> {
    let result = result?;
    if selected_rows.is_empty() {
        return None;
    }
    let mut numbers = Vec::new();
    if let Some(col) = focused_col {
        for &r in selected_rows {
            if let Some(row) = result.rows.get(r) {
                if let Some(CellValue::Text(text)) = row.get(col) {
                    if let Ok(num) = text.trim().parse::<f64>() {
                        numbers.push(num);
                    }
                }
            }
        }
    } else {
        for &r in selected_rows {
            if let Some(row) = result.rows.get(r) {
                for cell in row {
                    if let CellValue::Text(text) = cell {
                        if let Ok(num) = text.trim().parse::<f64>() {
                            numbers.push(num);
                        }
                    }
                }
            }
        }
    }
    if numbers.is_empty() {
        return None;
    }
    let count = numbers.len();
    let sum: f64 = numbers.iter().sum();
    let avg = sum / (count as f64);
    let min = numbers.iter().copied().fold(f64::INFINITY, f64::min);
    let max = numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Some(SelectionAggregates {
        count,
        sum,
        avg,
        min,
        max,
    })
}

pub fn format_aggregate_num(val: f64) -> String {
    if val.fract() == 0.0 && val.abs() < 1e15 {
        format!("{}", val as i64)
    } else {
        format!("{:.2}", val)
    }
}

fn insert_display_rows(
    result: Option<&tablex_core::ResultSet>,
    inserts: &[std::collections::HashMap<String, table_sql::PendingValue>],
) -> Vec<Vec<CellValue>> {
    let Some(result) = result else {
        return Vec::new();
    };
    inserts
        .iter()
        .map(|map| {
            result
                .columns
                .iter()
                .map(|column| match map.get(&column.name) {
                    None | Some(table_sql::PendingValue::Null) => CellValue::Null,
                    Some(table_sql::PendingValue::Text(text)) => CellValue::Text(text.clone()),
                    Some(table_sql::PendingValue::Default) => CellValue::Text("DEFAULT".into()),
                    Some(table_sql::PendingValue::Now) => CellValue::Text("NOW()".into()),
                    Some(table_sql::PendingValue::Bool(true)) => CellValue::Text("TRUE".into()),
                    Some(table_sql::PendingValue::Bool(false)) => CellValue::Text("FALSE".into()),
                })
                .collect()
        })
        .collect()
}

fn cell_overlay(
    result: Option<&tablex_core::ResultSet>,
    pending: &std::collections::HashMap<
        usize,
        std::collections::HashMap<String, table_sql::PendingValue>,
    >,
) -> (
    std::collections::HashSet<(usize, usize)>,
    std::collections::HashMap<(usize, usize), CellValue>,
) {
    let mut dirty = std::collections::HashSet::new();
    let mut overlay = std::collections::HashMap::new();
    let Some(result) = result else {
        return (dirty, overlay);
    };
    for (row, cells) in pending {
        for (name, value) in cells {
            let Some(column) = result
                .columns
                .iter()
                .position(|column| &column.name == name)
            else {
                continue;
            };
            dirty.insert((*row, column));
            let shown = match value {
                table_sql::PendingValue::Null => CellValue::Null,
                table_sql::PendingValue::Text(text) => CellValue::Text(text.clone()),
                table_sql::PendingValue::Default => CellValue::Text("DEFAULT".into()),
                table_sql::PendingValue::Now => CellValue::Text("NOW()".into()),
                table_sql::PendingValue::Bool(true) => CellValue::Text("TRUE".into()),
                table_sql::PendingValue::Bool(false) => CellValue::Text("FALSE".into()),
            };
            overlay.insert((*row, column), shown);
        }
    }
    (dirty, overlay)
}

/// Rows a field editor writes. The opened row is always written. A multi-row
/// selection is used only when it already contains that row, same as the cell menu.
fn field_editor_rows(opened: usize, selected: &[usize]) -> Vec<usize> {
    if selected.contains(&opened) {
        selected.to_vec()
    } else {
        vec![opened]
    }
}

fn segmented(ui: &mut egui::Ui, current: SidebarTab) -> Option<SidebarTab> {
    let pal = theme::palette(ui.visuals().dark_mode);
    let tabs = [SidebarTab::Items, SidebarTab::Queries, SidebarTab::History];
    let labels = ["Items", "Queries", "History"];
    let width = ui.available_width();
    let height = 28.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, pal.input);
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
                .rect_filled(seg, CornerRadius::ZERO, pal.elevated);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(seg, CornerRadius::ZERO, pal.hover);
        }
        let color = if *tab == current {
            pal.text
        } else {
            pal.text_muted
        };
        let mut painter = ui.painter().clone();
        painter.shrink_clip_rect(seg);
        painter.text(
            seg.center(),
            Align2::CENTER_CENTER,
            labels[index],
            theme::ui(12.0),
            color,
        );
        if response.clicked() {
            clicked = Some(*tab);
        }
    }
    clicked
}

#[derive(Clone, PartialEq)]
enum ItemAction {
    None,
    OpenNew(String, String),
    OpenStructure(String, String),
    Overview(String, String, RelationKind),
    CopyNames,
    Pin(String, String),
    ExportTables(String, String),
    ExportColumns(String, String),
    ImportCsv(String, String),
    ImportDump,
    ExportAdvanced(String, String),
    New(CreateKind),
    NewGroup,
    CopyCreation(String, String, RelationKind),
    CopyDrop(String, String, RelationKind),
    CopyTruncate(String, String),
    CopyLaravel(String, String),
    Rename(String, String, RelationKind),
    Clone(String, String),
    Truncate,
    Delete,
    Diagram,
}

fn paint_relation(
    ui: &mut egui::Ui,
    schema: &str,
    name: &str,
    label: &str,
    kind: RelationKind,
    icon: Icon,
    active: &Option<(String, String)>,
    pins: &[(String, String)],
    order: &[SidebarItem],
    engine: Option<EngineKind>,
    read_only: bool,
    selection: &mut Vec<SidebarItem>,
    anchor: &mut Option<(String, String)>,
    open_relation: &mut Option<(String, String)>,
    menu_action: &mut ItemAction,
    depth: u8,
    searching: bool,
    keyboard_on: bool,
    scroll: bool,
) {
    let selected = selection.iter().any(|item| item.same(schema, name));
    let active_here = active
        .as_ref()
        .is_some_and(|(active_schema, active_name)| active_schema == schema && active_name == name);
    // While Open Anything is filtering, the arrow-key row is the only highlight.
    // Otherwise the active tab's table stays selected (see the sync above).
    let on = if searching {
        keyboard_on
    } else {
        selected || active_here
    };
    let response = relation_row(ui, icon, label, on, depth);
    if scroll {
        response.scroll_to_me(Some(egui::Align::Center));
    }
    let item = SidebarItem {
        schema: schema.to_string(),
        name: name.to_string(),
        kind,
    };
    if response.clicked() {
        let mods = ui.input(|input| input.modifiers);
        if mods.command {
            if let Some(index) = selection.iter().position(|row| row.same(schema, name)) {
                selection.remove(index);
            } else {
                selection.push(item.clone());
            }
            *anchor = Some((schema.to_string(), name.to_string()));
        } else if mods.shift {
            if let Some((anchor_schema, anchor_name)) = anchor.clone() {
                let from = order
                    .iter()
                    .position(|row| row.same(&anchor_schema, &anchor_name));
                let to = order.iter().position(|row| row.same(schema, name));
                if let (Some(from), Some(to)) = (from, to) {
                    let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
                    *selection = order[lo..=hi].to_vec();
                }
            } else {
                *selection = vec![item.clone()];
                *anchor = Some((schema.to_string(), name.to_string()));
            }
        } else {
            *selection = vec![item.clone()];
            *anchor = Some((schema.to_string(), name.to_string()));
            *open_relation = Some((schema.to_string(), name.to_string()));
        }
    }
    if response.secondary_clicked() && !selection.iter().any(|row| row.same(schema, name)) {
        *selection = vec![item.clone()];
        *anchor = Some((schema.to_string(), name.to_string()));
    }
    let pinned = pins
        .iter()
        .any(|(pinned_schema, pinned_name)| pinned_schema == schema && pinned_name == name);
    let chosen = selection.clone();
    let functions_on = engine.is_some_and(function_create_enabled);
    let sql_engine = engine.is_some_and(EngineKind::is_sql);
    egui::Popup::context_menu(&response)
        .width(280.0)
        .show(|ui| {
            ui.set_min_width(260.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            let action = item_menu(
                ui,
                &item,
                &chosen,
                pinned,
                read_only,
                functions_on,
                sql_engine,
                engine,
            );
            if action != ItemAction::None {
                *menu_action = action;
            }
        });
}

fn item_menu(
    ui: &mut egui::Ui,
    target: &SidebarItem,
    selection: &[SidebarItem],
    pinned: bool,
    read_only: bool,
    functions_on: bool,
    sql_engine: bool,
    engine: Option<EngineKind>,
) -> ItemAction {
    let mut action = ItemAction::None;
    if menu_row(ui, "Open in new tab", true) {
        ui.close();
        action = ItemAction::OpenNew(target.schema.clone(), target.name.clone());
    }
    if menu_row(ui, "Open structure", sql_engine) {
        ui.close();
        action = ItemAction::OpenStructure(target.schema.clone(), target.name.clone());
    }
    overflow_separator(ui);
    if menu_row(ui, "Item overview", true) {
        ui.close();
        action = ItemAction::Overview(target.schema.clone(), target.name.clone(), target.kind);
    }
    overflow_separator(ui);
    if menu_row(ui, "Copy name", true) {
        ui.close();
        action = ItemAction::CopyNames;
    }
    overflow_separator(ui);
    let pin_label = if pinned { "Unpin" } else { "Pin to top" };
    if menu_row(ui, pin_label, true) {
        ui.close();
        action = ItemAction::Pin(target.schema.clone(), target.name.clone());
    }
    overflow_separator(ui);
    action = submenu(ui, "Export", 460.0, action, |ui, action| {
        if menu_row_hint(ui, "Export Tables…", export_shortcut(), true) {
            ui.close();
            *action = ItemAction::ExportTables(target.schema.clone(), target.name.clone());
        }
        if menu_row(ui, "Export this Table with Column Selection…", true) {
            ui.close();
            *action = ItemAction::ExportColumns(target.schema.clone(), target.name.clone());
        }
        if menu_row(ui, "Export advanced…", true) {
            ui.close();
            *action = ItemAction::ExportAdvanced(target.schema.clone(), target.name.clone());
        }
    });
    action = submenu(ui, "Import", 220.0, action, |ui, action| {
        if menu_row(ui, "From CSV…", true) {
            ui.close();
            *action = ItemAction::ImportCsv(target.schema.clone(), target.name.clone());
        }
        if menu_row(ui, "From SQL Dump…", true) {
            ui.close();
            *action = ItemAction::ImportDump;
        }
    });
    overflow_separator(ui);
    action = submenu(ui, "New", 220.0, action, |ui, action| {
        if menu_row(ui, "Table", true) {
            ui.close();
            *action = ItemAction::New(CreateKind::Table);
        }
        if menu_row(ui, "View", true) {
            ui.close();
            *action = ItemAction::New(CreateKind::View);
        }
        if menu_row(ui, "Function/Procedure", functions_on) {
            ui.close();
            *action = ItemAction::New(CreateKind::Function);
        }
        overflow_separator(ui);
        if menu_row(ui, "New Group", true) {
            ui.close();
            *action = ItemAction::NewGroup;
        }
    });
    action = submenu(ui, "Copy Script As", 220.0, action, |ui, action| {
        if menu_row(ui, "CREATION", true) {
            ui.close();
            *action =
                ItemAction::CopyCreation(target.schema.clone(), target.name.clone(), target.kind);
        }
        if menu_row(ui, "DROP", true) {
            ui.close();
            *action = ItemAction::CopyDrop(target.schema.clone(), target.name.clone(), target.kind);
        }
        if menu_row(ui, "TRUNCATE", true) {
            ui.close();
            *action = ItemAction::CopyTruncate(target.schema.clone(), target.name.clone());
        }
        overflow_separator(ui);
        if menu_row(ui, "Laravel Migration", true) {
            ui.close();
            *action = ItemAction::CopyLaravel(target.schema.clone(), target.name.clone());
        }
    });
    overflow_separator(ui);
    let can_rename = !read_only
        && engine.is_some_and(|eng| scripts::is_rename_supported(eng, target.kind));
    if menu_row(ui, "Rename…", can_rename) {
        ui.close();
        action = ItemAction::Rename(target.schema.clone(), target.name.clone(), target.kind);
    }
    let can_clone = !read_only && target.kind == RelationKind::Table && sql_engine;
    if menu_row(ui, "Clone…", can_clone) {
        ui.close();
        action = ItemAction::Clone(target.schema.clone(), target.name.clone());
    }
    let can_truncate = !read_only && selection.iter().any(|item| item.kind != RelationKind::View);
    if menu_row_hint(ui, "Truncate…", truncate_shortcut(), can_truncate) {
        ui.close();
        action = ItemAction::Truncate;
    }
    if menu_row_hint(ui, "Delete…", "", !read_only) {
        ui.close();
        action = ItemAction::Delete;
    }
    overflow_separator(ui);
    if menu_row(ui, "View as ER Diagram", true) {
        ui.close();
        return ItemAction::Diagram;
    }
    action
}

fn submenu(
    ui: &mut egui::Ui,
    label: &str,
    min_width: f32,
    action: ItemAction,
    contents: impl FnOnce(&mut egui::Ui, &mut ItemAction),
) -> ItemAction {
    let mut action = action;
    let response = submenu_row(ui, label);
    egui::menu::SubMenu::new().show(ui, &response, |ui| {
        ui.set_min_width(min_width);
        ui.spacing_mut().item_spacing.y = 1.0;
        contents(ui, &mut action);
    });
    action
}

fn export_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "⇧⌘E"
    } else {
        "Shift+Ctrl+E"
    }
}

fn submenu_row(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let width = ui.available_width().max(240.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.accent);
    }
    let color = if response.hovered() {
        Color32::WHITE
    } else {
        pal.text
    };
    ui.painter().text(
        rect.left_center() + egui::vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::ui(13.0),
        color,
    );
    ui.painter().text(
        rect.right_center() - egui::vec2(12.0, 0.0),
        Align2::RIGHT_CENTER,
        "›",
        theme::ui(14.0),
        color,
    );
    response
}

fn menu_row_hint(ui: &mut egui::Ui, label: &str, hint: &str, enabled: bool) -> bool {
    let pal = theme::palette(ui.visuals().dark_mode);
    let width = ui.available_width().max(240.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), sense);
    let hot = enabled && response.hovered();
    if hot {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.accent);
    }
    let color = if !enabled {
        pal.text_faint
    } else if hot {
        Color32::WHITE
    } else {
        pal.text
    };
    ui.painter().text(
        rect.left_center() + egui::vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::ui(13.0),
        color,
    );
    let hint_color = if hot { Color32::WHITE } else { pal.text_muted };
    ui.painter().text(
        rect.right_center() - egui::vec2(12.0, 0.0),
        Align2::RIGHT_CENTER,
        hint,
        theme::ui(12.0),
        hint_color,
    );
    enabled && response.clicked()
}

fn truncate_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌥⌫"
    } else {
        "Alt+Del"
    }
}

fn destructive_sql(dialog: &super::DestructiveDialog) -> String {
    dialog
        .items
        .iter()
        .filter_map(|item| match dialog.action {
            DestructiveAction::Truncate => {
                scripts::truncate_script(dialog.engine, &item.schema, &item.name, dialog.cascade)
                    .ok()
            }
            DestructiveAction::Delete => scripts::drop_script(
                dialog.engine,
                &item.schema,
                &item.name,
                item.kind,
                dialog.cascade,
            )
            .ok(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn overview_line(ui: &mut egui::Ui, label: &str, value: &str) {
    let pal = theme::palette(ui.visuals().dark_mode);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).color(pal.text_muted).size(12.0));
        ui.label(egui::RichText::new(value).color(pal.text).size(13.0));
    });
}

fn tree_child_text_x(depth: u8) -> f32 {
    TREE_ROW_TEXT_X + f32::from(depth) * TREE_LEVEL_INDENT
}

fn tree_child_faint(ui: &mut egui::Ui, text: &str, pal: theme::Palette, depth: u8) {
    ui.horizontal(|ui| {
        ui.add_space(tree_child_text_x(depth));
        ui.label(widgets::faint(text, pal));
    });
}

fn relation_row(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    depth: u8,
) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let (rect, mut response) =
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
            .rect_filled(rect, CornerRadius::ZERO, bg);
    }
    let indent = f32::from(depth) * TREE_LEVEL_INDENT;
    let icon_x = TREE_ROW_ICON_X + indent;
    let text_x = TREE_ROW_TEXT_X + indent;
    let mut painter = ui.painter().clone();
    painter.shrink_clip_rect(rect);
    let icon_rect = Rect::from_min_size(
        rect.min + egui::vec2(icon_x, (rect.height() - 16.0) * 0.5),
        egui::vec2(16.0, 16.0),
    );
    let icon_color = if selected || matches!(icon, Icon::Table) {
        pal.accent
    } else {
        pal.text_muted
    };
    icons::paint(&painter, icon_rect, icon, icon_color);

    // Subtle right chevron matching TablePlus
    let chevron_rect = Rect::from_center_size(
        egui::pos2(rect.right() - 10.0, rect.center().y),
        egui::vec2(10.0, 10.0),
    );
    icons::paint(&painter, chevron_rect, Icon::ChevronRight, pal.text_faint);

    // Use the row's remaining width (18 pt before the right chevron).
    let text_left = rect.left() + text_x;
    let text_right = (rect.right() - 18.0).max(text_left);
    let text_rect = Rect::from_min_max(
        egui::pos2(text_left, rect.top()),
        egui::pos2(text_right, rect.bottom()),
    );
    // `Ui::add_sized` uses a centered layout, which parked short names in the
    // middle of the row. Paint the galley from the left of the remaining width.
    let mut text_painter = ui.painter().clone();
    text_painter.shrink_clip_rect(text_rect);
    let truncated = paint_left_label(&text_painter, text_rect, label, theme::ui(12.5), pal.text);
    if truncated {
        response = response.on_hover_text(label);
    }
    response
}

/// One line, left-aligned in `rect`, with `…` only when the text overflows.
fn paint_left_label(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    font: egui::FontId,
    color: Color32,
) -> bool {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font,
            color,
            valign: egui::Align::Center,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: rect.width().max(0.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job.halign = egui::Align::LEFT;
    let galley = painter.layout_job(job);
    let elided = galley.elided;
    let pos = egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5);
    painter.galley(pos, galley, color);
    elided
}

#[cfg(test)]
mod tests {
    use super::*;
    use tablex_core::Environment;

    #[test]
    fn enter_in_the_filter_value_keeps_focus() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("filter-value-focus");
        let mut value = "london".to_string();
        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 80.0),
            )),
            focused: true,
            ..Default::default()
        };

        ctx.memory_mut(|mem| mem.request_focus(id));
        let mut settle = |ui: &mut egui::Ui| {
            assert!(!filter_value_editor(ui, id, &mut value));
        };
        let mut full = ctx.run_ui(screen.clone(), &mut settle);
        full.textures_delta.clear();
        assert_eq!(ctx.memory(|mem| mem.focused()), Some(id));

        let mut enter = screen.clone();
        enter.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut applied = false;
        let mut on_enter = |ui: &mut egui::Ui| {
            applied = filter_value_editor(ui, id, &mut value);
        };
        let mut full = ctx.run_ui(enter, &mut on_enter);
        full.textures_delta.clear();
        assert!(applied, "Enter should apply the filter");
        assert_eq!(value, "london");
        assert_eq!(
            ctx.memory(|mem| mem.focused()),
            Some(id),
            "the filter value field should keep focus after Enter"
        );
        assert!(ctx.egui_wants_keyboard_input());

        // The next keystroke still belongs to the field, not the grid.
        let mut typed = screen.clone();
        typed.events.push(egui::Event::Text("x".into()));
        let mut follow = |ui: &mut egui::Ui| {
            assert!(!filter_value_editor(ui, id, &mut value));
        };
        let mut full = ctx.run_ui(typed, &mut follow);
        full.textures_delta.clear();
        assert_eq!(value, "londonx");
        assert_eq!(ctx.memory(|mem| mem.focused()), Some(id));
    }

    #[test]
    fn filter_enter_then_grid_click_then_arrow_down_moves_selection() {
        use crate::grid::{grid_arrow_target, surrender_keyboard, GridArrow};

        fn key_down(key: egui::Key) -> egui::Event {
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }
        }
        fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }
        }

        let ctx = egui::Context::default();
        let id = egui::Id::unique("filter-then-grid");
        let mut value = "london".to_string();
        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 220.0),
            )),
            focused: true,
            ..Default::default()
        };

        fn show(
            ctx: &egui::Context,
            input: egui::RawInput,
            id: egui::Id,
            value: &mut String,
        ) -> egui::Rect {
            let mut cell = egui::Rect::NOTHING;
            let mut paint = |ui: &mut egui::Ui| {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(220.0, 24.0), egui::Sense::CLICK);
                cell = rect;
                if response.clicked() {
                    surrender_keyboard(ui.ctx());
                }
                let _ = filter_value_editor(ui, id, value);
                // A leaked ArrowDown would land on this button instead of the grid.
                let _ = ui.button("chrome");
            };
            let mut full = ctx.run_ui(input, &mut paint);
            full.textures_delta.clear();
            cell
        }

        ctx.memory_mut(|mem| mem.request_focus(id));
        let cell = show(&ctx, screen.clone(), id, &mut value);
        assert_eq!(ctx.memory(|mem| mem.focused()), Some(id));
        assert!(cell.width() > 1.0);

        let mut enter = screen.clone();
        enter.events.push(key_down(egui::Key::Enter));
        let _ = show(&ctx, enter, id, &mut value);
        assert_eq!(value, "london");
        assert_eq!(
            ctx.memory(|mem| mem.focused()),
            Some(id),
            "Enter keeps the caret in the filter"
        );
        assert_eq!(
            grid_arrow_target(true, Some((0, 0)), 4, 2, GridArrow::Down),
            Some((0, 0))
        );

        let mut arrow = screen.clone();
        arrow.events.push(key_down(egui::Key::ArrowDown));
        let _ = show(&ctx, arrow, id, &mut value);
        assert_eq!(
            ctx.memory(|mem| mem.focused()),
            Some(id),
            "ArrowDown must stay in the filter until the user clicks the grid"
        );

        let at = cell.center();
        let mut press = screen.clone();
        press.events.push(egui::Event::PointerMoved(at));
        press.events.push(pointer(at, true));
        let _ = show(&ctx, press, id, &mut value);
        let mut release = screen.clone();
        release.events.push(egui::Event::PointerMoved(at));
        release.events.push(pointer(at, false));
        let _ = show(&ctx, release, id, &mut value);
        assert_ne!(
            ctx.memory(|mem| mem.focused()),
            Some(id),
            "a grid click releases the filter field"
        );
        assert!(!ctx.text_edit_focused());
        assert_eq!(
            grid_arrow_target(
                ctx.text_edit_focused(),
                Some((0, 0)),
                4,
                2,
                GridArrow::Down
            ),
            Some((1, 0)),
            "ArrowDown moves the selection after the grid click"
        );
    }

    #[test]
    fn field_editor_writes_the_opened_row_when_nothing_is_selected() {
        assert_eq!(field_editor_rows(2, &[]), vec![2]);
        assert_eq!(field_editor_rows(2, &[0, 1]), vec![2]);
        assert_eq!(field_editor_rows(1, &[0, 1, 4]), vec![0, 1, 4]);
    }

    #[test]
    fn filter_panel_height_grows_with_rows_and_caps() {
        assert_eq!(filter_panel_height(0), 96.0);
        assert_eq!(filter_panel_height(1), 96.0);
        assert_eq!(filter_panel_height(2), 132.0);
        assert_eq!(filter_panel_height(5), 240.0);
        assert_eq!(filter_panel_height(10), 240.0);
    }

    #[test]
    fn pill_joins_engine_tls_user_database_and_table() {
        let mut config = ConnectionConfig::new("prod", EngineKind::Mysql);
        config.environment = Environment::Production;
        config.username = "user".into();
        config.database = "database".into();
        let text = pill_text(
            &config,
            Some("8.0.42".into()),
            Some("TLSv1.3".into()),
            Some("table"),
            None,
        );
        assert_eq!(
            text,
            "PRODUCTION | MySQL 8.0.42 : TLSv1.3 : user : database : table"
        );
        let switched = pill_text(
            &config,
            Some("8.0.42".into()),
            Some("TLSv1.3".into()),
            Some("table"),
            Some("billing"),
        );
        assert_eq!(
            switched,
            "PRODUCTION | MySQL 8.0.42 : TLSv1.3 : user : billing : table"
        );

        let mut pg = ConnectionConfig::new("prod", EngineKind::Postgres);
        pg.environment = Environment::Production;
        pg.username = "postgres".into();
        pg.database = "shop".into();
        assert_eq!(
            pill_text(&pg, None, None, Some("orders"), Some("billing")),
            "PRODUCTION | PostgreSQL : postgres : shop : billing : orders"
        );
    }

    #[test]
    fn schema_picker_hides_catalogs_until_asked() {
        assert!(is_system_schema(EngineKind::Postgres, "pg_catalog"));
        assert!(is_system_schema(EngineKind::Postgres, "information_schema"));
        assert!(!is_system_schema(EngineKind::Postgres, "public"));
        assert!(is_system_schema(EngineKind::Mysql, "performance_schema"));
        assert!(!is_system_schema(EngineKind::Mysql, "shop"));
        assert!(is_system_schema(
            EngineKind::SqlServer,
            "INFORMATION_SCHEMA"
        ));
        assert!(!is_system_schema(EngineKind::SqlServer, "dbo"));
        assert!(is_system_schema(EngineKind::Sqlite, "temp"));
        assert!(!schema_row_visible(
            Some(EngineKind::Postgres),
            "pg_catalog",
            false,
            None
        ));
        assert!(schema_row_visible(
            Some(EngineKind::Postgres),
            "pg_catalog",
            true,
            None
        ));
        assert!(schema_row_visible(
            Some(EngineKind::Postgres),
            "pg_catalog",
            false,
            Some("pg_catalog")
        ));
    }

    #[test]
    fn labels_are_bare_for_one_schema_and_qualified_for_many() {
        assert!(!sidebar_qualifies_names());
        assert_eq!(
            relation_label("cms_service", "Access", sidebar_qualifies_names()),
            "Access"
        );
        assert_eq!(relation_label("cms_service", "Access", false), "Access");
        assert_eq!(
            relation_label("cms_service", "Access", true),
            "cms_service.Access"
        );
        assert!(!schema_picker_visible(
            EngineKind::Sqlite,
            &["main".to_string()]
        ));
        assert!(schema_picker_visible(
            EngineKind::Sqlite,
            &["main".into(), "archive".into()]
        ));
        assert!(schema_picker_visible(
            EngineKind::Postgres,
            &["public".into()]
        ));
        let names = ["public".into(), "billing".into()];
        assert_eq!(
            default_schema_name(Some(EngineKind::Postgres), None, &names),
            "public"
        );
        assert_eq!(
            default_schema_name(Some(EngineKind::SqlServer), None, &["dbo".into()]),
            "dbo"
        );
        let mut mysql = ConnectionConfig::new("shop", EngineKind::Mysql);
        mysql.database = "shop".into();
        assert_eq!(
            default_schema_name(
                Some(EngineKind::Mysql),
                Some(&mysql),
                &["other".into(), "shop".into()]
            ),
            "shop"
        );
    }

    #[test]
    fn long_relation_label_truncates_at_the_row_edge() {
        let ctx = egui::Context::default();
        let width = 220.0;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 40.0),
            )),
            ..Default::default()
        };
        let label = "cms_service.AccessTokensRefreshSessionsAndAuditLog";
        let mut full = ctx.run_ui(raw, |ui| {
            let _ = relation_row(ui, Icon::Table, label, false, 1);
        });
        full.textures_delta.clear();
        let mut saw_ellipsis = false;
        let mut saw_clip = false;
        for clipped in &full.shapes {
            if shape_elided(&clipped.shape) {
                saw_ellipsis = true;
                saw_clip = true;
                assert!(
                    clipped.clip_rect.right() > width - 36.0,
                    "label clip stopped short of the row: {:?}",
                    clipped.clip_rect
                );
            }
        }
        assert!(saw_clip, "expected the relation label to be painted");
        assert!(saw_ellipsis, "expected a trailing ellipsis on {label}");
        let origin =
            text_origin_containing(&full.shapes, "cms_service.AccessTokens").expect("label galley");
        // Depth-1 text starts at TREE_ROW_TEXT_X + indent, not the middle of the row.
        assert!(
            origin.x < 80.0,
            "truncated label was not left-aligned: {origin:?}"
        );
    }

    #[test]
    fn short_names_stay_left_aligned() {
        let ctx = egui::Context::default();
        let width = 240.0;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 120.0),
            )),
            ..Default::default()
        };
        let mut full = ctx.run_ui(raw, |ui| {
            let _ = relation_row(ui, Icon::Table, "Access", false, 1);
            let _ = schema_picker_button(ui, "cms_service", true);
            let _ = schema_menu_row(ui, "billing", false);
        });
        full.textures_delta.clear();
        let row = text_origin_containing(&full.shapes, "Access").expect("row label");
        assert!(row.x < 80.0, "tree label was centered in the row: {row:?}");
        let picker = text_origin_containing(&full.shapes, "cms_service").expect("schema button");
        assert!(
            picker.x < 24.0,
            "schema name was not left-padded in the button: {picker:?}"
        );
        let menu = text_origin_containing(&full.shapes, "billing").expect("schema menu");
        assert!(
            menu.x < 24.0,
            "schema menu item was not left-aligned: {menu:?}"
        );
    }

    #[test]
    fn footer_count_follows_selection() {
        assert_eq!(footer_status(1, 0, 62, Some(62)), "1 of 62 rows selected");
        assert_eq!(footer_status(3, 0, 62, Some(62)), "3 of 62 rows selected");
        assert_eq!(footer_status(0, 0, 300, Some(553)), "1-300 of 553 rows");
        assert_eq!(footer_status(0, 0, 0, Some(10)), "0 of 10 rows");
    }

    #[test]
    fn footer_fit_drops_the_count_before_the_labels() {
        let budget = FooterBudget {
            left: 200.0,
            right_text: 250.0,
            right_icons: 160.0,
            count: 80.0,
        };
        assert_eq!(
            footer_fit(200.0 + 8.0 + 80.0 + 8.0 + 250.0, &budget),
            FooterFit::Full
        );
        assert_eq!(footer_fit(200.0 + 8.0 + 250.0, &budget), FooterFit::NoCount);
        assert_eq!(footer_fit(200.0 + 8.0 + 160.0, &budget), FooterFit::Icons);
        assert_eq!(footer_fit(200.0 + 8.0 + 159.0, &budget), FooterFit::Clip);
    }

    #[test]
    fn footer_lanes_never_overlap() {
        let samples = [
            (900.0, 260.0, 300.0),
            (520.0, 260.0, 174.0),
            (341.0, 264.0, 174.0),
            (281.0, 446.0, 174.0),
            (40.0, 260.0, 174.0),
            (0.0, 10.0, 10.0),
        ];
        for (available, left, right) in samples {
            let (left_end, right_start) = footer_lanes(available, left, right, 8.0);
            assert!(
                left_end <= right_start + 0.01,
                "lanes overlap at {available}: {left_end} .. {right_start}"
            );
            assert!(right_start <= available + 0.01);
            assert!(left_end <= available + 0.01);
            if left + 8.0 >= available {
                assert_eq!(right_start, available.max(0.0));
                assert_eq!(left_end, available.max(0.0));
            }
        }
    }

    #[test]
    fn narrow_footer_clips_instead_of_stacking_labels() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut full = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 40.0),
                )),
                ..Default::default()
            },
            |ui| {
                let data = footer_budget(ui, TableMode::Data, true, 0, "1-4 of 4 rows", "Row");
                let structure =
                    footer_budget(ui, TableMode::Structure, true, 0, "1-4 of 4 rows", "Column");
                // Minimum single-pane content (1100 window, 200 sidebar) still fits the count.
                assert!(
                    footer_fit(860.0, &data) == FooterFit::Full,
                    "data footer changed at single-pane width: left {} count {} right {}",
                    data.left,
                    data.count,
                    data.right_text
                );
                assert!(
                    footer_fit(860.0, &structure) == FooterFit::Full,
                    "structure footer changed at single-pane width: left {} count {} right {}",
                    structure.left,
                    structure.count,
                    structure.right_text
                );
                // Two panes near 1280px: labels collapse, the groups still both fit.
                assert_eq!(footer_fit(520.0, &data), FooterFit::Icons);
                // Three panes, and a structure row that is wider than the pane: clip.
                assert_eq!(footer_fit(340.0, &data), FooterFit::Clip);
                assert_eq!(footer_fit(340.0, &structure), FooterFit::Clip);
                let (left_end, right_start) =
                    footer_lanes(280.0, structure.left, structure.right_icons, 8.0);
                assert!(structure.left > 280.0);
                assert_eq!(left_end, 280.0);
                assert_eq!(right_start, 280.0);
            },
        );
        full.textures_delta.clear();

        let paint = |width: f32, mode: TableMode, label: &str| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 36.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let budget = footer_budget(ui, mode, true, 0, "1-4 of 4 rows", label);
                    let fit = footer_fit(width, &budget);
                    assert_ne!(fit, FooterFit::Full);
                    let mut open = false;
                    let mut limit_draft = String::new();
                    let mut offset_draft = String::new();
                    let _ = paint_compact_table_footer(
                        ui,
                        fit,
                        &budget,
                        mode,
                        true,
                        label,
                        &mut CompactFooterInput {
                            dirty_count: 0,
                            can_prev: false,
                            can_next: true,
                            filters_open: false,
                            columns_open: false,
                            limit_open: &mut open,
                            limit_draft: &mut limit_draft,
                            offset_draft: &mut offset_draft,
                            limit: 300,
                            offset: 0,
                            pane_id: 1,
                            tab_id: 2,
                            pal: theme::palette(true),
                        },
                    );
                },
            );
            output.textures_delta.clear();
            output.shapes
        };

        for (width, mode, label, name) in [
            (340.0, TableMode::Data, "Row", "data"),
            (520.0, TableMode::Data, "Row", "data"),
            (340.0, TableMode::Structure, "Column", "structure"),
            (520.0, TableMode::Structure, "Column", "structure"),
        ] {
            let shapes = paint(width, mode, label);
            let mut clips = Vec::new();
            for clipped in &shapes {
                if !clips.iter().any(|clip: &Rect| clip == &clipped.clip_rect) {
                    clips.push(clipped.clip_rect);
                }
            }
            for (index, left) in clips.iter().enumerate() {
                for right in clips.iter().skip(index + 1) {
                    let overlap = left.intersect(*right);
                    assert!(
                        overlap.width() <= 0.5 || overlap.height() <= 0.5,
                        "footer clips overlap at {width} {name}: {left:?} vs {right:?}"
                    );
                }
            }
            let labels = visible_footer_labels(&shapes);
            for (i, (text_a, rect_a)) in labels.iter().enumerate() {
                for (text_b, rect_b) in labels.iter().skip(i + 1) {
                    let overlap = rect_a.intersect(*rect_b);
                    assert!(
                        overlap.width() <= 1.0 || overlap.height() <= 1.0,
                        "{text_a:?} overlaps {text_b:?} at {width} {name}"
                    );
                }
            }
            assert!(
                !labels.iter().any(|(text, _)| text.contains(" of ")),
                "row count stayed on a narrow footer at {width} {name}: {labels:?}"
            );
        }
    }

    #[test]
    fn scrolled_relation_label_stays_under_the_chrome() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(480.0, 320.0),
            )),
            ..Default::default()
        };
        let mut full = ctx.run_ui(raw, |ui| {
            let area = ui.max_rect();
            let chrome_bottom = area.top() + 48.0;
            let body = Rect::from_min_max(egui::pos2(area.left(), chrome_bottom), area.max);
            let mut host = ui.new_child(UiBuilder::new().max_rect(body));
            host.shrink_clip_rect(body);
            // A row that has scrolled partly under the chrome. Its text must
            // stay clipped to the body even though the widget rect sticks out.
            let escaped = Rect::from_min_max(
                egui::pos2(body.left(), body.top() - 8.0),
                egui::pos2(body.right(), body.top() + 20.0),
            );
            let mut row_ui = host.new_child(UiBuilder::new().max_rect(escaped));
            let _ = relation_row(&mut row_ui, Icon::Table, "schema.customers", true, 1);
        });
        full.textures_delta.clear();
        let mut saw = false;
        for clipped in &full.shapes {
            if shape_has_label(&clipped.shape, "schema.customers") {
                saw = true;
                assert!(
                    clipped.clip_rect.top() + 0.5 >= 48.0,
                    "row text escaped the sidebar clip: {:?}",
                    clipped.clip_rect
                );
            }
        }
        assert!(saw, "expected the relation label to be painted");
    }

    #[test]
    fn create_templates_follow_the_engine() {
        let sqlite = create_template(EngineKind::Sqlite, CreateKind::Table, "main");
        assert!(sqlite.starts_with("CREATE TABLE \"new_table\""));
        assert!(!sqlite.contains("main."));
        assert!(sqlite.contains("INTEGER PRIMARY KEY"));

        let view = create_template(EngineKind::Mysql, CreateKind::View, "shop");
        assert!(view.contains("CREATE VIEW `shop`.`new_view`"));
        assert!(view.contains("FROM\n    `shop`.`new_table`"));

        let function = create_template(EngineKind::Postgres, CreateKind::Function, "public");
        assert!(function.contains("CREATE OR REPLACE FUNCTION \"public\".\"new_function\"()"));
        assert!(function.contains("LANGUAGE sql"));
        assert!(create_template(EngineKind::Sqlite, CreateKind::Function, "main").is_empty());
    }

    #[test]
    fn sqlite_function_item_is_disabled() {
        assert!(!function_create_enabled(EngineKind::Sqlite));
        assert!(function_create_enabled(EngineKind::Mysql));
        assert!(function_create_enabled(EngineKind::Postgres));
    }

    #[test]
    fn log_block_indents_under_a_timestamp() {
        let block = format_log_block("2026-10-20 00:26:12.8130", "select a from t where id = 1");
        assert!(block.starts_with("-- 2026-10-20 00:26:12.8130\n"));
        assert!(block.contains("SELECT\n    a\nFROM"));
        assert!(block.contains("WHERE\n    id = 1"));
        let error = format_log_block("2026-10-20 00:26:12.8130", "-- no such table");
        assert_eq!(error, "-- 2026-10-20 00:26:12.8130\n-- no such table");
        let pragma = format_log_block(
            "2026-10-20 00:26:12.8130",
            r#"SELECT c.name, f."table" FROM pragma_foreign_key_list(m.name) f"#,
        );
        assert!(pragma.contains("c.name"), "{pragma}");
        assert!(pragma.contains(r#"f."table""#), "{pragma}");
        assert!(!pragma.contains("c. name"), "{pragma}");
    }

    fn visible_footer_labels(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    let visible = rect.intersect(clip);
                    if visible.width() > 1.0 && visible.height() > 1.0 {
                        out.push((text.galley.text().to_string(), visible));
                    }
                }
                egui::Shape::Vec(list) => {
                    for child in list {
                        walk(child, clip, out);
                    }
                }
                _ => {}
            }
        }
        let mut labels = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, clipped.clip_rect, &mut labels);
        }
        labels
    }

    fn shape_has_label(shape: &egui::Shape, needle: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text().contains(needle),
            egui::Shape::Vec(list) => list.iter().any(|shape| shape_has_label(shape, needle)),
            _ => false,
        }
    }

    fn shape_elided(shape: &egui::Shape) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.elided,
            egui::Shape::Vec(list) => list.iter().any(shape_elided),
            _ => false,
        }
    }

    fn text_origin_containing(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text().contains(needle) => Some(text.pos),
                egui::Shape::Vec(list) => list.iter().find_map(|shape| walk(shape, needle)),
                _ => None,
            }
        }
        shapes
            .iter()
            .find_map(|clipped| walk(&clipped.shape, needle))
    }

    fn test_col(name: &str) -> tablex_core::ColumnInfo {
        tablex_core::ColumnInfo {
            name: name.to_string(),
            type_name: "text".to_string(),
        }
    }

    #[test]
    fn test_calculate_selection_aggregates_focused_col() {
        let result = tablex_core::ResultSet {
            columns: vec![test_col("id"), test_col("score")],
            rows: vec![
                vec![CellValue::Text("1".into()), CellValue::Text("10.5".into())],
                vec![CellValue::Text("2".into()), CellValue::Text("20.0".into())],
                vec![CellValue::Text("3".into()), CellValue::Text("5.5".into())],
                vec![CellValue::Text("4".into()), CellValue::Null],
            ],
            truncated: false,
        };

        // Select rows 0, 1, 2 on focused col 1 ("score")
        let agg = calculate_selection_aggregates(Some(&result), &[0, 1, 2], Some(1)).unwrap();
        assert_eq!(agg.count, 3);
        assert!((agg.sum - 36.0).abs() < 1e-9);
        assert!((agg.avg - 12.0).abs() < 1e-9);
        assert!((agg.min - 5.5).abs() < 1e-9);
        assert!((agg.max - 20.0).abs() < 1e-9);
    }

    #[test]
    fn test_calculate_selection_aggregates_multi_col() {
        let result = tablex_core::ResultSet {
            columns: vec![test_col("a"), test_col("b")],
            rows: vec![
                vec![CellValue::Text("10".into()), CellValue::Text("20".into())],
                vec![CellValue::Text("30".into()), CellValue::Text("40".into())],
            ],
            truncated: false,
        };

        let agg = calculate_selection_aggregates(Some(&result), &[0, 1], None).unwrap();
        assert_eq!(agg.count, 4);
        assert!((agg.sum - 100.0).abs() < 1e-9);
        assert!((agg.avg - 25.0).abs() < 1e-9);
        assert!((agg.min - 10.0).abs() < 1e-9);
        assert!((agg.max - 40.0).abs() < 1e-9);
    }

    #[test]
    fn test_calculate_selection_aggregates_empty_and_non_numeric() {
        let result = tablex_core::ResultSet {
            columns: vec![test_col("title")],
            rows: vec![
                vec![CellValue::Text("alice".into())],
                vec![CellValue::Text("bob".into())],
            ],
            truncated: false,
        };

        // Non numeric values should yield None
        assert!(calculate_selection_aggregates(Some(&result), &[0, 1], Some(0)).is_none());

        // Empty selection should yield None
        assert!(calculate_selection_aggregates(Some(&result), &[], Some(0)).is_none());

        // None result should yield None
        assert!(calculate_selection_aggregates(None, &[0], Some(0)).is_none());
    }

    #[test]
    fn test_find_row_matches() {
        let result = tablex_core::ResultSet {
            columns: vec![test_col("name"), test_col("city")],
            rows: vec![
                vec![CellValue::Text("Alice Smith".into()), CellValue::Text("London".into())],
                vec![CellValue::Text("Bob Jones".into()), CellValue::Text("Paris".into())],
                vec![CellValue::Text("Charlie Smith".into()), CellValue::Text("London".into())],
            ],
            truncated: false,
        };

        // Search case-insensitively
        let (count, first) = find_row_matches(Some(&result), "smith");
        assert_eq!(count, 2);
        assert_eq!(first, Some(0));

        let (count, first) = find_row_matches(Some(&result), "PARIS");
        assert_eq!(count, 1);
        assert_eq!(first, Some(1));

        let (count, first) = find_row_matches(Some(&result), "tokyo");
        assert_eq!(count, 0);
        assert_eq!(first, None);

        // Empty search returns 0
        let (count, first) = find_row_matches(Some(&result), "   ");
        assert_eq!(count, 0);
        assert_eq!(first, None);
    }

    #[test]
    fn test_format_aggregate_num() {
        assert_eq!(format_aggregate_num(42.0), "42");
        assert_eq!(format_aggregate_num(0.0), "0");
        assert_eq!(format_aggregate_num(-100.0), "-100");
        assert_eq!(format_aggregate_num(12.3456), "12.35");
        assert_eq!(format_aggregate_num(2.5), "2.50");
    }
}

struct NewItemHits {
    plus: bool,
    menu: egui::Response,
}

fn new_item_control(ui: &mut egui::Ui) -> NewItemHits {
    let pal = theme::palette(ui.visuals().dark_mode);
    let size = SIDEBAR_FOOTER_CONTROL_H;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let response = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Create new table, view, or schema");
    let fill = if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), egui::vec2(14.0, 14.0)),
        Icon::Plus,
        pal.text,
    );
    NewItemHits {
        plus: false,
        menu: response,
    }
}

fn schema_picker_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let pal = theme::palette(ui.visuals().dark_mode);
    let height = SIDEBAR_FOOTER_CONTROL_H;
    let width = (ui.available_width() - height - 8.0).max(48.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    let response = response
        .on_hover_cursor(if enabled {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Default
        })
        .on_hover_text("Switch database or schema");
    let fill = if enabled && response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    let arrow = 16.0;
    let text_rect = Rect::from_min_max(
        rect.min + egui::vec2(10.0, 0.0),
        egui::pos2(
            (rect.right() - 8.0 - arrow).max(rect.left() + 10.0),
            rect.bottom(),
        ),
    );
    let color = if enabled { pal.text } else { pal.text_faint };
    let mut text_painter = ui.painter().clone();
    text_painter.shrink_clip_rect(text_rect);
    paint_left_label(&text_painter, text_rect, label, theme::ui(12.5), color);
    icons::paint(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(rect.right() - 8.0 - arrow * 0.5, rect.center().y),
            egui::vec2(12.0, 12.0),
        ),
        Icon::ChevronDown,
        pal.text_muted,
    );
    response
}

fn schema_menu_row(ui: &mut egui::Ui, label: &str, selected: bool) -> bool {
    let pal = theme::palette(ui.visuals().dark_mode);
    let width = ui.available_width().max(160.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::click());
    let hot = response.hovered();
    if hot {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.accent);
    } else if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.selection);
    }
    let color = if hot { Color32::WHITE } else { pal.text };
    let text_rect = rect.shrink2(egui::vec2(10.0, 0.0));
    let mut text_painter = ui.painter().clone();
    text_painter.shrink_clip_rect(text_rect);
    paint_left_label(&text_painter, text_rect, label, theme::ui(13.0), color);
    response.clicked()
}

pub(super) fn is_system_schema(engine: EngineKind, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match engine {
        EngineKind::Postgres => lower.starts_with("pg_") || lower == "information_schema",
        EngineKind::SqlServer => matches!(lower.as_str(), "guest" | "information_schema" | "sys"),
        EngineKind::Mysql => matches!(
            lower.as_str(),
            "information_schema" | "mysql" | "performance_schema" | "sys"
        ),
        EngineKind::Sqlite => lower == "temp",
        EngineKind::Redis => false,
    }
}

pub(super) fn schema_row_visible(
    engine: Option<EngineKind>,
    name: &str,
    show_system: bool,
    focus: Option<&str>,
) -> bool {
    if let Some(focus) = focus {
        return name == focus;
    }
    !matches!(
        engine,
        Some(engine) if !show_system && is_system_schema(engine, name)
    )
}

fn schema_picker_visible(engine: EngineKind, names: &[String]) -> bool {
    match engine {
        EngineKind::Sqlite => {
            names
                .iter()
                .filter(|name| !name.eq_ignore_ascii_case("temp"))
                .count()
                > 1
        }
        EngineKind::Postgres | EngineKind::Mysql | EngineKind::SqlServer | EngineKind::Redis => {
            !names.is_empty()
        }
    }
}

fn system_schema_toggle(engine: EngineKind) -> bool {
    matches!(
        engine,
        EngineKind::Postgres | EngineKind::Mysql | EngineKind::SqlServer
    )
}

fn schema_noun(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Mysql | EngineKind::Redis | EngineKind::Sqlite => "database",
        EngineKind::Postgres | EngineKind::SqlServer => "schema",
    }
}

fn sidebar_qualifies_names() -> bool {
    false
}

fn relation_label(schema: &str, name: &str, qualify: bool) -> String {
    if qualify && !schema.is_empty() {
        format!("{schema}.{name}")
    } else {
        name.to_string()
    }
}

fn default_schema_name(
    engine: Option<EngineKind>,
    config: Option<&ConnectionConfig>,
    names: &[String],
) -> String {
    let preferred = match engine {
        Some(EngineKind::Postgres) => "public".to_string(),
        Some(EngineKind::SqlServer) => "dbo".to_string(),
        Some(EngineKind::Mysql) => config
            .map(|config| config.database.trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_default(),
        Some(EngineKind::Redis) => {
            let db = config
                .map(|config| config.database.trim())
                .filter(|name| !name.is_empty())
                .unwrap_or("0");
            if db.starts_with("db") {
                db.to_string()
            } else {
                format!("db{db}")
            }
        }
        Some(EngineKind::Sqlite) | None => "main".to_string(),
    };
    if let Some(found) = names
        .iter()
        .find(|name| name.eq_ignore_ascii_case(&preferred))
    {
        return found.clone();
    }
    if preferred.is_empty() {
        return names.first().cloned().unwrap_or_default();
    }
    names
        .iter()
        .find(|name| !is_system_schema(engine.unwrap_or(EngineKind::Postgres), name))
        .cloned()
        .or_else(|| names.first().cloned())
        .unwrap_or(preferred)
}

fn redis_initial_body(type_name: &str, preview: &str) -> (String, bool) {
    match type_name {
        "string" => (preview.to_string(), false),
        "stream" => (preview.to_string(), true),
        "hash" | "list" | "set" | "zset" => (
            format!("# {preview}\n# Click Load value to fetch the full body"),
            false,
        ),
        _ => (preview.to_string(), true),
    }
}

fn redis_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn redis_load_command(type_name: &str, key: &str) -> String {
    let key = redis_quote(key);
    match type_name {
        "string" => format!("GET {key}"),
        "hash" => format!("HGETALL {key}"),
        "list" => format!("LRANGE {key} 0 -1"),
        "set" => format!("SMEMBERS {key}"),
        "zset" => format!("ZRANGE {key} 0 -1 WITHSCORES"),
        "stream" => format!("XRANGE {key} - + COUNT 50"),
        _ => format!("GET {key}"),
    }
}

fn redis_commit_commands(type_name: &str, key: &str, body: &str) -> Option<Vec<String>> {
    let key_q = redis_quote(key);
    match type_name {
        "string" => Some(vec![format!("SET {key_q} {}", redis_quote(body))]),
        "hash" => {
            let mut cmds = vec![format!("DEL {key_q}")];
            for line in body.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let (field, value) = line
                    .split_once('\t')
                    .or_else(|| line.split_once('='))
                    .unwrap_or((line, ""));
                cmds.push(format!(
                    "HSET {key_q} {} {}",
                    redis_quote(field.trim()),
                    redis_quote(value.trim())
                ));
            }
            Some(cmds)
        }
        "list" => {
            let mut cmds = vec![format!("DEL {key_q}")];
            for line in body.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                cmds.push(format!("RPUSH {key_q} {}", redis_quote(line)));
            }
            Some(cmds)
        }
        "set" => {
            let mut cmds = vec![format!("DEL {key_q}")];
            for line in body.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                cmds.push(format!("SADD {key_q} {}", redis_quote(line)));
            }
            Some(cmds)
        }
        "zset" => {
            let mut cmds = vec![format!("DEL {key_q}")];
            for line in body.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let (member, score) = line
                    .split_once('\t')
                    .or_else(|| line.split_once(' '))
                    .unwrap_or((line, "0"));
                cmds.push(format!(
                    "ZADD {key_q} {} {}",
                    score.trim(),
                    redis_quote(member.trim())
                ));
            }
            Some(cmds)
        }
        _ => None,
    }
}

fn decode_hex_dump_bytes(text: &str) -> Vec<u8> {
    let trimmed = text.trim();
    let hex_body = trimmed
        .strip_prefix("\\x")
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"));
    if let Some(rest) = hex_body {
        let hex_part = rest.split('…').next().unwrap_or(rest).trim();
        if hex_part.len() % 2 == 0 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut bytes = Vec::with_capacity(hex_part.len() / 2);
            for pair in hex_part.as_bytes().chunks_exact(2) {
                if let Ok(hex_str) = std::str::from_utf8(pair) {
                    if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                        bytes.push(b);
                    }
                }
            }
            return bytes;
        }
    }
    text.as_bytes().to_vec()
}

pub(super) fn format_hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (i, chunk) in bytes.chunks(16).enumerate() {
        let offset = i * 16;
        out.push_str(&format!("{offset:08x}  "));
        for j in 0..16 {
            if j == 8 {
                out.push(' ');
            }
            if j < chunk.len() {
                out.push_str(&format!("{:02x} ", chunk[j]));
            } else {
                out.push_str("   ");
            }
        }
        out.push_str(" |");
        for &b in chunk {
            if b.is_ascii_graphic() || b == b' ' {
                out.push(b as char);
            } else {
                out.push('.');
            }
        }
        out.push_str("|\n");
    }
    if out.is_empty() {
        "(empty)".into()
    } else {
        out
    }
}
