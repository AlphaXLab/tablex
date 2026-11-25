/// One cell in a result grid. Values are display text so every engine can
/// share a single grid without leaking driver-specific types into the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellValue {
    Null,
    Text(String),
}

impl CellValue {
    pub fn display(&self) -> &str {
        match self {
            Self::Null => "NULL",
            Self::Text(text) => text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultSet {
    pub columns: Vec<ColumnInfo>,
    pub rows: Vec<Vec<CellValue>>,
    /// True when another row existed past the requested cap and was dropped.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementOutcome {
    pub result: Option<ResultSet>,
    pub rows_affected: u64,
    pub message: String,
}

impl StatementOutcome {
    pub fn from_parts(result: Option<ResultSet>, rows_affected: u64) -> Self {
        let message = match &result {
            Some(set) => {
                let suffix = if set.truncated { " (truncated)" } else { "" };
                format!(
                    "{} column(s), {} row(s){suffix}",
                    set.columns.len(),
                    set.rows.len()
                )
            }
            None => format!("OK, {rows_affected} row(s) affected"),
        };
        Self {
            result,
            rows_affected,
            message,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    Table,
    View,
    Function,
    Trigger,
    Sequence,
    Other,
}

impl RelationKind {
    pub fn parse(raw: &str) -> Self {
        let kind = raw.to_ascii_lowercase();
        if kind.contains("view") {
            Self::View
        } else if kind.contains("table") || kind == "r" || kind == "p" {
            Self::Table
        } else if kind.contains("trigger") {
            Self::Trigger
        } else if kind.contains("sequence") || kind == "s" {
            Self::Sequence
        } else if kind.contains("function") || kind.contains("procedure") {
            Self::Function
        } else {
            Self::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::View => "view",
            Self::Function => "function",
            Self::Trigger => "trigger",
            Self::Sequence => "sequence",
            Self::Other => "object",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationInfo {
    pub name: String,
    pub kind: RelationKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaInfo {
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_mentions_truncation() {
        let outcome = StatementOutcome::from_parts(
            Some(ResultSet {
                columns: vec![ColumnInfo {
                    name: "id".into(),
                    type_name: "INT".into(),
                }],
                rows: vec![vec![CellValue::Text("1".into())]],
                truncated: true,
            }),
            0,
        );
        assert_eq!(outcome.message, "1 column(s), 1 row(s) (truncated)");
    }

    #[test]
    fn relation_kind_parses_driver_words() {
        assert_eq!(RelationKind::parse("BASE TABLE"), RelationKind::Table);
        assert_eq!(RelationKind::parse("VIEW"), RelationKind::View);
        assert_eq!(RelationKind::parse("materialized view"), RelationKind::View);
        assert_eq!(RelationKind::parse("trigger"), RelationKind::Trigger);
        assert_eq!(RelationKind::parse("sequence"), RelationKind::Sequence);
        assert_eq!(RelationKind::parse("function"), RelationKind::Function);
    }
}
