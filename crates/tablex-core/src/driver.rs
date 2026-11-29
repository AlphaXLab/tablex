use async_trait::async_trait;

use crate::config::EngineKind;
use crate::result::{ColumnInfo, RelationInfo, SchemaInfo, StatementOutcome};
use crate::Result;

/// One batch from a streaming read. Rows are display text, same as the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultBatch {
    pub columns: Vec<ColumnInfo>,
    pub rows: Vec<Vec<Option<String>>>,
}

/// Forward-only row cursor. Dropping it cancels the read.
#[async_trait]
pub trait BatchCursor: Send {
    async fn next_batch(&mut self) -> Result<Option<ResultBatch>>;
}

/// A transaction pinned to one connection.
///
/// `commit` and `rollback` consume the transaction. Dropping it without
/// either still rolls back on the drivers that support it.
#[async_trait]
pub trait ImportTxn: Send {
    async fn execute(&mut self, sql: &str, max_rows: u64) -> Result<StatementOutcome>;
    async fn commit(&mut self) -> Result<()>;
    async fn rollback(&mut self) -> Result<()>;
}

/// One open database, shared by PostgreSQL, MySQL/MariaDB, and SQLite.
///
/// Implementations must be safe to call from a background runtime. The UI
/// never awaits this trait on the frame thread.
#[async_trait]
pub trait DatabaseSession: Send + Sync {
    fn engine(&self) -> EngineKind;

    /// Databases on this server that the connection can switch to.
    ///
    /// PostgreSQL and SQL Server host multiple databases per server; each
    /// database has its own schemas. MySQL, SQLite, and Redis represent
    /// databases directly via [`list_schemas`](Self::list_schemas) and return
    /// an empty list here.
    async fn list_databases(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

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

    /// Run ad-hoc SQL with session-level read-only enforcement where the engine supports it.
    async fn execute_read_only(&self, sql: &str, max_rows: u64) -> Result<StatementOutcome> {
        self.execute(sql, max_rows).await
    }

    /// Ask the server to stop statements this session is running.
    ///
    /// Postgres cancels other `tablex` backends. MySQL issues `KILL QUERY`.
    /// SQLite trips the progress handler so `sqlite3_interrupt` fires.
    /// Drivers without a cancel path succeed and leave the statement running.
    async fn cancel(&self) -> Result<()> {
        Ok(())
    }

    /// Make `schema` the default for later unqualified SQL on this session.
    ///
    /// Postgres stores it and applies `SET search_path` on the connection that
    /// runs each statement. MySQL `USE`s the database the same way. Redis
    /// `SELECT`s that DB. SQLite and SQL Server qualify names in generated SQL
    /// and the default is a no-op.
    async fn set_default_schema(&self, _schema: &str) -> Result<()> {
        Ok(())
    }

    /// Column names and catalog types for one table, in table order.
    async fn list_columns(&self, schema: &str, table: &str) -> Result<Vec<ColumnInfo>>;

    /// Start a transaction on a single connection.
    async fn begin(&self) -> Result<Box<dyn ImportTxn>>;

    /// SQL that has to run on the same connection as later statements.
    ///
    /// Postgres `SET search_path` and MySQL `USE` stick to one pooled
    /// connection. A transaction opened with [`begin`](Self::begin) runs them
    /// once so the statements inside it see the sidebar schema.
    fn connection_prelude(&self) -> Option<String> {
        None
    }

    /// Stream `sql` in batches. Callers must not assume a row cap.
    async fn query_batches(&self, sql: &str, batch_rows: u64) -> Result<Box<dyn BatchCursor>>;
}
