use std::collections::HashSet;

use sqlx::{QueryBuilder, Sqlite, SqlitePool};

use super::models::{now, OutboundTraffic};

pub async fn list_traffic(db: &SqlitePool) -> Result<Vec<OutboundTraffic>, sqlx::Error> {
    sqlx::query_as::<_, OutboundTraffic>("SELECT * FROM outbound_traffics ORDER BY tag")
        .fetch_all(db)
        .await
}

pub async fn get(db: &SqlitePool, tag: &str) -> Result<Option<OutboundTraffic>, sqlx::Error> {
    sqlx::query_as::<_, OutboundTraffic>("SELECT * FROM outbound_traffics WHERE tag = ?")
        .bind(tag)
        .fetch_optional(db)
        .await
}

pub async fn disabled_tags(db: &SqlitePool) -> Result<HashSet<String>, sqlx::Error> {
    let tags: Vec<String> =
        sqlx::query_scalar("SELECT tag FROM outbound_traffics WHERE enabled = 0")
            .fetch_all(db)
            .await?;
    Ok(tags.into_iter().collect())
}

pub async fn upsert_traffic(
    db: &SqlitePool,
    tag: &str,
    up_delta: i64,
    down_delta: i64,
    last_up: i64,
    last_down: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO outbound_traffics (tag, up, down, last_up, last_down, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(tag) DO UPDATE SET
           up = up + excluded.up,
           down = down + excluded.down,
           last_up = excluded.last_up,
           last_down = excluded.last_down,
           updated_at = excluded.updated_at",
    )
    .bind(tag)
    .bind(up_delta)
    .bind(down_delta)
    .bind(last_up)
    .bind(last_down)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_total(db: &SqlitePool, tag: &str, total: i64) -> Result<(), sqlx::Error> {
    let total = total.max(0);
    sqlx::query(
        "INSERT INTO outbound_traffics (tag, total, updated_at)
         VALUES (?, ?, ?)
         ON CONFLICT(tag) DO UPDATE SET
           total = excluded.total,
           updated_at = excluded.updated_at",
    )
    .bind(tag)
    .bind(total)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_enable(db: &SqlitePool, tag: &str, enabled: bool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO outbound_traffics (tag, enabled, updated_at)
         VALUES (?, ?, ?)
         ON CONFLICT(tag) DO UPDATE SET
           enabled = excluded.enabled,
           updated_at = excluded.updated_at",
    )
    .bind(tag)
    .bind(enabled)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn rename_tag(db: &SqlitePool, old_tag: &str, new_tag: &str) -> Result<(), sqlx::Error> {
    if old_tag == new_tag || old_tag.is_empty() || new_tag.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    let existing =
        sqlx::query_as::<_, OutboundTraffic>("SELECT * FROM outbound_traffics WHERE tag = ?")
            .bind(old_tag)
            .fetch_optional(&mut *tx)
            .await?;
    if existing.is_some() {
        sqlx::query("DELETE FROM outbound_traffics WHERE tag = ?")
            .bind(new_tag)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE outbound_traffics SET tag = ?, updated_at = ? WHERE tag = ?")
            .bind(new_tag)
            .bind(now())
            .bind(old_tag)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

// Like client/inbound resets: only the total is cleared, the Xray counter
// baseline stays, so subsequent bytes are billed once (3x-ui's model).
pub async fn reset_traffic(db: &SqlitePool, tag: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE outbound_traffics SET up = 0, down = 0, updated_at = ? WHERE tag = ?")
        .bind(now())
        .bind(tag)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn reset_all(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE outbound_traffics SET up = 0, down = 0, updated_at = ?")
        .bind(now())
        .execute(db)
        .await?;
    Ok(())
}

pub async fn retain_tags(db: &SqlitePool, tags: &[String]) -> Result<(), sqlx::Error> {
    if tags.is_empty() {
        sqlx::query("DELETE FROM outbound_traffics")
            .execute(db)
            .await?;
        return Ok(());
    }
    let mut query = QueryBuilder::<Sqlite>::new("DELETE FROM outbound_traffics WHERE tag NOT IN (");
    let mut separated = query.separated(", ");
    for tag in tags {
        separated.push_bind(tag);
    }
    query.push(")");
    query.build().execute(db).await?;
    Ok(())
}
