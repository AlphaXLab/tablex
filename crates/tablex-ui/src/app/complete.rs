//! SQL completion from keywords and the cached schema.

use tablex_core::{CellValue, EngineKind, ResultSet};

use super::{SideKind, TabKind, TableXApp};

#[derive(Clone)]
pub(super) struct Suggestion {
    pub label: String,
    pub insert: String,
}

pub(super) struct Completion {
    pub start: usize,
    pub end: usize,
    pub prefix: String,
    pub items: Vec<Suggestion>,
}

#[derive(Clone)]
pub(super) struct CachedColumn {
    pub schema: String,
    pub table: String,
    pub column: String,
}

const KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "NULL",
    "IS",
    "IN",
    "LIKE",
    "BETWEEN",
    "INSERT",
    "INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE",
    "CREATE",
    "TABLE",
    "DROP",
    "ALTER",
    "INDEX",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "FULL",
    "ON",
    "GROUP",
    "BY",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "AS",
    "DISTINCT",
    "HAVING",
    "UNION",
    "ALL",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "EXISTS",
    "WITH",
    "ASC",
    "DESC",
    "PRIMARY",
    "KEY",
    "FOREIGN",
    "REFERENCES",
    "CONSTRAINT",
    "DEFAULT",
    "TRUE",
    "FALSE",
    "COUNT",
    "SUM",
    "AVG",
    "MIN",
    "MAX",
    "CAST",
];

impl TableXApp {
    pub(super) fn ensure_column_catalog(&mut self, connection_id: uuid::Uuid) {
        if self.column_cache.contains_key(&connection_id)
            || self.columns_requested.contains(&connection_id)
        {
            return;
        }
        let Some(engine) = self.store.get(connection_id).map(|config| config.engine) else {
            return;
        };
        let Some(sql) = column_catalog_sql(engine) else {
            return;
        };
        self.columns_requested.insert(connection_id);
        self.run_side(connection_id, sql, SideKind::ColumnCatalog, 20_000);
    }

    pub(super) fn store_column_catalog(
        &mut self,
        connection_id: uuid::Uuid,
        result: Option<ResultSet>,
    ) {
        let Some(set) = result else {
            return;
        };
        let mut rows = Vec::new();
        for row in &set.rows {
            let schema = cell_at(row, 0);
            let table = cell_at(row, 1);
            let column = cell_at(row, 2);
            if table.is_empty() || column.is_empty() {
                continue;
            }
            rows.push(CachedColumn {
                schema,
                table,
                column,
            });
        }
        self.column_cache.insert(connection_id, rows);
    }

    pub(super) fn completion_at(&self, index: usize) -> Option<Completion> {
        let tab = self.tabs.get(index)?;
        if tab.kind != TabKind::Query {
            return None;
        }
        let (start, end, prefix, qualifier) = token_before(&tab.sql, tab.cursor);
        if in_string(&tab.sql, end) {
            return None;
        }
        let connection_id = tab.connection_id;
        let mut items = Vec::new();
        if let Some(qualifier) = qualifier.as_deref() {
            items.extend(self.qualified_hits(connection_id, qualifier, &prefix));
        } else if prefix.is_empty() {
            items.extend(self.table_hits(connection_id, &prefix));
            items.extend(self.schema_hits(connection_id, &prefix));
            items.extend(keyword_hits(&prefix));
        } else {
            items.extend(keyword_hits(&prefix));
            items.extend(self.schema_hits(connection_id, &prefix));
            items.extend(self.table_hits(connection_id, &prefix));
            items.extend(self.column_hits(connection_id, None, &prefix));
        }
        dedup_suggestions(&mut items);
        items.truncate(14);
        if items.is_empty() {
            return None;
        }
        Some(Completion {
            start,
            end,
            prefix,
            items,
        })
    }

