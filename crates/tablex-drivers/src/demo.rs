use tablex_core::{DatabaseSession, Result};

const SCHEMA_SQL: &str = include_str!("../../../assets/demo_schema.sql");
const SEED_SQL: &str = include_str!("../../../assets/demo_seed.sql");

/// Create the demo catalog and insert sample rows when `customers` is empty.
pub async fn seed_demo(session: &dyn DatabaseSession) -> Result<()> {
    session.execute(SCHEMA_SQL, 1).await?;
    let count = session
        .execute("SELECT COUNT(*) AS n FROM customers", 1)
        .await?;
    let empty = count
        .result
        .as_ref()
        .and_then(|set| set.rows.first())
        .and_then(|row| row.first())
        .map(|cell| cell.display() == "0")
        .unwrap_or(true);
    if empty {
        session.execute(SEED_SQL, 1).await?;
    }
    Ok(())
}
