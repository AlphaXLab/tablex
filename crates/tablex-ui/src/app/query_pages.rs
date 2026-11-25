//! One result page per statement, and Stop while a query is running.

use std::collections::HashMap;

use tablex_core::{EngineKind, StatementOutcome};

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
        let raw_script = if all {
            tab.sql.trim().to_string()
        } else {
            super::statement_at(&tab.sql, cursor)
        };
        if raw_script.is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        let script = substitute_sql_parameters(&raw_script, &tab.query_params);
        if script.is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        let engine = self
            .store
            .get(connection_id)
            .map(|c| c.engine)
            .unwrap_or(EngineKind::Postgres);
        let statements = if all {
            tablex_core::split_statements_for(&script, engine)
        } else {
            vec![script.clone()]
        };
        if statements.is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        if self
            .store
            .get(connection_id)
            .is_some_and(|c| c.environment == tablex_core::Environment::Production)
        {
            let mut warning = None;
            for stmt in &statements {
                if let Some(reason) = is_destructive_statement(stmt) {
                    warning = Some(reason);
                    break;
                }
            }
            if let Some(reason) = warning {
                if self.confirm_query.is_none() {
                    let preview = if script.len() > 300 {
                        format!("{}…", &script[..300])
                    } else {
                        script.clone()
                    };
                    self.confirm_query = Some(super::ConfirmQueryDialog {
                        tab_index: index,
                        all,
                        warning: reason.to_string(),
                        sql_preview: preview,
                    });
                    return;
                }
            }
        }
        self.execute_editor_pages(index, statements);
    }

    pub(super) fn execute_editor_pages(&mut self, index: usize, statements: Vec<String>) {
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
        let Some(connection_id) = self.tabs[index].connection_id else {
            return;
        };
        let engine = self.store.get(connection_id).map(|c| c.engine);
        let sql = self.tabs[index].pages[page_index].sql.clone();
        if self.read_only && !super::statement_is_read_only_for(&sql, engine) {
            self.tabs[index].pages[page_index].request = u64::MAX;
            self.tabs[index].pages[page_index].error =
                Some("Read-only is on. This statement was not run.".into());
            self.tabs[index].active_page = page_index;
            self.sync_query_page(index);
            self.push_toast("Read-only is on. This statement was not run.");
            self.skip_unstarted(index, NOT_RUN);
            return;
        }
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
        if self.read_only {
            self.engine
                .execute_read_only(request, connection_id, sql, max_rows);
        } else {
            self.engine.execute(request, connection_id, sql, max_rows);
        }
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

    pub(super) fn explain_query(&mut self, index: usize, analyze: bool) {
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
        let script = super::statement_at(&tab.sql, cursor);
        let script = if script.trim().is_empty() {
            tab.sql.trim().to_string()
        } else {
            script
        };
        if script.trim().is_empty() {
            self.tabs[index].error = Some("Query is empty".into());
            return;
        }
        let substituted = substitute_sql_parameters(&script, &tab.query_params);
        let engine = self
            .store
            .get(connection_id)
            .map(|c| c.engine)
            .unwrap_or(EngineKind::Sqlite);
        let explain_sql = match explain_sql(engine, &substituted, analyze) {
            Ok(sql) => sql,
            Err(err) => {
                self.tabs[index].error = Some(err.clone());
                self.push_toast(err);
                return;
            }
        };

        self.drop_inflight_pages(index);
        let pages = vec![QueryPage {
            sql: explain_sql,
            request: 0,
            loading: false,
            error: None,
            result: None,
            message: String::new(),
            elapsed_ms: None,
        }];
        self.tabs[index].pages = pages;
        self.tabs[index].active_page = 0;
        self.tabs[index].error = None;
        self.tabs[index].result = None;
        self.tabs[index].message.clear();
        self.start_next_page(index);
    }

    pub(super) fn export_query_results_to_file(&mut self, index: usize, format: &str) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let Some(res) = tab.result.as_ref() else {
            self.push_toast("No query results to export.");
            return;
        };
        if res.columns.is_empty() {
            self.push_toast("Result set is empty.");
            return;
        }
        let col_names: Vec<String> = res.columns.iter().map(|c| c.name.clone()).collect();
        let (bytes, ext) = if format == "xlsx" {
            let b = match tablex_core::excel_export(&col_names, &res.rows) {
                Ok(b) => b,
                Err(err) => {
                    self.push_toast(format!("Excel export failed: {err}"));
                    return;
                }
            };
            (b, "xlsx")
        } else {
            let s = match format {
                "csv" => super::scripts::csv_export(
                    &col_names,
                    &res.rows,
                    &super::scripts::CsvOptions::default(),
                ),
                "tsv" => super::scripts::csv_export(
                    &col_names,
                    &res.rows,
                    &super::scripts::CsvOptions {
                        header: true,
                        delimiter: "\t".into(),
                        null_as: String::new(),
                    },
                ),
                "json" => super::scripts::json_export(&col_names, &res.rows, "null"),
                _ => return,
            };
            (s.into_bytes(), format)
        };
        let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let suggested_name = format!("query_result_{timestamp}.{ext}");
        let home = super::files::user_home();
        let suggested = std::path::PathBuf::from(&home).join(&suggested_name);
        let pick = super::files::pick_path(
            super::files::PickKind::SaveFile,
            &format!("Export query results to {}", format.to_uppercase()),
            &suggested.to_string_lossy(),
        );
        if let super::files::Picked::One(path) = pick {
            match std::fs::write(&path, bytes) {
                Ok(_) => {
                    let file_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("file")
                        .to_string();
                    self.push_toast(format!("Exported {} rows to {file_name}", res.rows.len()));
                    self.status = format!("Exported to {}", path.display());
                }
                Err(err) => {
                    self.push_toast(format!("Export failed: {err}"));
                }
            }
        }
    }

    pub(super) fn copy_query_results_to_clipboard(&mut self, index: usize, format: &str) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let Some(res) = tab.result.as_ref() else {
            self.push_toast("No query results to copy.");
            return;
        };
        if res.columns.is_empty() {
            self.push_toast("Result set is empty.");
            return;
        }
        let col_names: Vec<String> = res.columns.iter().map(|c| c.name.clone()).collect();
        let content = match format {
            "csv" => super::scripts::csv_export(
                &col_names,
                &res.rows,
                &super::scripts::CsvOptions::default(),
            ),
            "tsv" => super::scripts::csv_export(
                &col_names,
                &res.rows,
                &super::scripts::CsvOptions {
                    header: true,
                    delimiter: "\t".into(),
                    null_as: String::new(),
                },
            ),
            "json" => super::scripts::json_export(&col_names, &res.rows, "null"),
            _ => return,
        };
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(content);
            self.push_toast(format!(
                "Copied {} rows as {} to clipboard.",
                res.rows.len(),
                format.to_uppercase()
            ));
        } else {
            self.push_toast("Failed to access system clipboard.");
        }
    }
}

