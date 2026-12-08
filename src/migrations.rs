use crate::*;
pub async fn run(db: &SqlitePool) -> Result<()> {
    let mut tx = db.begin().await?;
    // Acquire SQLite's writer lock before inspecting a migration version.
    sqlx::query("CREATE TABLE IF NOT EXISTS migration_lock(id INTEGER PRIMARY KEY)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT OR IGNORE INTO migration_lock VALUES(1)")
        .execute(&mut *tx)
        .await?;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut *tx)
        .await?;
    if version > 2 {
        return Err(bad(
            "Database is newer than this application; use a matching image or restore a snapshot",
        ));
    }
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(&mut *tx)
        .await?;
    if version < 2 {
        sqlx::raw_sql(include_str!("../migrations/002_admin_sites.sql"))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