    pub(super) fn refresh_completion(&mut self, index: usize, force: bool) {
        let tab_id = self.tabs.get(index).map(|tab| tab.id).unwrap_or(0);
        let Some(found) = self.completion_at(index) else {
            self.complete_open = false;
            return;
        };
        if !force && found.prefix.is_empty() {
            // Ctrl+Space on an empty token opens the list. Keep it until Esc,
            // a click, or the caret moves onto a real prefix.
            if self.complete_open && self.complete_prefix.is_empty() && !self.complete_dismissed {
                return;
            }
            self.complete_open = false;
            return;
        }
        if self.complete_dismissed && !force && found.prefix == self.complete_prefix {
            self.complete_open = false;
            return;
        }
        let same = self.complete_open
            && self.complete_for == tab_id
            && self.complete_prefix == found.prefix
            && self.complete_items.len() == found.items.len();
        self.complete_dismissed = false;
        self.complete_for = tab_id;
        self.complete_start = found.start;
        self.complete_end = found.end;
        self.complete_prefix = found.prefix;
        self.complete_items = found.items;
        self.complete_open = true;
        if !same || self.complete_index >= self.complete_items.len() {
            self.complete_index = 0;
        }
    }

    pub(super) fn nudge_completion(&mut self, delta: i32) {
        if self.complete_items.is_empty() {
            return;
        }
        let len = self.complete_items.len() as i32;
        let next = (self.complete_index as i32 + delta).rem_euclid(len);
        self.complete_index = next as usize;
    }

    pub(super) fn accept_completion(&mut self, index: usize) {
        let pick = self.complete_index;
        self.accept_completion_at(index, pick);
    }

    pub(super) fn accept_completion_at(&mut self, index: usize, pick: usize) {
        let Some(item) = self.complete_items.get(pick).cloned() else {
            self.complete_open = false;
            return;
        };
        let start = self.complete_start;
        let end = self.complete_end;
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let chars: Vec<char> = tab.sql.chars().collect();
        let mut start = start.min(chars.len());
        let mut end = end.min(chars.len()).max(start);
        if start > 0 {
            let prev = chars[start - 1];
            if (prev == '"' && item.insert.starts_with('"'))
                || (prev == '`' && item.insert.starts_with('`'))
            {
                start -= 1;
                if end < chars.len() && chars[end] == prev {
                    end += 1;
                }
            }
        }
        let mut next = String::new();
        next.extend(chars[..start].iter());
        next.push_str(&item.insert);
        next.extend(chars[end..].iter());
        let cursor = start + item.insert.chars().count();
        tab.sql = next;
        tab.cursor = cursor;
        self.find_jump = Some((cursor, cursor));
        self.complete_prefix = item.insert;
        self.complete_dismissed = true;
        self.complete_open = false;
    }

    fn quote_for_completion(&self, connection_id: uuid::Uuid, ident: &str) -> String {
        let engine = self.store.get(connection_id).map(|c| c.engine);
        match engine {
            Some(EngineKind::Postgres) => {
                let needs_quote = ident.is_empty()
                    || ident
                        .bytes()
                        .any(|b| b.is_ascii_uppercase() || !(b.is_ascii_alphanumeric() || b == b'_'))
                    || ident.bytes().next().is_some_and(|b| b.is_ascii_digit());
                if needs_quote {
                    format!("\"{}\"", ident.replace('"', "\"\""))
                } else {
                    ident.to_string()
                }
            }
            Some(EngineKind::Mysql) => {
                let needs_quote = ident.is_empty()
                    || ident
                        .bytes()
                        .any(|b| !(b.is_ascii_alphanumeric() || b == b'_'))
                    || ident.bytes().next().is_some_and(|b| b.is_ascii_digit());
                if needs_quote {
                    format!("`{}`", ident.replace('`', "``"))
                } else {
                    ident.to_string()
                }
            }
            Some(e @ (EngineKind::Sqlite | EngineKind::SqlServer)) => {
                let needs_quote = ident.is_empty()
                    || ident
                        .bytes()
                        .any(|b| !(b.is_ascii_alphanumeric() || b == b'_'))
                    || ident.bytes().next().is_some_and(|b| b.is_ascii_digit());
                if needs_quote {
                    tablex_core::quote_ident(e, ident).unwrap_or_else(|_| ident.to_string())
                } else {
                    ident.to_string()
                }
            }
            _ => ident.to_string(),
        }
    }