pub(super) fn explain_sql(engine: EngineKind, sql: &str, analyze: bool) -> Result<String, String> {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    match engine {
        EngineKind::Postgres => {
            if analyze {
                Ok(format!("EXPLAIN (ANALYZE, COSTS, VERBOSE, BUFFERS) {trimmed};"))
            } else {
                Ok(format!("EXPLAIN {trimmed};"))
            }
        }
        EngineKind::Mysql => {
            if analyze {
                Ok(format!("EXPLAIN ANALYZE {trimmed};"))
            } else {
                Ok(format!("EXPLAIN {trimmed};"))
            }
        }
        EngineKind::Sqlite => {
            Ok(format!("EXPLAIN QUERY PLAN {trimmed};"))
        }
        EngineKind::SqlServer => {
            Ok(format!("SET SHOWPLAN_TEXT ON;\n{trimmed};\nSET SHOWPLAN_TEXT OFF;"))
        }
        EngineKind::Redis => {
            Err("EXPLAIN is not supported for Redis.".to_string())
        }
    }
}

pub(super) fn extract_sql_parameters(sql: &str) -> Vec<String> {
    let mut params = Vec::new();
    let chars: Vec<char> = sql.chars().collect();
    let len = chars.len();
    let mut i = 0;
    while i < len {
        // Line comment: -- ...
        if chars[i] == '-' && i + 1 < len && chars[i + 1] == '-' {
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // Block comment: /* ... */
        if chars[i] == '/' && i + 1 < len && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            if i + 1 < len {
                i += 2;
            } else {
                i = len;
            }
            continue;
        }
        // Single-quoted string: '...'
        if chars[i] == '\'' {
            i += 1;
            while i < len {
                if chars[i] == '\'' {
                    if i + 1 < len && chars[i + 1] == '\'' {
                        i += 2;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Double-quoted identifier: "..."
        if chars[i] == '"' {
            i += 1;
            while i < len {
                if chars[i] == '"' {
                    if i + 1 < len && chars[i + 1] == '"' {
                        i += 2;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // PostgreSQL cast: ::
        if chars[i] == ':' && i + 1 < len && chars[i + 1] == ':' {
            i += 2;
            continue;
        }
        // Named parameter: :param_name
        if chars[i] == ':' && (i == 0 || chars[i - 1] != ':') {
            let start = i + 1;
            if start < len && (chars[start].is_ascii_alphabetic() || chars[start] == '_') {
                let mut end = start;
                while end < len && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
                    end += 1;
                }
                let param_name: String = chars[start..end].iter().collect();
                if !params.contains(&param_name) {
                    params.push(param_name);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    params
}

fn format_param_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        "NULL".to_string()
    } else if trimmed.eq_ignore_ascii_case("true") {
        "TRUE".to_string()
    } else if trimmed.eq_ignore_ascii_case("false") {
        "FALSE".to_string()
    } else if trimmed.parse::<i64>().is_ok() || trimmed.parse::<f64>().is_ok() {
        trimmed.to_string()
    } else if trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2 {
        trimmed.to_string()
    } else {
        let escaped = trimmed.replace('\'', "''");
        format!("'{escaped}'")
    }
}

pub(super) fn substitute_sql_parameters(sql: &str, params: &HashMap<String, String>) -> String {
    if params.is_empty() {
        return sql.to_string();
    }
    let chars: Vec<char> = sql.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    while i < len {
        // Line comment: -- ...
        if chars[i] == '-' && i + 1 < len && chars[i + 1] == '-' {
            while i < len && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
            if i < len {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        // Block comment: /* ... */
        if chars[i] == '/' && i + 1 < len && chars[i + 1] == '*' {
            out.push(chars[i]);
            out.push(chars[i + 1]);
            i += 2;
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                out.push(chars[i]);
                i += 1;
            }
            if i + 1 < len {
                out.push(chars[i]);
                out.push(chars[i + 1]);
                i += 2;
            }
            continue;
        }
        // Single-quoted string: '...'
        if chars[i] == '\'' {
            out.push(chars[i]);
            i += 1;
            while i < len {
                out.push(chars[i]);
                if chars[i] == '\'' {
                    if i + 1 < len && chars[i + 1] == '\'' {
                        i += 1;
                        out.push(chars[i]);
                        i += 1;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Double-quoted identifier: "..."
        if chars[i] == '"' {
            out.push(chars[i]);
            i += 1;
            while i < len {
                out.push(chars[i]);
                if chars[i] == '"' {
                    if i + 1 < len && chars[i + 1] == '"' {
                        i += 1;
                        out.push(chars[i]);
                        i += 1;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // PostgreSQL type cast: ::
        if chars[i] == ':' && i + 1 < len && chars[i + 1] == ':' {
            out.push(':');
            out.push(':');
            i += 2;
            continue;
        }
        // Named parameter: :param_name
        if chars[i] == ':' && (i == 0 || chars[i - 1] != ':') {
            let start = i + 1;
            if start < len && (chars[start].is_ascii_alphabetic() || chars[start] == '_') {
                let mut end = start;
                while end < len && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
                    end += 1;
                }
                let param_name: String = chars[start..end].iter().collect();
                if let Some(val) = params.get(&param_name) {
                    out.push_str(&format_param_value(val));
                    i = end;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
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

pub(super) fn is_destructive_statement(sql: &str) -> Option<&'static str> {
    let trimmed = sql.trim();
    let lower = trimmed.to_lowercase();
    if lower.starts_with("drop ") {
        return Some("DROP statement");
    }
    if lower.starts_with("truncate ") {
        return Some("TRUNCATE statement");
    }
    if (lower.starts_with("delete from ") || lower.starts_with("delete ")) && !lower.contains(" where ") {
        return Some("DELETE without WHERE clause (will delete all rows)");
    }
    if lower.starts_with("update ") && !lower.contains(" where ") {
        return Some("UPDATE without WHERE clause (will update all rows)");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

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

    #[test]
    fn extract_parameters_finds_named_parameters() {
        let sql = "SELECT * FROM users WHERE id = :user_id AND status = :status AND score > :min_score;";
        let params = extract_sql_parameters(sql);
        assert_eq!(params, vec!["user_id", "status", "min_score"]);
    }

    #[test]
    fn extract_parameters_ignores_strings_comments_and_typecasts() {
        let sql = r#"
            -- This is a comment with :ignored_param
            /* Block comment with :also_ignored */
            SELECT 'string with :fake_param' AS literal, "ident :fake" AS col,
                   amount::text AS casted
            FROM items
            WHERE id = :real_id AND tag = :real_tag;
        "#;
        let params = extract_sql_parameters(sql);
        assert_eq!(params, vec!["real_id", "real_tag"]);
    }

    #[test]
    fn substitute_parameters_safely_escapes_and_formats() {
        let mut params = HashMap::new();
        params.insert("id".to_string(), "42".to_string());
        params.insert("name".to_string(), "O'Connor".to_string());
        params.insert("active".to_string(), "true".to_string());
        params.insert("optional".to_string(), "NULL".to_string());

        let sql = "SELECT * FROM users WHERE id = :id AND name = :name AND active = :active AND bio = :optional;";
        let res = substitute_sql_parameters(sql, &params);
        assert_eq!(
            res,
            "SELECT * FROM users WHERE id = 42 AND name = 'O''Connor' AND active = TRUE AND bio = NULL;"
        );
    }

    #[test]
    fn explain_sql_generates_dialect_appropriate_queries() {
        let sql = "SELECT * FROM users WHERE id = 1";
        assert_eq!(
            explain_sql(EngineKind::Postgres, sql, false).unwrap(),
            "EXPLAIN SELECT * FROM users WHERE id = 1;"
        );
        assert_eq!(
            explain_sql(EngineKind::Postgres, sql, true).unwrap(),
            "EXPLAIN (ANALYZE, COSTS, VERBOSE, BUFFERS) SELECT * FROM users WHERE id = 1;"
        );
        assert_eq!(
            explain_sql(EngineKind::Mysql, sql, false).unwrap(),
            "EXPLAIN SELECT * FROM users WHERE id = 1;"
        );
        assert_eq!(
            explain_sql(EngineKind::Mysql, sql, true).unwrap(),
            "EXPLAIN ANALYZE SELECT * FROM users WHERE id = 1;"
        );
        assert_eq!(
            explain_sql(EngineKind::Sqlite, sql, false).unwrap(),
            "EXPLAIN QUERY PLAN SELECT * FROM users WHERE id = 1;"
        );
        assert_eq!(
            explain_sql(EngineKind::SqlServer, sql, false).unwrap(),
            "SET SHOWPLAN_TEXT ON;\nSELECT * FROM users WHERE id = 1;\nSET SHOWPLAN_TEXT OFF;"
        );
        assert!(explain_sql(EngineKind::Redis, sql, false).is_err());
    }

    #[test]
    fn test_is_destructive_statement_detection() {
        assert!(is_destructive_statement("SELECT * FROM users").is_none());
        assert!(is_destructive_statement("DELETE FROM users WHERE id = 1").is_none());
        assert!(is_destructive_statement("UPDATE users SET name = 'foo' WHERE id = 1").is_none());

        assert!(is_destructive_statement("DROP TABLE users").is_some());
        assert!(is_destructive_statement("TRUNCATE TABLE users").is_some());
        assert!(is_destructive_statement("DELETE FROM users").is_some());
        assert!(is_destructive_statement("DELETE users").is_some());
        assert!(is_destructive_statement("UPDATE users SET name = 'foo'").is_some());
    }
}
