//! Named workspaces: the open connections and tabs, saved in the connection file.

use eframe::egui;
use tablex_core::{SavedPane, SavedTab, SavedWorkspace};
use uuid::Uuid;

use super::{TabKind, TableMode, TableXApp};

impl TableXApp {
    pub(super) fn show_workspace_prompt(&mut self) {
        if !self.workspace_prompt {
            return;
        }
        if super::menu::consume_escape(&self.ctx) {
            self.workspace_prompt = false;
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut draft = self.workspace_draft.clone();
        let existing: Vec<String> = self
            .store
            .workspaces()
            .iter()
            .map(|workspace| workspace.name.clone())
            .collect();
        let ctx = self.ctx.clone();
        egui::Window::new("New Workspace")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .min_width(420.0)
            .max_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .show(&ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label("Save the current tabs, then open an empty workspace with this name.");
                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .desired_width(360.0)
                        .hint_text("Workspace name")
                        .id_salt("workspace-name"),
                );
                if !existing.is_empty() {
                    ui.add_space(8.0);
                    ui.label("Saved");
                    for name in &existing {
                        ui.label(name);
                    }
                }
                ui.add_space(8.0);
                if ui.button("Create").clicked() {
                    save = true;
                }
            });
        self.workspace_draft = draft;
        if save {
            let name = self.workspace_draft.trim().to_string();
            if name.is_empty() {
                self.push_toast("Enter a workspace name.");
            } else {
                self.workspace_prompt = false;
                self.create_workspace(name);
            }
        } else if !open {
            self.workspace_prompt = false;
        }
    }

    pub(super) fn prompt_new_workspace(&mut self) {
        let next = self.store.workspaces().len() + 1;
        self.workspace_draft = format!("Workspace {next}");
        self.workspace_prompt = true;
    }

    pub(super) fn create_workspace(&mut self, name: String) {
        if self.workspace_id.is_none() {
            self.workspace_id = Some(Uuid::new_v4());
            if self.workspace_name.is_empty() {
                self.workspace_name = "Workspace 1".into();
            }
        }
        self.save_current_workspace();
        let id = Uuid::new_v4();
        self.clear_workspace_tabs();
        self.workspace_id = Some(id);
        self.workspace_name = name.clone();
        self.save_current_workspace();
        self.screen = super::Screen::Welcome;
        self.push_toast(format!("Opened workspace {name}."));
    }

    pub(super) fn cycle_workspace(&mut self, delta: isize) {
        self.save_current_workspace();
        let list = self.store.workspaces().to_vec();
        if list.len() < 2 {
            self.push_toast("Save another workspace before switching.");
            return;
        }
        let current = list
            .iter()
            .position(|workspace| Some(workspace.id) == self.workspace_id)
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(list.len() as isize) as usize;
        let saved = list[next].clone();
        let name = saved.name.clone();
        self.begin_restore(saved);
        self.push_toast(format!("Opened workspace {name}."));
    }

    pub(super) fn save_current_workspace(&mut self) {
        let id = self.workspace_id.unwrap_or_else(Uuid::new_v4);
        self.workspace_id = Some(id);
        if self.workspace_name.trim().is_empty() {
            self.workspace_name = "Workspace 1".into();
        }
        let saved = SavedWorkspace {
            id,
            name: self.workspace_name.clone(),
            panes: self.capture_panes(),
            active_pane: self.panes.active(),
            axis: match self.panes.axis {
                super::panes::PaneAxis::Horizontal => "horizontal".into(),
                super::panes::PaneAxis::Vertical => "vertical".into(),
            },
        };
        let mut all = self.store.workspaces().to_vec();
        if let Some(slot) = all.iter_mut().find(|workspace| workspace.id == id) {
            *slot = saved;
        } else {
            all.push(saved);
        }
        self.store.set_workspaces(all);
        if let Err(err) = self.store.save() {
            self.status = format!("Could not save the workspace: {err}");
        }
    }

    fn capture_panes(&self) -> Vec<SavedPane> {
        let mut panes = Vec::new();
        for index in 0..self.panes.len() {
            let (tabs, active) = if index == self.panes.active() {
                (self.tabs.as_slice(), self.active_tab)
            } else {
                self.panes.parked_items(index)
            };
            let saved_tabs = tabs
                .iter()
                .filter_map(|tab| {
                    let kind = match tab.kind {
                        TabKind::Query => "query",
                        TabKind::Table => "table",
                        TabKind::Diagram => return None,
                    };
                    let mode = match tab.mode {
                        TableMode::Data => "data",
                        TableMode::Structure => "structure",
                        TableMode::Index => "index",
                        TableMode::Relation => "relation",
                    };
                    if tab.kind == TabKind::Table && tab.table.is_empty() {
                        return None;
                    }
                    Some(SavedTab {
                        kind: kind.into(),
                        title: tab.title.clone(),
                        connection_id: tab.connection_id,
                        sql: tab.sql.clone(),
                        schema: tab.schema.clone(),
                        table: tab.table.clone(),
                        mode: mode.into(),
                    })
                })
                .collect::<Vec<_>>();
            panes.push(SavedPane {
                active_tab: active.min(saved_tabs.len().saturating_sub(1)),
                tabs: saved_tabs,
            });
        }
        panes
    }

    pub(super) fn clear_workspace_tabs(&mut self) {
        let old = self.panes.take_all(&mut self.tabs);
        for tab in old {
            self.selected_rows.remove(&tab.id);
            self.selection_anchor.remove(&tab.id);
        }
        self.active_tab = 0;
        self.tabs.clear();
    }

    fn begin_restore(&mut self, saved: SavedWorkspace) {
        let needed: Vec<Uuid> = saved
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter())
            .filter_map(|tab| tab.connection_id)
            .filter(|id| self.store.get(*id).is_some() && !self.is_connected(*id))
            .collect();
        self.workspace_id = Some(saved.id);
        self.workspace_name = saved.name.clone();
        let mut seen = std::collections::HashSet::new();
        for id in &needed {
            if seen.insert(*id) {
                self.connect_id(*id);
            }
        }
        if needed.is_empty() {
            self.install_workspace(&saved);
        } else {
            self.pending_restore = Some(saved);
            self.push_toast("Reconnecting workspace tabs…");
        }
    }

    pub(super) fn finish_pending_restore(&mut self) {
        let Some(saved) = self.pending_restore.clone() else {
            return;
        };
        let waiting = saved
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter())
            .any(|tab| {
                tab.connection_id.is_some_and(|id| {
                    self.store.get(id).is_some()
                        && !self.is_connected(id)
                        && !matches!(
                            self.live.get(&id).map(|live| &live.state),
                            Some(super::LiveState::Failed(_))
                        )
                })
            });
        if waiting {
            return;
        }
        self.pending_restore = None;
        self.install_workspace(&saved);
    }

    fn install_workspace(&mut self, saved: &SavedWorkspace) {
        self.clear_workspace_tabs();
        self.panes.axis = if saved.axis == "vertical" {
            super::panes::PaneAxis::Vertical
        } else {
            super::panes::PaneAxis::Horizontal
        };
        let panes = if saved.panes.is_empty() {
            vec![SavedPane {
                tabs: Vec::new(),
                active_tab: 0,
            }]
        } else {
            saved.panes.clone()
        };
        for (index, pane) in panes.iter().enumerate() {
            if index > 0 {
                let slot = self.panes.insert_after_active();
                self.panes.focus(slot, &mut self.tabs, &mut self.active_tab);
            }
            for tab in &pane.tabs {
                self.spawn_saved_tab(tab);
            }
            if !self.tabs.is_empty() {
                self.active_tab = pane.active_tab.min(self.tabs.len() - 1);
            }
        }
        let active = saved.active_pane.min(self.panes.len().saturating_sub(1));
        self.panes
            .focus(active, &mut self.tabs, &mut self.active_tab);
        self.screen = super::Screen::Workspace;
    }

    fn spawn_saved_tab(&mut self, tab: &SavedTab) {
        match tab.kind.as_str() {
            "table" => {
                let Some(connection_id) = tab.connection_id else {
                    return;
                };
                if self.store.get(connection_id).is_none() {
                    return;
                }
                let mode = match tab.mode.as_str() {
                    "structure" => TableMode::Structure,
                    "index" => TableMode::Index,
                    "relation" => TableMode::Relation,
                    _ => TableMode::Data,
                };
                self.open_table_mode(connection_id, &tab.schema, &tab.table, mode, true);
            }
            _ => {
                let title = if tab.title.is_empty() {
                    "SQL Query"
                } else {
                    tab.title.as_str()
                };
                if let Some(connection_id) = tab.connection_id {
                    if self.store.get(connection_id).is_some() {
                        self.open_query(connection_id, title, &tab.sql);
                        return;
                    }
                }
                self.new_query();
                if let Some(current) = self.tabs.last_mut() {
                    current.title = title.to_string();
                    current.sql = tab.sql.clone();
                }
            }
        }
    }
}