    fn schema_hits(&self, connection_id: Option<uuid::Uuid>, prefix: &str) -> Vec<Suggestion> {
        let Some(connection_id) = connection_id else {
            return Vec::new();
        };
        let Some(live) = self.live.get(&connection_id) else {
            return Vec::new();
        };
        live.schemas
            .iter()
            .filter(|schema| starts_with_ignore(&schema.name, prefix))
            .map(|schema| Suggestion {
                label: format!("{}  ·  schema", schema.name),
                insert: self.quote_for_completion(connection_id, &schema.name),
            })
            .collect()
    }

    fn table_hits(&self, connection_id: Option<uuid::Uuid>, prefix: &str) -> Vec<Suggestion> {
        let Some(connection_id) = connection_id else {
            return Vec::new();
        };
        let Some(live) = self.live.get(&connection_id) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for schema in &live.schemas {
            let Some(relations) = &schema.relations else {
                continue;
            };
            for relation in relations {
                if starts_with_ignore(&relation.name, prefix) {
                    items.push(Suggestion {
                        label: format!("{}  ·  {}", relation.name, relation.kind.label()),
                        insert: self.quote_for_completion(connection_id, &relation.name),
                    });
                }
            }
        }
        items
    }

    fn column_hits(
        &self,
        connection_id: Option<uuid::Uuid>,
        table: Option<&str>,
        prefix: &str,
    ) -> Vec<Suggestion> {
        let Some(connection_id) = connection_id else {
            return Vec::new();
        };
        let mut items = Vec::new();
        if let Some(rows) = self.column_cache.get(&connection_id) {
            for row in rows {
                if let Some(table) = table {
                    if !row.table.eq_ignore_ascii_case(table)
                        && !format!("{}.{}", row.schema, row.table).eq_ignore_ascii_case(table)
                    {
                        continue;
                    }
                }
                if starts_with_ignore(&row.column, prefix) {
                    items.push(Suggestion {
                        label: format!("{}  ·  {}.{}", row.column, row.schema, row.table),
                        insert: self.quote_for_completion(connection_id, &row.column),
                    });
                }
            }
        }
        if items.is_empty() {
            for tab in &self.tabs {
                if tab.connection_id != Some(connection_id) || tab.kind != TabKind::Table {
                    continue;
                }
                if let Some(table) = table {
                    if !tab.table.eq_ignore_ascii_case(table) {
                        continue;
                    }
                }
                for column in &tab.known_columns {
                    if starts_with_ignore(column, prefix) {
                        items.push(Suggestion {
                            label: format!("{column}  ·  {}", tab.table),
                            insert: self.quote_for_completion(connection_id, column),
                        });
                    }
                }
            }
        }
        items
    }

    fn qualified_hits(
        &self,
        connection_id: Option<uuid::Uuid>,
        qualifier: &str,
        prefix: &str,
    ) -> Vec<Suggestion> {
        let mut items = self.column_hits(connection_id, Some(qualifier), prefix);
        if items.is_empty() {
            let Some(connection_id) = connection_id else {
                return items;
            };
            if let Some(live) = self.live.get(&connection_id) {
                for schema in &live.schemas {
                    if !schema.name.eq_ignore_ascii_case(qualifier) {
                        continue;
                    }
                    let Some(relations) = &schema.relations else {
                        continue;
                    };
                    for relation in relations {
                        if starts_with_ignore(&relation.name, prefix) {
                            items.push(Suggestion {
                                label: format!("{}  ·  {}", relation.name, schema.name),
                                insert: self.quote_for_completion(connection_id, &relation.name),
                            });
                        }
                    }
                }
            }
        }
        items
    }
}

