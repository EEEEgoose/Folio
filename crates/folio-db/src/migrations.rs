use chrono::Utc;
use rusqlite::{params, Connection};

use crate::error::DbResult;

const MIGRATION_001_SQL: &str = include_str!("sql/001_initial_schema.sql");
const MIGRATION_002_SQL: &str = include_str!("sql/002_milestone2_schema.sql");
const MIGRATION_003_SQL: &str = include_str!("sql/003_milestone3_sync_schema.sql");
const MIGRATION_004_SQL: &str = include_str!("sql/004_milestone4_schema.sql");

struct Migration {
    version: i32,
    name: &'static str,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "001_initial_schema",
        sql: MIGRATION_001_SQL,
    },
    Migration {
        version: 2,
        name: "002_milestone2_schema",
        sql: MIGRATION_002_SQL,
    },
    Migration {
        version: 3,
        name: "003_milestone3_sync_schema",
        sql: MIGRATION_003_SQL,
    },
    Migration {
        version: 4,
        name: "004_milestone4_schema",
        sql: MIGRATION_004_SQL,
    },
];

/// 配置 SQLite 连接运行期参数（WAL 并发读写安全 + 外键约束 + busy_timeout）
pub fn configure_connection(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        ",
    )?;
    Ok(())
}

/// 幂等执行全部未应用的 Schema 迁移
pub fn run_migrations(conn: &mut Connection) -> DbResult<usize> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );
        ",
    )?;

    let mut applied_count = 0usize;
    for m in MIGRATIONS {
        let already_applied: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
            params![m.version],
            |row| row.get(0),
        )?;

        if !already_applied {
            let tx = conn.transaction()?;
            tx.execute_batch(m.sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                params![m.version, m.name, Utc::now().to_rfc3339()],
            )?;
            tx.commit()?;
            applied_count += 1;
        }
    }

    Ok(applied_count)
}
