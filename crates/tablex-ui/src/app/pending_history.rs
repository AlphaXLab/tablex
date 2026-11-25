//! Undo / redo for uncommitted table edits.
//!
//! Staging lives in `Tab.pending`. Each mutation records the previous and next
//! pending values for the touched cells so Undo restores the map without
//! changing how Commit / Discard / dirty highlighting work.

use std::collections::{HashMap, HashSet};

use super::table_sql::PendingValue;

/// Staged row deletes (indexes into the loaded page) and appended insert rows.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) struct RowStage {
    pub deletes: Vec<usize>,
    pub inserts: Vec<HashMap<String, PendingValue>>,
}

/// Snapshot of one undoable batch of pending-map and staged-row mutations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingEdit {
    /// `(row, column, previous)` — `None` means the cell was not pending.
    pub before: Vec<(usize, String, Option<PendingValue>)>,
    /// `(row, column, next)` — `None` means the cell was cleared from pending.
    pub after: Vec<(usize, String, Option<PendingValue>)>,
    /// Row stage before the gesture. Cell edits copy the same stage on both sides
    /// so undo does not drop an unrelated staged delete.
    pub rows_before: RowStage,
    pub rows_after: RowStage,
}

impl PendingEdit {
    #[cfg(test)]
    pub fn cells(
        before: Vec<(usize, String, Option<PendingValue>)>,
        after: Vec<(usize, String, Option<PendingValue>)>,
    ) -> Self {
        Self {
            before,
            after,
            rows_before: RowStage::default(),
            rows_after: RowStage::default(),
        }
    }

    /// No cell diff and no row-stage diff. A row-only edit is not empty.
    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty() && self.rows_before == self.rows_after
    }

    pub fn is_noop(&self) -> bool {
        self.before == self.after && self.rows_before == self.rows_after
    }
}

pub(super) fn capture_rows(
    deletes: &HashSet<usize>,
    inserts: &[HashMap<String, PendingValue>],
) -> RowStage {
    let mut deletes: Vec<usize> = deletes.iter().copied().collect();
    deletes.sort_unstable();
    RowStage {
        deletes,
        inserts: inserts.to_vec(),
    }
}

pub(super) fn apply_rows(
    deletes: &mut HashSet<usize>,
    inserts: &mut Vec<HashMap<String, PendingValue>>,
    stage: RowStage,
) {
    *deletes = stage.deletes.into_iter().collect();
    *inserts = stage.inserts;
}

#[derive(Clone, Debug, Default)]
pub(super) struct PendingHistory {
    undo: Vec<PendingEdit>,
    redo: Vec<PendingEdit>,
}

impl PendingHistory {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Push a completed edit and invalidate the redo branch.
    pub fn push(&mut self, edit: PendingEdit) {
        if edit.is_empty() || edit.is_noop() {
            return;
        }
        self.undo.push(edit);
        self.redo.clear();
    }

    pub fn undo(
        &mut self,
        pending: &mut HashMap<usize, HashMap<String, PendingValue>>,
        rows: &mut RowStage,
    ) -> bool {
        let Some(edit) = self.undo.pop() else {
            return false;
        };
        apply_snapshot(pending, &edit.before);
        *rows = edit.rows_before.clone();
        self.redo.push(edit);
        true
    }

    pub fn redo(
        &mut self,
        pending: &mut HashMap<usize, HashMap<String, PendingValue>>,
        rows: &mut RowStage,
    ) -> bool {
        let Some(edit) = self.redo.pop() else {
            return false;
        };
        apply_snapshot(pending, &edit.after);
        *rows = edit.rows_after.clone();
        self.undo.push(edit);
        true
    }
}

fn apply_snapshot(
    pending: &mut HashMap<usize, HashMap<String, PendingValue>>,
    cells: &[(usize, String, Option<PendingValue>)],
) {
    for (row, column, value) in cells {
        match value {
            Some(next) => {
                pending
                    .entry(*row)
                    .or_default()
                    .insert(column.clone(), next.clone());
            }
            None => {
                if let Some(map) = pending.get_mut(row) {
                    map.remove(column);
                    if map.is_empty() {
                        pending.remove(row);
                    }
                }
            }
        }
    }
}

