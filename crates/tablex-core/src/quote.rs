use crate::config::EngineKind;
use crate::{Error, Result};

/// Quote a single identifier for the target engine.
///
/// Embedded quotes are doubled. Empty strings and NUL bytes are rejected so a
/// table name cannot break out of the quoted identifier.
pub fn quote_ident(engine: EngineKind, ident: &str) -> Result<String> {
    if ident.is_empty() || ident.contains('\0') {
        return Err(Error::InvalidIdent);
    }
    match engine {
        EngineKind::Postgres | EngineKind::Sqlite => {
            Ok(format!("\"{}\"", ident.replace('"', "\"\"")))
        }
        EngineKind::Mysql => Ok(format!("`{}`", ident.replace('`', "``"))),
        EngineKind::SqlServer => Ok(format!("[{}]", ident.replace(']', "]]"))),
        EngineKind::Redis => Ok(ident.to_string()),
    }
}

/// `schema.table`, or just `table` for SQLite's `main` database.
pub fn qualified_name(engine: EngineKind, schema: &str, table: &str) -> Result<String> {
    let table = quote_ident(engine, table)?;
    if engine == EngineKind::Sqlite && (schema.is_empty() || schema.eq_ignore_ascii_case("main")) {
        return Ok(table);
    }
    if engine == EngineKind::Redis {
        return Ok(table);
    }
    if schema.is_empty() {
        return Ok(table);
    }
    Ok(format!("{}.{}", quote_ident(engine, schema)?, table))
}

/// Statement that makes `schema` the default for later unqualified SQL.
///
/// Postgres sets `search_path`. MySQL switches database (`USE`). Redis
/// `SELECT`s the DB index. SQLite and SQL Server qualify names instead, so
/// this returns `None`.
pub fn session_schema_sql(engine: EngineKind, schema: &str) -> Result<Option<String>> {
    let schema = schema.trim();
    if schema.is_empty() {
        return Ok(None);
    }
    match engine {
        EngineKind::Postgres => Ok(Some(format!(
            "SET search_path TO {}",
            quote_ident(engine, schema)?
        ))),
        EngineKind::Mysql => Ok(Some(format!("USE {}", quote_ident(engine, schema)?))),
        EngineKind::Redis => {
            let db = schema.strip_prefix("db").unwrap_or(schema);
            if db.is_empty() || !db.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(Error::msg("Redis DB must be an index from 0 to 15"));
            }
            Ok(Some(format!("SELECT {db}")))
        }
        EngineKind::Sqlite | EngineKind::SqlServer => Ok(None),
    }
}

/// `SELECT *` page. Placeholders match the driver binding style.
pub fn select_page_sql(engine: EngineKind, schema: &str, table: &str) -> Result<String> {
    let name = qualified_name(engine, schema, table)?;
    let limit = match engine {
        EngineKind::Mysql => "LIMIT ? OFFSET ?",
        EngineKind::Postgres | EngineKind::Sqlite => "LIMIT $1 OFFSET $2",
        EngineKind::SqlServer => {
            // ORDER BY is required for OFFSET/FETCH on SQL Server.
            return Ok(format!(
                "SELECT * FROM {name} ORDER BY (SELECT NULL) OFFSET @P1 ROWS FETCH NEXT @P2 ROWS ONLY"
            ));
        }
        EngineKind::Redis => {
            return Err(Error::msg(
                "Redis does not use SQL SELECT; browse keys from the sidebar",
            ));
        }
    };
    Ok(format!("SELECT * FROM {name} {limit}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_escapes() {
        assert_eq!(
            quote_ident(EngineKind::Postgres, "a\"b").unwrap(),
            "\"a\"\"b\""
        );
        assert_eq!(quote_ident(EngineKind::Mysql, "a`b").unwrap(), "`a``b`");
        assert_eq!(quote_ident(EngineKind::SqlServer, "a]b").unwrap(), "[a]]b]");
        assert!(quote_ident(EngineKind::Sqlite, "").is_err());
        assert!(quote_ident(EngineKind::Sqlite, "a\0b").is_err());
    }

    #[test]
    fn qualifies_and_picks_placeholders() {
        assert_eq!(
            qualified_name(EngineKind::Postgres, "public", "orders").unwrap(),
            "\"public\".\"orders\""
        );
        assert_eq!(
            qualified_name(EngineKind::Sqlite, "main", "orders").unwrap(),
            "\"orders\""
        );
        assert_eq!(
            select_page_sql(EngineKind::Mysql, "shop", "orders").unwrap(),
            "SELECT * FROM `shop`.`orders` LIMIT ? OFFSET ?"
        );
        assert_eq!(
            select_page_sql(EngineKind::Postgres, "public", "orders").unwrap(),
            "SELECT * FROM \"public\".\"orders\" LIMIT $1 OFFSET $2"
        );
        assert_eq!(
            select_page_sql(EngineKind::SqlServer, "dbo", "orders").unwrap(),
            "SELECT * FROM [dbo].[orders] ORDER BY (SELECT NULL) OFFSET @P1 ROWS FETCH NEXT @P2 ROWS ONLY"
        );
        assert!(select_page_sql(EngineKind::Redis, "0", "keys").is_err());
    }

    #[test]
    fn session_schema_sql_matches_the_engine() {
        assert_eq!(
            session_schema_sql(EngineKind::Postgres, "public").unwrap(),
            Some("SET search_path TO \"public\"".into())
        );
        assert_eq!(
            session_schema_sql(EngineKind::Mysql, "shop").unwrap(),
            Some("USE `shop`".into())
        );
        assert_eq!(
            session_schema_sql(EngineKind::Redis, "db3").unwrap(),
            Some("SELECT 3".into())
        );
        assert_eq!(
            session_schema_sql(EngineKind::Sqlite, "main").unwrap(),
            None
        );
        assert_eq!(
            session_schema_sql(EngineKind::SqlServer, "dbo").unwrap(),
            None
        );
        assert!(session_schema_sql(EngineKind::Redis, "db").is_err());
    }
}
