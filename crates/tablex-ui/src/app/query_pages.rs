//! One result page per statement, and Stop while a query is running.

use tablex_core::StatementOutcome;

use super::{timestamp_now, ConsoleEntry, QueryPage, TabKind, TableXApp};

const CANCELLED: &str = "Query cancelled.";
const NOT_RUN: &str = "Not run because an earlier statement failed.";

impl TableXApp {
    pub(super) fn launch_editor(&mut self, index: usize, all: bool) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.sql.trim().is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        let Some(connection_id) = tab.connection_id else {
            self.tabs[index].error = Some("Connect to a database before running SQL".into());
            return;
        };
        if !self.is_connected(connection_id) {
            self.tabs[index].error = Some("Not connected".into());
            self.tabs[index].loading = false;
            return;
        }
        let cursor = tab.cursor;
        let script = if all {
            tab.sql.trim().to_string()
        } else {
            super::statement_at(&tab.sql, cursor)
        };
        if script.is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        let statements = if all {
            tablex_core::split_statements(&script)
        } else {
            vec![script]
        };
        if statements.is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        self.drop_inflight_pages(index);
        let pages = statements
            .into_iter()
            .map(|sql| QueryPage {
                sql,
                request: 0,
                loading: false,
                error: None,
                result: None,
                message: String::new(),
                elapsed_ms: None,
            })
            .collect();
        self.tabs[index].pages = pages;
        self.tabs[index].active_page = 0;
        self.tabs[index].error = None;
        self.tabs[index].result = None;
        self.tabs[index].message.clear();
        self.start_next_page(index);
    }

    fn drop_inflight_pages(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let stale: Vec<u64> = tab
            .pages
            .drain(..)
            .filter(|page| page.loading && page.request != 0 && page.request != u64::MAX)
            .map(|page| page.request)
            .collect();
        self.cancelled_requests.extend(stale);
    }

    pub(super) fn owns_query_request(&self, request_id: u64) -> bool {
        if request_id == 0 {
            return false;
        }
        if self.cancelled_requests.contains(&request_id) {
            return true;
        }
        self.tabs.iter().any(|tab| {
            tab.pages
                .iter()
                .any(|page| page.request == request_id && page.request != u64::MAX)
        })
    }

    pub(super) fn note_query_success(
        &mut self,
        request_id: u64,
        outcome: StatementOutcome,
        elapsed_ms: u128,
    ) {
        if self.cancelled_requests.remove(&request_id) {
            return;
        }
        let Some((index, page_index)) = self.find_page(request_id) else {
            return;
        };
        if let Some(page) = self.tabs[index].pages.get_mut(page_index) {
            page.loading = false;
            page.error = None;
            page.message = outcome.message.clone();
            page.result = outcome.result;
            page.elapsed_ms = Some(elapsed_ms);
        }
        self.tabs[index].active_page = page_index;
        self.sync_query_page(index);
        let message = self.tabs[index].message.clone();
        self.status = format!("{message} · {elapsed_ms} ms");
        self.start_next_page(index);
    }

    pub(super) fn note_query_failure(&mut self, request_id: u64, message: String) {
        if self.cancelled_requests.remove(&request_id) {
            return;
        }
        let message = friendly_query_error(&message);
        let Some((index, page_index)) = self.find_page(request_id) else {
            return;
        };
        if let Some(page) = self.tabs[index].pages.get_mut(page_index) {
            page.loading = false;
            page.error = Some(message.clone());
            page.result = None;
            page.elapsed_ms = None;
        }
        let skipped = page_index + 1;
        if let Some(tab) = self.tabs.get_mut(index) {
            for page in tab.pages.iter_mut().skip(skipped) {
                if page.request == 0 {
                    page.request = u64::MAX;
                    page.loading = false;
                    page.error = Some(NOT_RUN.into());
                }
            }
            tab.log.push(ConsoleEntry {
                at: timestamp_now(),
                sql: format!("-- {message}"),
                failed: true,
            });
        }
        self.tabs[index].active_page = page_index;
        self.sync_query_page(index);
        self.push_log(format!("-- {message}"), true);
        self.status = message;
    }

    pub(super) fn sync_query_page(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let loading = tab.pages.iter().any(|page| page.loading);
        let active = tab.active_page;
        tab.loading = loading;
        let Some(page) = tab.pages.get(active) else {
            return;
        };
        tab.error = page.error.clone();
        tab.result = page.result.clone();
        tab.message = page.message.clone();
        tab.elapsed_ms = page.elapsed_ms;
        if page.request != 0 && page.request != u64::MAX {
            tab.request = page.request;
        }
    }

    fn start_next_page(&mut self, index: usize) {
        if self.tabs.get(index).is_some_and(|tab| {
            tab.kind != TabKind::Query || tab.pages.iter().any(|page| page.loading)
        }) {
            self.sync_query_page(index);
            return;
        }
        let Some(page_index) = self.tabs[index]
            .pages
            .iter()
            .position(|page| page.request == 0)
        else {
            self.sync_query_page(index);
            return;
        };
        let sql = self.tabs[index].pages[page_index].sql.clone();
        if self.read_only && !super::statement_is_read_only(&sql) {
            self.tabs[index].pages[page_index].request = u64::MAX;
            self.tabs[index].pages[page_index].error =
                Some("Read-only is on. This statement was not run.".into());
            self.tabs[index].active_page = page_index;
            self.sync_query_page(index);
            self.push_toast("Read-only is on. This statement was not run.");
            self.skip_unstarted(index, NOT_RUN);
            return;
        }
        let Some(connection_id) = self.tabs[index].connection_id else {
            return;
        };
        let max_rows = self.tabs[index].row_limit.unwrap_or(u64::MAX);
        let request = self.alloc_request();
        self.tabs[index].pages[page_index].request = request;
        self.tabs[index].pages[page_index].loading = true;
        self.tabs[index].log.push(ConsoleEntry {
            at: timestamp_now(),
            sql: sql.clone(),
            failed: false,
        });
        self.push_log(sql.clone(), false);
        self.engine.execute(request, connection_id, sql, max_rows);
        self.sync_query_page(index);
        self.status = "Running query…".into();
        self.request_tick();
    }

    fn skip_unstarted(&mut self, index: usize, message: &str) {
        if let Some(tab) = self.tabs.get_mut(index) {
            for page in &mut tab.pages {
                if page.request == 0 {
                    page.request = u64::MAX;
                    page.error = Some(message.to_string());
                }
            }
        }
        self.sync_query_page(index);
    }

    fn find_page(&self, request_id: u64) -> Option<(usize, usize)> {
        self.tabs.iter().enumerate().find_map(|(index, tab)| {
            tab.pages
                .iter()
                .position(|page| page.request == request_id)
                .map(|page| (index, page))
        })
    }

    /// Stop query-tab statements on the focused connection and ask the driver to cancel.
    pub(super) fn cancel_running_queries(&mut self) {
        let connection_id = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.connection_id)
            .or_else(|| self.focus_id());
        let Some(connection_id) = connection_id else {
            self.push_toast("No running query.");
            return;
        };
        let mut any = false;
        let mut touched = Vec::new();
        let mut stale = Vec::new();
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if tab.kind != TabKind::Query || tab.connection_id != Some(connection_id) {
                continue;
            }
            let mut changed = false;
            for page in &mut tab.pages {
                let pending = page.loading || page.request == 0;
                if !pending {
                    continue;
                }
                if page.request != 0 {
                    stale.push(page.request);
                }
                page.request = u64::MAX;
                page.loading = false;
                page.error = Some(CANCELLED.into());
                any = true;
                changed = true;
            }
            if changed {
                touched.push(index);
            }
        }
        self.cancelled_requests.extend(stale);
        if !any {
            self.push_toast("No running query.");
            return;
        }
        for index in touched {
            self.sync_query_page(index);
        }
        self.engine.cancel_query(connection_id);
        self.status = CANCELLED.into();
        self.push_toast(CANCELLED);
        self.request_tick();
    }
}

pub(super) fn friendly_query_error(message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    if lower.contains("canceling statement due to user request")
        || lower.contains("cancelling statement due to user request")
        || lower.contains("query execution was interrupted")
        || lower.contains("interrupted")
    {
        CANCELLED.to_string()
    } else {
        message.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::friendly_query_error;

    #[test]
    fn driver_cancel_errors_read_as_cancelled() {
        assert_eq!(
            friendly_query_error("ERROR: canceling statement due to user request"),
            "Query cancelled."
        );
        assert_eq!(
            friendly_query_error("Query error: interrupted"),
            "Query cancelled."
        );
        assert_eq!(
            friendly_query_error("no such table: missing"),
            "no such table: missing"
        );
    }
}
