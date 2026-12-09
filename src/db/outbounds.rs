use std::collections::{HashMap, HashSet};

use sqlx::{QueryBuilder, Sqlite, SqlitePool};

use super::models::{now, OutboundTraffic};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OutboundMonthlyTraffic {
    pub month: String,
    pub up: i64,
    pub down: i64,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OutboundTagMonthTraffic {
    pub tag: String,
    pub up: i64,
    pub down: i64,
}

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
    ts: i64,
) -> Result<(), sqlx::Error> {
    let month = crate::traffic::month_key(ts);
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO outbound_traffics (tag, up, down, last_up, last_down, reset_month, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(tag) DO UPDATE SET
           up = up + excluded.up,
           down = down + excluded.down,
           last_up = excluded.last_up,
           last_down = excluded.last_down,
           reset_month = CASE
             WHEN outbound_traffics.reset_month = '' THEN excluded.reset_month
             ELSE outbound_traffics.reset_month
           END,
           updated_at = excluded.updated_at",
    )
    .bind(tag)
    .bind(up_delta)
    .bind(down_delta)
    .bind(last_up)
    .bind(last_down)
    .bind(&month)
    .bind(ts)
    .execute(&mut *tx)
    .await?;

    if up_delta > 0 || down_delta > 0 {
        sqlx::query(
            "INSERT INTO outbound_traffic_monthly (tag, month, up, down, updated_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(tag, month) DO UPDATE SET
               up = outbound_traffic_monthly.up + excluded.up,
               down = outbound_traffic_monthly.down + excluded.down,
               updated_at = excluded.updated_at",
        )
        .bind(tag)
        .bind(&month)
        .bind(up_delta)
        .bind(down_delta)
        .bind(ts)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn seed_monthly_if_missing(
    db: &SqlitePool,
    tag: &str,
    month: &str,
    up: i64,
    down: i64,
    ts: i64,
) -> Result<(), sqlx::Error> {
    if up <= 0 && down <= 0 {
        return Ok(());
    }
    sqlx::query(
        "INSERT OR IGNORE INTO outbound_traffic_monthly (tag, month, up, down, updated_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(tag)
    .bind(month)
    .bind(up)
    .bind(down)
    .bind(ts)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn list_months(db: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT month FROM outbound_traffic_monthly ORDER BY month DESC LIMIT 120",
    )
    .fetch_all(db)
    .await
}

pub async fn list_traffic_for_month(
    db: &SqlitePool,
    month: &str,
) -> Result<HashMap<String, (i64, i64)>, sqlx::Error> {
    let rows = sqlx::query_as::<_, OutboundTagMonthTraffic>(
        "SELECT tag, up, down FROM outbound_traffic_monthly WHERE month = ?",
    )
    .bind(month)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.tag, (row.up, row.down)))
        .collect())
}

pub async fn monthly_for_tag(
    db: &SqlitePool,
    tag: &str,
) -> Result<Vec<OutboundMonthlyTraffic>, sqlx::Error> {
    sqlx::query_as::<_, OutboundMonthlyTraffic>(
        "SELECT month, up, down FROM outbound_traffic_monthly
         WHERE tag = ? ORDER BY month DESC LIMIT 120",
    )
    .bind(tag)
    .fetch_all(db)
    .await
}

pub async fn set_total(
    db: &SqlitePool,
    tag: &str,
    total: i64,
    current_month: &str,
) -> Result<(), sqlx::Error> {
    let total = total.max(0);
    sqlx::query(
        "INSERT INTO outbound_traffics (tag, total, reset_month, updated_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT(tag) DO UPDATE SET
           total = excluded.total,
           reset_month = CASE
             WHEN outbound_traffics.reset_month = '' THEN excluded.reset_month
             ELSE outbound_traffics.reset_month
           END,
           updated_at = excluded.updated_at",
    )
    .bind(tag)
    .bind(total)
    .bind(current_month)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_enable(
    db: &SqlitePool,
    tag: &str,
    enabled: bool,
    quota_disabled: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO outbound_traffics (tag, enabled, quota_disabled, updated_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT(tag) DO UPDATE SET
           enabled = excluded.enabled,
           quota_disabled = excluded.quota_disabled,
           updated_at = excluded.updated_at",
    )
    .bind(tag)
    .bind(enabled)
    .bind(quota_disabled)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_reset_month(db: &SqlitePool, tag: &str, month: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE outbound_traffics SET reset_month = ?, updated_at = ? WHERE tag = ?")
        .bind(month)
        .bind(now())
        .bind(tag)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn reset_monthly_traffic(
    db: &SqlitePool,
    tag: &str,
    month: &str,
    re_enable: bool,
) -> Result<(), sqlx::Error> {
    if re_enable {
        sqlx::query(
            "UPDATE outbound_traffics
             SET up = 0, down = 0, reset_month = ?, enabled = 1, quota_disabled = 0, updated_at = ?
             WHERE tag = ?",
        )
        .bind(month)
        .bind(now())
        .bind(tag)
        .execute(db)
        .await?;
    } else {
        sqlx::query(
            "UPDATE outbound_traffics
             SET up = 0, down = 0, reset_month = ?, updated_at = ?
             WHERE tag = ?",
        )
        .bind(month)
        .bind(now())
        .bind(tag)
        .execute(db)
        .await?;
    }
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
    sqlx::query("DELETE FROM outbound_traffic_monthly WHERE tag = ?")
        .bind(new_tag)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE outbound_traffic_monthly SET tag = ?, updated_at = ? WHERE tag = ?")
        .bind(new_tag)
        .bind(now())
        .bind(old_tag)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

// Like client/inbound resets: only the current month's counter is cleared,
// the Xray counter baseline and past month buckets stay intact.
pub async fn reset_traffic(db: &SqlitePool, tag: &str) -> Result<(), sqlx::Error> {
    let ts = now();
    let current_month = crate::traffic::month_key(ts);
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE outbound_traffics SET up = 0, down = 0, updated_at = ? WHERE tag = ?")
        .bind(ts)
        .bind(tag)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE outbound_traffic_monthly SET up = 0, down = 0, updated_at = ?
         WHERE tag = ? AND month = ?",
    )
    .bind(ts)
    .bind(tag)
    .bind(&current_month)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn reset_all(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let ts = now();
    let current_month = crate::traffic::month_key(ts);
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE outbound_traffics SET up = 0, down = 0, updated_at = ?")
        .bind(ts)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE outbound_traffic_monthly SET up = 0, down = 0, updated_at = ? WHERE month = ?",
    )
    .bind(ts)
    .bind(&current_month)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn retain_tags(db: &SqlitePool, tags: &[String]) -> Result<(), sqlx::Error> {
    if tags.is_empty() {
        sqlx::query("DELETE FROM outbound_traffics")
            .execute(db)
            .await?;
        sqlx::query("DELETE FROM outbound_traffic_monthly")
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

    let mut monthly =
        QueryBuilder::<Sqlite>::new("DELETE FROM outbound_traffic_monthly WHERE tag NOT IN (");
    let mut sep = monthly.separated(", ");
    for tag in tags {
        sep.push_bind(tag);
    }
    monthly.push(")");
    monthly.build().execute(db).await?;
    Ok(())
}
