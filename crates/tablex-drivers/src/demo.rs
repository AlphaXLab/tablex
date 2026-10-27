use tablex_core::{DatabaseSession, Result};

const SCHEMA_SQL: &str = include_str!("../../../assets/demo_schema.sql");
const SEED_SQL: &str = include_str!("../../../assets/demo_seed.sql");

/// Create the demo catalog and insert sample rows when `customers` is empty.
pub async fn seed_demo(session: &dyn DatabaseSession) -> Result<()> {
    session.execute(SCHEMA_SQL, 1).await?;
    // Databases created before `is_active` existed keep their rows. Add the
    // boolean column so the cell menu has something to edit.
    let has_active = session
        .execute(
            "SELECT COUNT(*) AS n FROM pragma_table_info('customers') WHERE name = 'is_active'",
            1,
        )
        .await?;
    let missing = has_active
        .result
        .as_ref()
        .and_then(|set| set.rows.first())
        .and_then(|row| row.first())
        .is_none_or(|cell| cell.display() == "0");
    if missing {
        session
            .execute(
                "ALTER TABLE customers ADD COLUMN is_active BOOLEAN DEFAULT 1",
                1,
            )
            .await?;
    }
    // Short boolean header so the default width is the FALSE + chevron floor,
    // not the column name. Existing demo files keep their rows.
    let has_verified = session
        .execute(
            "SELECT COUNT(*) AS n FROM pragma_table_info('customers') WHERE name = 'verified'",
            1,
        )
        .await?;
    let missing_verified = has_verified
        .result
        .as_ref()
        .and_then(|set| set.rows.first())
        .and_then(|row| row.first())
        .is_none_or(|cell| cell.display() == "0");
    if missing_verified {
        session
            .execute(
                "ALTER TABLE customers ADD COLUMN verified BOOLEAN DEFAULT 0",
                1,
            )
            .await?;
        session
            .execute("UPDATE customers SET verified = 1 WHERE id = 1", 1)
            .await?;
        session
            .execute("UPDATE customers SET verified = NULL WHERE id = 3", 1)
            .await?;
    }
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