fn column_catalog_sql(engine: EngineKind) -> Option<String> {
    match engine {
        EngineKind::Sqlite => Some(
            "SELECT 'main' AS schema_name, m.name AS table_name, p.name AS column_name
             FROM sqlite_master AS m
             JOIN pragma_table_info(m.name) AS p
             WHERE m.type IN ('table', 'view') AND m.name NOT LIKE 'sqlite_%'
             ORDER BY m.name, p.cid"
                .into(),
        ),
        EngineKind::Postgres => Some(
            "SELECT table_schema AS schema_name, table_name, column_name
             FROM information_schema.columns
             WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY table_schema, table_name, ordinal_position"
                .into(),
        ),
        EngineKind::Mysql => Some(
            "SELECT table_schema AS schema_name, table_name, column_name
             FROM information_schema.columns
             WHERE table_schema = DATABASE()
             ORDER BY table_name, ordinal_position"
                .into(),
        ),
        EngineKind::SqlServer | EngineKind::Redis => None,
    }
}

fn keyword_hits(prefix: &str) -> Vec<Suggestion> {
    KEYWORDS
        .iter()
        .filter(|word| starts_with_ignore(word, prefix))
        .map(|word| Suggestion {
            label: (*word).to_string(),
            insert: (*word).to_string(),
        })
        .collect()
}

fn dedup_suggestions(items: &mut Vec<Suggestion>) {
    let mut seen = std::collections::HashSet::new();
    items.retain(|item| seen.insert(item.insert.to_ascii_lowercase()));
}

fn cell_at(row: &[CellValue], index: usize) -> String {
    match row.get(index) {
        Some(CellValue::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

fn starts_with_ignore(value: &str, prefix: &str) -> bool {
    value.len() >= prefix.len()
        && value.is_char_boundary(prefix.len())
        && value[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn in_string(sql: &str, cursor: usize) -> bool {
    let mut quoted = false;
    for (index, ch) in sql.chars().enumerate() {
        if index >= cursor {
            break;
        }
        if ch == '\'' {
            quoted = !quoted;
        }
    }
    quoted
}

/// Byte-free token ending at `cursor`. Qualifier is the ident before a dot.
fn token_before(sql: &str, cursor: usize) -> (usize, usize, String, Option<String>) {
    let chars: Vec<char> = sql.chars().collect();
    let cursor = cursor.min(chars.len());
    let mut start = cursor;
    while start > 0 && is_ident(chars[start - 1]) {
        start -= 1;
    }
    let prefix: String = chars[start..cursor].iter().collect();
    let qualifier = if start > 0 && chars[start - 1] == '.' {
        let qual_end = start - 1;
        let mut qual = qual_end;
        while qual > 0 && is_ident(chars[qual - 1]) {
            qual -= 1;
        }
        if qual < qual_end {
            Some(chars[qual..qual_end].iter().collect())
        } else {
            None
        }
    } else {
        None
    };
    (start, cursor, prefix, qualifier)
}

fn is_ident(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::{keyword_hits, token_before};

    #[test]
    fn keywords_filter_on_prefix() {
        let hits = keyword_hits("sel");
        assert!(hits.iter().any(|item| item.insert == "SELECT"));
        assert!(!hits.iter().any(|item| item.insert == "FROM"));
    }

    #[test]
    fn dot_splits_qualifier_and_prefix() {
        let sql = "SELECT * FROM customers.na";
        let (start, end, prefix, qualifier) = token_before(sql, sql.chars().count());
        assert_eq!(prefix, "na");
        assert_eq!(qualifier.as_deref(), Some("customers"));
        assert!(start < end);
    }
}
