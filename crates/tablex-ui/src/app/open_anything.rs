//! Centered "Open anything" palette (Ctrl/Cmd+P).
//!
//! TablePlus opens a search field and a filtered list of tables, views, and
//! functions. Arrow keys move the highlight, Enter opens it, Escape closes.
//! This is separate from the sidebar item filter.

use eframe::egui;
use tablex_core::RelationKind;

use super::workspace::schema_row_visible;
use super::TableXApp;

#[derive(Clone)]
pub(super) struct OpenAnythingState {
    pub query: String,
    pub applied: String,
    pub index: usize,
    pub focus: bool,
    pub follow: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum OpenKind {
    Table,
    View,
    Function,
}

impl OpenKind {
    fn label(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::View => "view",
            Self::Function => "function",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct OpenEntry {
    pub schema: String,
    pub name: String,
    pub kind: OpenKind,
}

pub(super) fn filter_entries(entries: &[OpenEntry], query: &str) -> Vec<usize> {
    let query = query.trim().to_ascii_lowercase();
    entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if query.is_empty()
                || entry.name.to_ascii_lowercase().contains(&query)
                || entry.schema.to_ascii_lowercase().contains(&query)
            {
                Some(index)
            } else {
                None
            }
        })
        .collect()
}

pub(super) fn move_highlight(index: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let last = len - 1;
    if delta < 0 {
        index.saturating_sub(delta.unsigned_abs() as usize).min(last)
    } else {
        index.saturating_add(delta as usize).min(last)
    }
}

fn row_label(entry: &OpenEntry) -> String {
    let kind = entry.kind.label();
    if entry.schema.is_empty() || entry.schema.eq_ignore_ascii_case("main") {
        format!("{}    {kind}", entry.name)
    } else {
        format!("{}.{}    {kind}", entry.schema, entry.name)
    }
}

impl TableXApp {
    pub(super) fn open_anything_palette(&mut self) {
        self.screen = super::Screen::Workspace;
        if let Some(state) = &mut self.open_anything {
            state.focus = true;
            return;
        }
        self.open_anything = Some(OpenAnythingState {
            query: String::new(),
            applied: String::new(),
            index: 0,
            focus: true,
            follow: false,
        });
    }

    pub(super) fn show_open_anything(&mut self) {
        let Some(state) = self.open_anything.clone() else {
            return;
        };
        if super::menu::consume_escape(&self.ctx) {
            self.open_anything = None;
            return;
        }
        let mut up = false;
        let mut down = false;
        let mut enter = false;
        self.ctx.input_mut(|input| {
            up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            enter = input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
        });
        let entries = self.collect_open_entries();
        let connected = self
            .focus_id()
            .is_some_and(|id| self.is_connected(id));
        let mut query = state.query.clone();
        let visible_now = filter_entries(&entries, &query);
        let mut index = if up {
            move_highlight(state.index, visible_now.len(), -1)
        } else if down {
            move_highlight(state.index, visible_now.len(), 1)
        } else {
            state.index
        };
        if !visible_now.is_empty() && index >= visible_now.len() {
            index = visible_now.len() - 1;
        }
        let mut open = true;
        let mut clicked = None;
        let ctx = self.ctx.clone();
        let opening = state.focus;
        let follow = state.follow || up || down;
        egui::Window::new("Open anything")
            .id(egui::Id::unique("open-anything"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fade_out(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, -36.0))
            .title_frame(crate::theme::sheet_title_frame(&ctx))
            .show(&ctx, |ui| {
                ui.set_min_width(440.0);
                ui.set_max_width(440.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut query)
                        .id_salt("open-anything-query")
                        .hint_text("Tables, views, functions")
                        .desired_width(420.0),
                );
                if opening {
                    response.request_focus();
                }
                ui.add_space(6.0);
                let typed = query != state.applied;
                let visible = filter_entries(&entries, &query);
                let shown = if typed || visible.is_empty() {
                    0
                } else {
                    index.min(visible.len() - 1)
                };
                if !connected {
                    ui.label("Connect to a database first.");
                    return;
                }
                if visible.is_empty() {
                    ui.label("No matches.");
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt("open-anything-list")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (row, slot) in visible.iter().copied().enumerate() {
                            let entry = &entries[slot];
                            let response = ui.selectable_label(row == shown, row_label(entry));
                            if response.clicked() {
                                clicked = Some(row);
                            }
                            if follow && row == shown {
                                response.scroll_to_me(Some(egui::Align::Center));
                            }
                        }
                    });
            });
        if !open {
            self.open_anything = None;
            return;
        }
        let visible = filter_entries(&entries, &query);
        let typed = query != state.applied;
        if typed {
            index = 0;
        }
        if !visible.is_empty() && index >= visible.len() {
            index = visible.len() - 1;
        }
        let picked = clicked.or(enter.then_some(index).filter(|_| !opening && !visible.is_empty()));
        if let Some(row) = picked {
            if let Some(slot) = visible.get(row).copied() {
                let entry = entries[slot].clone();
                self.open_entry(entry);
                return;
            }
        }
        self.open_anything = Some(OpenAnythingState {
            query: query.clone(),
            applied: query,
            index,
            focus: false,
            follow: false,
        });
    }

