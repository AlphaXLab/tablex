//! Split workspace panes. The active pane's tabs live on the app; every other
//! pane's tabs sit in a slot. Focusing a pane swaps those two vectors.

use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaneAxis {
    /// Side by side.
    Horizontal,
    /// Stacked.
    Vertical,
}

struct Parked<T> {
    id: u64,
    items: Vec<T>,
    active_item: usize,
}

pub(super) struct PaneMemory<T> {
    parked: Vec<Parked<T>>,
    active: usize,
    pub axis: PaneAxis,
    next_id: u64,
}

impl<T> PaneMemory<T> {
    pub(super) fn new() -> Self {
        Self {
            parked: vec![Parked {
                id: 1,
                items: Vec::new(),
                active_item: 0,
            }],
            active: 0,
            axis: PaneAxis::Horizontal,
            next_id: 2,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.parked.len()
    }

    pub(super) fn active(&self) -> usize {
        self.active
    }

    pub(super) fn active_id(&self) -> u64 {
        self.parked[self.active].id
    }

    /// Items stored for a pane that is not the active one.
    ///
    /// The active slot is empty: those tabs live in the caller's vector.
    pub(super) fn parked_items(&self, index: usize) -> (&[T], usize) {
        let slot = &self.parked[index];
        (&slot.items, slot.active_item)
    }

    pub(super) fn focus(&mut self, index: usize, live: &mut Vec<T>, live_active: &mut usize) {
        if index == self.active || index >= self.parked.len() {
            return;
        }
        std::mem::swap(live, &mut self.parked[self.active].items);
        self.parked[self.active].active_item = *live_active;
        std::mem::swap(live, &mut self.parked[index].items);
        *live_active = self.parked[index].active_item;
        if !live.is_empty() && *live_active >= live.len() {
            *live_active = live.len() - 1;
        }
        self.active = index;
    }

    /// Insert an empty pane to the right (or below) the active one.
    pub(super) fn insert_after_active(&mut self) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let index = self.active + 1;
        self.parked.insert(
            index,
            Parked {
                id,
                items: Vec::new(),
                active_item: 0,
            },
        );
        index
    }

    /// Drop panes that have no tabs. The caller's vector is the active pane.
    pub(super) fn collapse_empty(&mut self, live: &mut Vec<T>, live_active: &mut usize) {
        if self.parked.len() <= 1 {
            return;
        }
        let others_empty = self
            .parked
            .iter()
            .enumerate()
            .any(|(index, slot)| index != self.active && slot.items.is_empty());
        if !live.is_empty() && !others_empty {
            return;
        }
        std::mem::swap(live, &mut self.parked[self.active].items);
        self.parked[self.active].active_item = *live_active;
        let active_id = self.parked[self.active].id;
        self.parked.retain(|slot| !slot.items.is_empty());
        if self.parked.is_empty() {
            self.parked.push(Parked {
                id: active_id,
                items: Vec::new(),
                active_item: 0,
            });
            self.active = 0;
            live.clear();
            *live_active = 0;
            return;
        }
        if let Some(index) = self.parked.iter().position(|slot| slot.id == active_id) {
            self.active = index;
        } else {
            self.active = self.active.min(self.parked.len() - 1);
        }
        std::mem::swap(live, &mut self.parked[self.active].items);
        *live_active = self.parked[self.active].active_item;
        if !live.is_empty() && *live_active >= live.len() {
            *live_active = live.len() - 1;
        }
    }

    /// Close the pane at `index`. If it's the active pane, focus a sibling.
    pub(super) fn close_pane(
        &mut self,
        index: usize,
        live: &mut Vec<T>,
        live_active: &mut usize,
    ) {
        if self.parked.len() <= 1 || index >= self.parked.len() {
            return;
        }
        if index == self.active {
            live.clear();
            self.parked.remove(index);
            self.active = self.active.min(self.parked.len() - 1);
            std::mem::swap(live, &mut self.parked[self.active].items);
            *live_active = self.parked[self.active].active_item;
            if !live.is_empty() && *live_active >= live.len() {
                *live_active = live.len() - 1;
            }
        } else {
            self.parked.remove(index);
            if index < self.active {
                self.active -= 1;
            }
        }
    }

