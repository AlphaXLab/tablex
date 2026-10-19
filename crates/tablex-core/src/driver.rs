use async_trait::async_trait;

use crate::config::EngineKind;
use crate::result::{RelationInfo, SchemaInfo, StatementOutcome};
use crate::Result;

/// One open database, shared by PostgreSQL, MySQL/MariaDB, and SQLite.
///
/// Implementations must be safe to call from a background runtime. The UI
/// never awaits this trait on the frame thread.
#[async_trait]
pub trait DatabaseSession: Send + Sync {
    fn engine(&self) -> EngineKind;

    async fn list_schemas(&self) -> Result<Vec<SchemaInfo>>;

    async fn list_relations(&self, schema: &str) -> Result<Vec<RelationInfo>>;

    /// Read one page of a table or view. `limit` is the page size; drivers
    /// may fetch one extra row to set [`crate::ResultSet::truncated`].
    async fn fetch_table(
        &self,
        schema: &str,
        table: &str,
        limit: u64,
        offset: u64,
    ) -> Result<StatementOutcome>;

    /// Run ad-hoc SQL. Row-producing statements are capped at `max_rows`.
    async fn execute(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome>;
}