    fn collect_open_entries(&mut self) -> Vec<OpenEntry> {
        let Some(id) = self.focus_id().filter(|id| self.is_connected(*id)) else {
            return Vec::new();
        };
        let engine = self.store.get(id).map(|config| config.engine);
        let focus = (self.schema_focus_for == Some(id))
            .then(|| self.schema_focus.clone())
            .flatten();
        let show_system = self.show_system_schemas;
        let schemas = self
            .live
            .get(&id)
            .map(|conn| conn.schemas.clone())
            .unwrap_or_default();
        let mut load = Vec::new();
        let mut entries = Vec::new();
        for schema in &schemas {
            if !schema_row_visible(engine, &schema.name, show_system, focus.as_deref()) {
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
                        let kind = match relation.kind {
                            RelationKind::View => OpenKind::View,
                            RelationKind::Other => OpenKind::Function,
                            RelationKind::Table => OpenKind::Table,
                        };
                        entries.push(OpenEntry {
                            schema: schema.name.clone(),
                            name: relation.name.clone(),
                            kind,
                        });
                    }
                }
            }
        }
        for schema in load {
            self.load_schema(id, &schema);
        }
        entries.sort_by(|left, right| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
                .then(left.schema.cmp(&right.schema))
                .then(left.kind.cmp(&right.kind))
        });
        entries
    }

    fn open_entry(&mut self, entry: OpenEntry) {
        self.open_anything = None;
        let Some(id) = self.focus_id().filter(|id| self.is_connected(*id)) else {
            self.push_toast("Connect to a database first.");
            return;
        };
        match entry.kind {
            OpenKind::Function => {
                let qualified = if entry.schema.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{}.{}", entry.schema, entry.name)
                };
                self.open_query(id, &entry.name, &format!("-- {qualified}\n"));
            }
            OpenKind::Table | OpenKind::View => {
                self.open_table(id, &entry.schema, &entry.name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(schema: &str, name: &str, kind: OpenKind) -> OpenEntry {
        OpenEntry {
            schema: schema.into(),
            name: name.into(),
            kind,
        }
    }

    #[test]
    fn filter_matches_tables_views_and_functions() {
        let entries = vec![
            entry("main", "customers", OpenKind::Table),
            entry("main", "customer_orders", OpenKind::View),
            entry("public", "orders", OpenKind::Table),
            entry("public", "touch_updated", OpenKind::Function),
        ];
        assert_eq!(filter_entries(&entries, "ord"), vec![1, 2]);
        assert_eq!(filter_entries(&entries, "public"), vec![2, 3]);
        assert_eq!(filter_entries(&entries, "touch"), vec![3]);
        assert_eq!(filter_entries(&entries, ""), vec![0, 1, 2, 3]);
        assert_eq!(move_highlight(0, 3, 1), 1);
        assert_eq!(move_highlight(0, 3, -1), 0);
        assert_eq!(move_highlight(2, 3, 1), 2);
        assert_eq!(move_highlight(0, 0, 1), 0);
    }
}