    /// Retain only items satisfying `keep` across all panes, collapsing emptied panes.
    pub(super) fn retain_where(
        &mut self,
        live: &mut Vec<T>,
        live_active: &mut usize,
        keep: impl Fn(&T) -> bool,
    ) {
        std::mem::swap(live, &mut self.parked[self.active].items);
        self.parked[self.active].active_item = *live_active;
        for slot in &mut self.parked {
            slot.items.retain(&keep);
            if !slot.items.is_empty() && slot.active_item >= slot.items.len() {
                slot.active_item = slot.items.len() - 1;
            } else if slot.items.is_empty() {
                slot.active_item = 0;
            }
        }
        std::mem::swap(live, &mut self.parked[self.active].items);
        *live_active = self.parked[self.active].active_item;
        self.collapse_empty(live, live_active);
    }

    /// Take every tab and leave a single empty pane.
    pub(super) fn take_all(&mut self, live: &mut Vec<T>) -> Vec<T> {
        std::mem::swap(live, &mut self.parked[self.active].items);
        let mut all = Vec::new();
        for slot in &mut self.parked {
            all.append(&mut slot.items);
        }
        let id = self.parked.first().map(|slot| slot.id).unwrap_or(1);
        self.parked.clear();
        self.parked.push(Parked {
            id,
            items: Vec::new(),
            active_item: 0,
        });
        self.active = 0;
        self.axis = PaneAxis::Horizontal;
        live.clear();
        all
    }
}

pub(super) fn pane_rect(
    full: egui::Rect,
    count: usize,
    index: usize,
    gap: f32,
    axis: PaneAxis,
) -> egui::Rect {
    let count = count.max(1) as f32;
    let index = index as f32;
    let gaps = gap * (count - 1.0);
    match axis {
        PaneAxis::Horizontal => {
            let width = ((full.width() - gaps) / count).max(1.0);
            let x = full.min.x + index * (width + gap);
            egui::Rect::from_min_size(egui::pos2(x, full.min.y), egui::vec2(width, full.height()))
        }
        PaneAxis::Vertical => {
            let height = ((full.height() - gaps) / count).max(1.0);
            let y = full.min.y + index * (height + gap);
            egui::Rect::from_min_size(egui::pos2(full.min.x, y), egui::vec2(full.width(), height))
        }
    }
}

impl super::TableXApp {
    pub(super) fn split_pane(&mut self, axis: PaneAxis) {
        let snapshot = self.tabs.get(self.active_tab).map(|tab| {
            (
                tab.kind,
                tab.connection_id,
                tab.sql.clone(),
                tab.schema.clone(),
                tab.table.clone(),
                tab.title.clone(),
                tab.mode,
            )
        });
        self.panes.axis = axis;
        let slot = self.panes.insert_after_active();
        self.panes
            .focus(slot, &mut self.tabs, &mut self.active_tab);
        if let Some((kind, connection_id, sql, schema, table, title, mode)) = snapshot {
            match kind {
                super::TabKind::Table => {
                    if let Some(id) = connection_id {
                        self.open_table_mode(id, &schema, &table, mode, true);
                    }
                }
                super::TabKind::Query => {
                    if let Some(id) = connection_id {
                        self.open_query(id, &title, &sql);
                    } else {
                        self.new_query();
                        if let Some(tab) = self.tabs.last_mut() {
                            tab.sql = sql;
                            tab.title = title;
                        }
                    }
                }
                super::TabKind::Diagram => {
                    self.open_diagram();
                }
            }
        }
        self.pane_focus_after = Some(self.panes.active());
        let message = match axis {
            PaneAxis::Horizontal => "Split the workspace to the right.",
            PaneAxis::Vertical => "Split the workspace downward.",
        };
        self.push_toast(message);
    }