/// Every cell that differs between two pending maps, for an undo record the
/// per-column snapshot missed.
pub(super) fn map_diff(
    before: &HashMap<usize, HashMap<String, PendingValue>>,
    after: &HashMap<usize, HashMap<String, PendingValue>>,
) -> (
    Vec<(usize, String, Option<PendingValue>)>,
    Vec<(usize, String, Option<PendingValue>)>,
) {
    let mut keys = Vec::new();
    for (row, cells) in before {
        for column in cells.keys() {
            keys.push((*row, column.clone()));
        }
    }
    for (row, cells) in after {
        for column in cells.keys() {
            let key = (*row, column.clone());
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys.sort();
    let side = |map: &HashMap<usize, HashMap<String, PendingValue>>| {
        keys.iter()
            .map(|(row, column)| {
                let value = map.get(row).and_then(|cells| cells.get(column)).cloned();
                (*row, column.clone(), value)
            })
            .collect()
    };
    (side(before), side(after))
}

/// Capture current pending values for the listed cells (for the `before` side).
pub(super) fn snapshot_cells(
    pending: &HashMap<usize, HashMap<String, PendingValue>>,
    rows: &[usize],
    column: &str,
) -> Vec<(usize, String, Option<PendingValue>)> {
    rows.iter()
        .map(|row| {
            let value = pending
                .get(row)
                .and_then(|cells| cells.get(column))
                .cloned();
            (*row, column.to_string(), value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> PendingValue {
        PendingValue::Text(value.into())
    }

    #[test]
    fn undo_redo_restores_pending_map() {
        let mut pending = HashMap::new();
        pending
            .entry(0)
            .or_insert_with(HashMap::new)
            .insert("title".into(), text("alpha"));

        let mut history = PendingHistory::default();
        history.push(PendingEdit::cells(
            vec![(0, "title".into(), Some(text("alpha")))],
            vec![(0, "title".into(), Some(text("beta")))],
        ));

        apply_snapshot(&mut pending, &[(0, "title".into(), Some(text("beta")))]);
        assert_eq!(
            pending.get(&0).and_then(|m| m.get("title")),
            Some(&text("beta"))
        );

        let mut rows = RowStage::default();
        assert!(history.undo(&mut pending, &mut rows));
        assert_eq!(
            pending.get(&0).and_then(|m| m.get("title")),
            Some(&text("alpha"))
        );
        assert!(history.can_redo());

        assert!(history.redo(&mut pending, &mut rows));
        assert_eq!(
            pending.get(&0).and_then(|m| m.get("title")),
            Some(&text("beta"))
        );
        assert!(!history.can_redo());
        assert!(history.can_undo());
    }

    #[test]
    fn undo_clears_a_newly_pending_cell() {
        let mut pending = HashMap::new();
        let mut history = PendingHistory::default();
        history.push(PendingEdit::cells(
            vec![(1, "notes".into(), None)],
            vec![(1, "notes".into(), Some(text("hello")))],
        ));
        apply_snapshot(&mut pending, &[(1, "notes".into(), Some(text("hello")))]);
        let mut rows = RowStage::default();
        assert!(history.undo(&mut pending, &mut rows));
        assert!(pending.is_empty());
    }

    #[test]
    fn push_clears_redo_branch() {
        let mut history = PendingHistory::default();
        history.push(PendingEdit::cells(
            vec![(0, "a".into(), None)],
            vec![(0, "a".into(), Some(text("1")))],
        ));
        let mut pending = HashMap::new();
        apply_snapshot(&mut pending, &[(0, "a".into(), Some(text("1")))]);
        let mut rows = RowStage::default();
        assert!(history.undo(&mut pending, &mut rows));
        assert!(history.can_redo());
        history.push(PendingEdit::cells(
            vec![(0, "a".into(), None)],
            vec![(0, "a".into(), Some(text("2")))],
        ));
        assert!(!history.can_redo());
    }

    #[test]
    fn undo_restores_a_staged_row_delete() {
        let mut pending = HashMap::new();
        let mut deletes = HashSet::new();
        let mut inserts = Vec::new();
        let before = capture_rows(&deletes, &inserts);
        deletes.insert(2);
        inserts.push(HashMap::from([(
            "title".to_string(),
            PendingValue::Text("new".into()),
        )]));
        let after = capture_rows(&deletes, &inserts);
        let mut history = PendingHistory::default();
        history.push(PendingEdit {
            before: Vec::new(),
            after: Vec::new(),
            rows_before: before,
            rows_after: after,
        });
        let mut rows = capture_rows(&deletes, &inserts);
        assert!(history.undo(&mut pending, &mut rows));
        apply_rows(&mut deletes, &mut inserts, rows);
        assert!(deletes.is_empty());
        assert!(inserts.is_empty());
        let mut rows = RowStage::default();
        assert!(history.redo(&mut pending, &mut rows));
        assert_eq!(rows.deletes, vec![2]);
        assert_eq!(rows.inserts.len(), 1);
    }

    fn server_up(message: &str) -> bool {
        let lower = message.to_ascii_lowercase();
        !(lower.contains("connection refused")
            || lower.contains("connect timed out")
            || lower.contains("pool timed out")
            || lower.contains("timed out")
            || lower.contains("network is unreachable")
            || lower.contains("no route to host"))
    }

    /// Stage → undo → redo → commit against a real Postgres table when available.
    #[tokio::test]
    async fn undo_redo_commit_roundtrip_postgres() {
        use std::sync::Arc;

        use tablex_core::{
            CellValue, ConnectionConfig, DatabaseSession, EngineKind, ResultSet, SslMode,
        };
        use tablex_drivers::connect;

        use crate::app::table_sql::{self, PendingValue};

        let mut cfg = ConnectionConfig::new("undo-pg", EngineKind::Postgres);
        cfg.host = std::env::var("TABLEX_PG_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        cfg.port = std::env::var("TABLEX_PG_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(5432);
        cfg.username = std::env::var("TABLEX_PG_USER").unwrap_or_else(|_| "postgres".into());
        cfg.password = std::env::var("TABLEX_PG_PASSWORD").unwrap_or_else(|_| "postgres".into());
        cfg.database = std::env::var("TABLEX_PG_DB").unwrap_or_else(|_| "tablex_test".into());
        cfg.ssl_mode = SslMode::Disable;

        let session: Arc<dyn DatabaseSession> = match connect(&cfg).await {
            Ok(s) => s,
            Err(err) if !server_up(&err.to_string()) => return,
            Err(err) => {
                let msg = err.to_string().to_ascii_lowercase();
                if msg.contains("does not exist")
                    || msg.contains("password authentication failed")
                    || msg.contains("operation not permitted")
                {
                    eprintln!("skipping postgres undo test: {err}");
                    return;
                }
                panic!("postgres connect: {err}");
            }
        };

        session
            .execute(
                "DROP TABLE IF EXISTS undo_demo_e2e;
                 CREATE TABLE undo_demo_e2e (
                   id SERIAL PRIMARY KEY,
                   title TEXT NOT NULL,
                   notes TEXT,
                   amount NUMERIC(10,2)
                 );
                 INSERT INTO undo_demo_e2e (title, notes, amount) VALUES
                   ('alpha', 'first row', 10.50),
                   ('beta', NULL, 20.00),
                   ('gamma', 'third', 30.25);",
                1,
            )
            .await
            .expect("reset");

        let loaded = session
            .execute(
                "SELECT id, title, notes, amount FROM undo_demo_e2e ORDER BY id",
                100,
            )
            .await
            .expect("select");
        let result: ResultSet = loaded.result.expect("rows");

        let mut pending: HashMap<usize, HashMap<String, PendingValue>> = HashMap::new();
        let mut history = PendingHistory::default();

        let stage = |pending: &mut HashMap<usize, HashMap<String, PendingValue>>,
                     history: &mut PendingHistory,
                     row: usize,
                     column: &str,
                     value: PendingValue,
                     original: &ResultSet| {
            let before = snapshot_cells(pending, &[row], column);
            let col = original
                .columns
                .iter()
                .position(|c| c.name == column)
                .expect("column");
            let cell = original
                .rows
                .get(row)
                .and_then(|r| r.get(col))
                .cloned()
                .unwrap_or(CellValue::Null);
            let same = match (&cell, &value) {
                (CellValue::Null, PendingValue::Null) => true,
                (CellValue::Text(a), PendingValue::Text(b)) => a == b,
                _ => false,
            };
            if same {
                if let Some(map) = pending.get_mut(&row) {
                    map.remove(column);
                    if map.is_empty() {
                        pending.remove(&row);
                    }
                }
            } else {
                pending
                    .entry(row)
                    .or_default()
                    .insert(column.to_string(), value);
            }
            let after = snapshot_cells(pending, &[row], column);
            history.push(PendingEdit::cells(before, after));
        };

        stage(
            &mut pending,
            &mut history,
            0,
            "title",
            PendingValue::Text("alpha-edited".into()),
            &result,
        );
        stage(
            &mut pending,
            &mut history,
            1,
            "notes",
            PendingValue::Text("second".into()),
            &result,
        );
        assert_eq!(pending.len(), 2);

        let mut rows = RowStage::default();
        assert!(history.undo(&mut pending, &mut rows));
        assert!(!pending.contains_key(&1));
        assert!(history.can_redo());

        assert!(history.redo(&mut pending, &mut rows));
        assert_eq!(
            pending.get(&1).and_then(|m| m.get("notes")),
            Some(&PendingValue::Text("second".into()))
        );

        let columns: Vec<String> = result.columns.iter().map(|c| c.name.clone()).collect();
        let pk = vec!["id".to_string()];
        for (row, cells) in &pending {
            let original = &result.rows[*row];
            let changes: Vec<(String, PendingValue)> = cells
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            let sql = table_sql::update_sql(
                EngineKind::Postgres,
                "public",
                "undo_demo_e2e",
                &pk,
                &columns,
                original,
                &changes,
            )
            .expect("sql");
            session.execute(&sql, 1).await.expect("commit");
        }

        let check = session
            .execute(
                "SELECT title, notes FROM undo_demo_e2e WHERE id IN (1, 2) ORDER BY id",
                10,
            )
            .await
            .expect("verify")
            .result
            .expect("rows");
        assert_eq!(check.rows[0][0], CellValue::Text("alpha-edited".into()));
        assert_eq!(check.rows[1][1], CellValue::Text("second".into()));
    }
}