    pub(super) fn cycle_pane(&mut self, delta: isize) {
        if self.panes.len() <= 1 {
            self.push_toast(
                "This workspace has one pane. Use Split Pane Right or Split Pane Down.",
            );
            return;
        }
        let next = (self.panes.active() as isize + delta).rem_euclid(self.panes.len() as isize) as usize;
        self.panes
            .focus(next, &mut self.tabs, &mut self.active_tab);
        self.pane_focus_after = Some(next);
    }

    pub(super) fn close_active_pane(&mut self) {
        if self.panes.len() <= 1 {
            return;
        }
        let active = self.panes.active();
        self.panes
            .close_pane(active, &mut self.tabs, &mut self.active_tab);
        self.pane_focus_after = Some(self.panes.active());
        self.push_toast("Closed split pane.");
    }

    pub(super) fn close_pane_at(&mut self, index: usize) {
        if self.panes.len() <= 1 {
            return;
        }
        self.panes
            .close_pane(index, &mut self.tabs, &mut self.active_tab);
        self.pane_focus_after = Some(self.panes.active());
        self.push_toast("Closed split pane.");
    }

    pub(super) fn unsplit_all(&mut self) {
        if self.panes.len() <= 1 {
            return;
        }
        let all = self.panes.take_all(&mut self.tabs);
        self.tabs = all;
        self.active_tab = 0;
        self.pane_focus_after = Some(0);
        self.push_toast("Unsplit all panes.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_the_live_pane_restores_the_sibling() {
        let mut panes = PaneMemory::new();
        let mut live = vec!["customers"];
        let mut active = 0;
        let index = panes.insert_after_active();
        panes.focus(index, &mut live, &mut active);
        live = vec!["orders"];
        active = 0;
        // Close the only tab in the active pane, the same state Ctrl+W leaves.
        live.clear();
        panes.collapse_empty(&mut live, &mut active);
        assert_eq!(panes.len(), 1);
        assert_eq!(live, vec!["customers"]);
    }

    #[test]
    fn close_pane_removes_pane_and_restores_sibling() {
        let mut panes = PaneMemory::new();
        let mut live = vec!["customers"];
        let mut active = 0;
        let index = panes.insert_after_active();
        panes.focus(index, &mut live, &mut active);
        live = vec!["orders"];
        active = 0;
        assert_eq!(panes.len(), 2);
        panes.close_pane(index, &mut live, &mut active);
        assert_eq!(panes.len(), 1);
        assert_eq!(live, vec!["customers"]);
    }

    #[test]
    fn split_focus_and_collapse_keep_each_panes_tabs() {
        let mut panes = PaneMemory::new();
        let mut live = vec!["customers", "orders"];
        let mut active = 1;
        let index = panes.insert_after_active();
        panes.focus(index, &mut live, &mut active);
        assert!(live.is_empty());
        live.push("SQL Query");
        active = 0;
        assert_eq!(panes.len(), 2);
        panes.focus(0, &mut live, &mut active);
        assert_eq!(live, vec!["customers", "orders"]);
        assert_eq!(active, 1);
        panes.focus(1, &mut live, &mut active);
        assert_eq!(live, vec!["SQL Query"]);
        live.clear();
        panes.collapse_empty(&mut live, &mut active);
        assert_eq!(panes.len(), 1);
        assert_eq!(live, vec!["customers", "orders"]);
        assert_eq!(active, 1);
    }

    #[test]
    fn take_all_returns_every_pane() {
        let mut panes = PaneMemory::new();
        let mut live = vec![1, 2];
        let mut active = 0;
        let index = panes.insert_after_active();
        panes.focus(index, &mut live, &mut active);
        live.push(3);
        let all = panes.take_all(&mut live);
        assert_eq!(all, vec![1, 2, 3]);
        assert!(live.is_empty());
        assert_eq!(panes.len(), 1);
    }
}
