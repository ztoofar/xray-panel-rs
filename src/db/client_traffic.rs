use std::collections::HashMap;

use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::traffic::counter_delta;

/// One attachment's counters in the latest poll. A direction is `None` when
/// Xray did not return that stat this round, which must not be confused with
/// a real zero.
#[derive(Debug, Clone, Copy)]
pub struct AttachmentSample {
    pub inbound_id: i64,
    pub up: Option<i64>,
    pub down: Option<i64>,
}

/// All attachment samples for one client.
#[derive(Debug, Clone)]
pub struct ClientSamples {
    pub client_id: i64,
    pub samples: Vec<AttachmentSample>,
}

/// One client metered under its bare email instead of per-inbound stats.
///
/// The caller has already compared the raw counter with the stored aggregate
/// baseline (configs written outside the panel use this fallback), so the tick
/// transaction can apply it together with the attachment plans.
#[derive(Debug, Clone, Copy)]
pub struct LegacySample {
    pub client_id: i64,
    pub delta_up: i64,
    pub delta_down: i64,
    pub last_up: i64,
    pub last_down: i64,
    pub last_online: i64,
}

/// One month bucket for the client-details history selector.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MonthlyTraffic {
    pub month: String,
    pub up: i64,
    pub down: i64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Baseline {
    last_up: i64,
    last_down: i64,
}

/// Apply one poll for every client in a single SQLite transaction.
///
/// Per attachment the stored baseline is read, the delta computed with
/// [`counter_delta`], the baseline advanced, and the summed deltas added to
/// `clients.up/down`. Because both halves commit together, a crash can never
/// add traffic without recording the matching baseline (which would bill the
/// same bytes twice on the next tick). The same transaction adds the client's
/// delta to its `YYYY-MM` bucket, so monthly history cannot drift from the
/// cumulative total when a later write fails.
///
/// Returns the deltas actually applied per client; clients whose counters did
/// not move are absent.
pub async fn apply_tick(
    db: &SqlitePool,
    clients: &[ClientSamples],
    legacy: &[LegacySample],
    ts: i64,
) -> Result<HashMap<i64, (i64, i64)>, sqlx::Error> {
    let mut applied = HashMap::new();
    if clients.is_empty() && legacy.is_empty() {
        return Ok(applied);
    }

    let month = crate::traffic::month_key(ts);
    let mut tx = db.begin().await?;
    let rows: Vec<(i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT client_id, inbound_id, last_up, last_down FROM client_inbound_traffic",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut baselines = HashMap::with_capacity(rows.len());
    for (client_id, inbound_id, last_up, last_down) in rows {
        baselines.insert((client_id, inbound_id), Baseline { last_up, last_down });
    }

    for plan in clients {
        let mut total_up: i64 = 0;
        let mut total_down: i64 = 0;

        for sample in &plan.samples {
            let key = (plan.client_id, sample.inbound_id);
            let base = baselines.get(&key).copied().unwrap_or_default();
            let mut next_up = base.last_up.max(0);
            let mut next_down = base.last_down.max(0);
            let mut changed = false;

            if let Some((delta, next)) = counter_delta(sample.up, base.last_up) {
                total_up = total_up.saturating_add(delta);
                if next != next_up {
                    next_up = next;
                    changed = true;
                }
            }
            if let Some((delta, next)) = counter_delta(sample.down, base.last_down) {
                total_down = total_down.saturating_add(delta);
                if next != next_down {
                    next_down = next;
                    changed = true;
                }
            }

            if changed {
                upsert_baseline(
                    &mut tx,
                    plan.client_id,
                    sample.inbound_id,
                    next_up,
                    next_down,
                    ts,
                )
                .await?;
            }
        }

        if total_up > 0 || total_down > 0 {
            sqlx::query(
                "UPDATE clients SET up = up + ?, down = down + ?, last_online = ?,
                 updated_at = ? WHERE id = ?",
            )
            .bind(total_up)
            .bind(total_down)
            .bind(ts)
            .bind(ts)
            .bind(plan.client_id)
            .execute(&mut *tx)
            .await?;
            upsert_monthly(&mut tx, plan.client_id, &month, total_up, total_down, ts).await?;
            applied.insert(plan.client_id, (total_up, total_down));
        }
    }

    for sample in legacy {
        // A counter reset can move the baseline without adding bytes; that
        // still has to be stored or the next tick would re-bill the counter.
        sqlx::query(
            "UPDATE clients SET up = up + ?, down = down + ?, last_up = ?,
             last_down = ?, last_online = ?, updated_at = ? WHERE id = ?",
        )
        .bind(sample.delta_up)
        .bind(sample.delta_down)
        .bind(sample.last_up)
        .bind(sample.last_down)
        .bind(sample.last_online)
        .bind(ts)
        .bind(sample.client_id)
        .execute(&mut *tx)
        .await?;
        if sample.delta_up > 0 || sample.delta_down > 0 {
            upsert_monthly(
                &mut tx,
                sample.client_id,
                &month,
                sample.delta_up,
                sample.delta_down,
                ts,
            )
            .await?;
            applied.insert(sample.client_id, (sample.delta_up, sample.delta_down));
        }
    }

    tx.commit().await?;
    Ok(applied)
}

async fn upsert_monthly(
    tx: &mut Transaction<'_, Sqlite>,
    client_id: i64,
    month: &str,
    up: i64,
    down: i64,
    ts: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO client_traffic_monthly (client_id, month, up, down, updated_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(client_id, month) DO UPDATE SET
           up = client_traffic_monthly.up + excluded.up,
           down = client_traffic_monthly.down + excluded.down,
           updated_at = excluded.updated_at",
    )
    .bind(client_id)
    .bind(month)
    .bind(up)
    .bind(down)
    .bind(ts)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Month buckets for one client, newest first. The cap is well beyond the
/// panel's useful history and keeps a corrupt/imported row set from producing
/// an unbounded response.
pub async fn monthly_for_client(
    db: &SqlitePool,
    client_id: i64,
) -> Result<Vec<MonthlyTraffic>, sqlx::Error> {
    sqlx::query_as(
        "SELECT month, up, down FROM client_traffic_monthly
         WHERE client_id = ? ORDER BY month DESC LIMIT 120",
    )
    .bind(client_id)
    .fetch_all(db)
    .await
}

/// Current-month `(up, down)` per client id for the client list endpoints.
pub async fn current_month_map(
    db: &SqlitePool,
    month: &str,
) -> Result<HashMap<i64, (i64, i64)>, sqlx::Error> {
    let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT client_id, up, down FROM client_traffic_monthly WHERE month = ?",
    )
    .bind(month)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(client_id, up, down)| (client_id, (up, down)))
        .collect())
}

/// Single-month `(up, down)` for one client, returning `(0, 0)` when absent.
pub async fn month_for_client(
    db: &SqlitePool,
    client_id: i64,
    month: &str,
) -> Result<(i64, i64), sqlx::Error> {
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT up, down FROM client_traffic_monthly WHERE client_id = ? AND month = ?",
    )
    .bind(client_id)
    .bind(month)
    .fetch_optional(db)
    .await?;
    Ok(row.unwrap_or((0, 0)))
}

async fn upsert_baseline(
    tx: &mut Transaction<'_, Sqlite>,
    client_id: i64,
    inbound_id: i64,
    last_up: i64,
    last_down: i64,
    ts: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO client_inbound_traffic
           (client_id, inbound_id, last_up, last_down, updated_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(client_id, inbound_id) DO UPDATE SET
           last_up = excluded.last_up,
           last_down = excluded.last_down,
           updated_at = excluded.updated_at",
    )
    .bind(client_id)
    .bind(inbound_id)
    .bind(last_up)
    .bind(last_down)
    .bind(ts)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Drop every stored counter baseline after Xray changed generation. Only
/// `last_*` values are touched; the accumulated `up/down` totals stay intact.
pub async fn reset_all_baselines(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    for statement in [
        "UPDATE clients SET last_up = 0, last_down = 0",
        "UPDATE inbounds SET last_up = 0, last_down = 0",
        "UPDATE outbound_traffics SET last_up = 0, last_down = 0",
        "UPDATE client_inbound_traffic SET last_up = 0, last_down = 0, needs_reconcile = 0",
    ] {
        sqlx::query(statement).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::str::FromStr;

    async fn setup() -> SqlitePool {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .expect("sqlite options")
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .expect("open in-memory sqlite");
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .expect("run migrations");
        sqlx::query(
            "INSERT INTO inbounds (id, port, protocol, tag, created_at, updated_at)
             VALUES (1, 443, 'vless', 'in-a', 1, 1), (2, 8443, 'vless', 'in-b', 1, 1)",
        )
        .execute(&pool)
        .await
        .expect("seed inbounds");
        sqlx::query(
            "INSERT INTO clients (id, inbound_id, email, created_at, updated_at)
             VALUES (1, 1, 'alice', 1, 1)",
        )
        .execute(&pool)
        .await
        .expect("seed client");
        sqlx::query("INSERT INTO client_inbounds (client_id, inbound_id) VALUES (1, 1), (1, 2)")
            .execute(&pool)
            .await
            .expect("seed associations");
        pool
    }

    fn plan(samples: &[(i64, Option<i64>, Option<i64>)]) -> Vec<ClientSamples> {
        vec![ClientSamples {
            client_id: 1,
            samples: samples
                .iter()
                .map(|(inbound_id, up, down)| AttachmentSample {
                    inbound_id: *inbound_id,
                    up: *up,
                    down: *down,
                })
                .collect(),
        }]
    }

    async fn totals(pool: &SqlitePool) -> (i64, i64) {
        sqlx::query_as("SELECT up, down FROM clients WHERE id = 1")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn baselines(pool: &SqlitePool) -> Vec<(i64, i64, i64, i64)> {
        sqlx::query_as(
            "SELECT inbound_id, last_up, last_down, needs_reconcile
             FROM client_inbound_traffic WHERE client_id = 1 ORDER BY inbound_id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    async fn monthly(pool: &SqlitePool) -> Vec<(String, i64, i64)> {
        sqlx::query_as(
            "SELECT month, up, down FROM client_traffic_monthly
             WHERE client_id = 1 ORDER BY month DESC",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn accumulates_each_attachment_independently() {
        let pool = setup().await;
        let applied = apply_tick(
            &pool,
            &plan(&[(1, Some(100), Some(200)), (2, Some(50), Some(10))]),
            &[],
            1_000,
        )
        .await
        .unwrap();
        assert_eq!(applied.get(&1), Some(&(150, 210)));
        assert_eq!(totals(&pool).await, (150, 210));

        // One attachment resets while the other keeps growing: only the fresh
        // value of the reset attachment is billed.
        let applied = apply_tick(
            &pool,
            &plan(&[(1, Some(0), Some(0)), (2, Some(70), Some(40))]),
            &[],
            1_005,
        )
        .await
        .unwrap();
        assert_eq!(applied.get(&1), Some(&(20, 30)));
        assert_eq!(totals(&pool).await, (170, 240));
        assert_eq!(baselines(&pool).await, vec![(1, 0, 0, 0), (2, 70, 40, 0)]);
    }

    #[tokio::test]
    async fn missing_direction_preserves_its_baseline() {
        let pool = setup().await;
        apply_tick(&pool, &plan(&[(1, Some(100), Some(200))]), &[], 1_000)
            .await
            .unwrap();

        // Xray omitted the uplink stat: the download delta is still billed and
        // the uplink baseline must stay at 100 instead of falling to zero.
        let applied = apply_tick(&pool, &plan(&[(1, None, Some(260))]), &[], 1_005)
            .await
            .unwrap();
        assert_eq!(applied.get(&1), Some(&(0, 60)));
        assert_eq!(baselines(&pool).await, vec![(1, 100, 260, 0)]);

        // Mirror case: the downlink stat is missing, so last_down must stay
        // at 260 while the uplink delta is billed normally.
        let applied = apply_tick(&pool, &plan(&[(1, Some(140), None)]), &[], 1_010)
            .await
            .unwrap();
        assert_eq!(applied.get(&1), Some(&(40, 0)));
        assert_eq!(baselines(&pool).await, vec![(1, 140, 260, 0)]);
    }

    #[tokio::test]
    async fn a_failed_attachment_write_rolls_back_the_whole_tick() {
        let pool = setup().await;
        // Inbound 999 does not exist; with foreign keys on, upserting its
        // baseline fails after the valid attachment was already written.
        let applied = apply_tick(
            &pool,
            &plan(&[(1, Some(100), Some(100)), (999, Some(5), Some(5))]),
            &[],
            1_000,
        )
        .await;
        assert!(applied.is_err(), "foreign-key violation must fail the tick");
        // Nothing from the failed transaction may survive: no total, no
        // baseline for the attachment that was written before the failure.
        assert_eq!(totals(&pool).await, (0, 0));
        assert!(baselines(&pool).await.is_empty());
    }

    #[tokio::test]
    async fn reset_all_baselines_keeps_accumulated_totals() {
        let pool = setup().await;
        apply_tick(&pool, &plan(&[(1, Some(100), Some(100))]), &[], 1_000)
            .await
            .unwrap();

        reset_all_baselines(&pool).await.unwrap();

        assert_eq!(totals(&pool).await, (100, 100));
        assert_eq!(baselines(&pool).await, vec![(1, 0, 0, 0)]);
        let (last_up, last_down): (i64, i64) =
            sqlx::query_as("SELECT last_up, last_down FROM clients WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((last_up, last_down), (0, 0));
    }

    // 3x-ui's reset model: zero the accumulated total, keep the counter
    // baselines. Billing the whole Xray counter again after a reset (the old
    // behaviour) is the double-count this test locks out.
    #[tokio::test]
    async fn resetting_totals_keeps_baselines_and_bills_only_new_bytes() {
        let pool = setup().await;
        apply_tick(&pool, &plan(&[(1, Some(500), Some(600))]), &[], 1_000)
            .await
            .unwrap();

        crate::db::clients::reset_traffic(&pool, 1).await.unwrap();

        assert_eq!(totals(&pool).await, (0, 0));
        assert_eq!(baselines(&pool).await, vec![(1, 500, 600, 0)]);
        let last_reset: i64 =
            sqlx::query_scalar("SELECT last_reset_time FROM clients WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(last_reset > 0);

        let applied = apply_tick(&pool, &plan(&[(1, Some(560), Some(650))]), &[], 1_005)
            .await
            .unwrap();
        assert_eq!(applied.get(&1), Some(&(60, 50)));
        assert_eq!(totals(&pool).await, (60, 50));
    }

    #[tokio::test]
    async fn monthly_buckets_accumulate_per_month_and_survive_resets() {
        let pool = setup().await;
        // 2026-11-30 23:59:59 and 2026-12-01 00:00:00 UTC+8.
        let november = 1_796_054_399;
        let december = 1_796_054_400;
        apply_tick(&pool, &plan(&[(1, Some(100), Some(200))]), &[], november)
            .await
            .unwrap();
        apply_tick(&pool, &plan(&[(1, Some(150), Some(260))]), &[], november)
            .await
            .unwrap();
        apply_tick(&pool, &plan(&[(1, Some(200), Some(300))]), &[], december)
            .await
            .unwrap();

        assert_eq!(
            monthly(&pool).await,
            vec![
                ("2026-12".to_string(), 50, 40),
                ("2026-11".to_string(), 150, 260),
            ]
        );

        // Quota resets clear the cumulative counters, not the month history.
        crate::db::clients::reset_traffic(&pool, 1).await.unwrap();
        assert_eq!(totals(&pool).await, (0, 0));
        assert_eq!(
            monthly(&pool).await,
            vec![
                ("2026-12".to_string(), 50, 40),
                ("2026-11".to_string(), 150, 260),
            ]
        );
    }

    #[tokio::test]
    async fn legacy_deltas_are_billed_and_bucketed_atomically() {
        let pool = setup().await;
        let legacy = [LegacySample {
            client_id: 1,
            delta_up: 7,
            delta_down: 9,
            last_up: 7,
            last_down: 9,
            last_online: 1_000,
        }];
        let applied = apply_tick(&pool, &[], &legacy, 1_000).await.unwrap();
        assert_eq!(applied.get(&1), Some(&(7, 9)));
        assert_eq!(totals(&pool).await, (7, 9));
        assert_eq!(monthly(&pool).await, vec![("1970-01".to_string(), 7, 9)]);

        // A failing attachment plan must roll the legacy half back too; the
        // caller can then retry the same sample without double-billing.
        let bad_plan = plan(&[(999, Some(5), Some(5))]);
        let legacy = [LegacySample {
            client_id: 1,
            delta_up: 3,
            delta_down: 4,
            last_up: 10,
            last_down: 13,
            last_online: 1_005,
        }];
        assert!(apply_tick(&pool, &bad_plan, &legacy, 1_005).await.is_err());
        assert_eq!(totals(&pool).await, (7, 9));
        assert_eq!(monthly(&pool).await, vec![("1970-01".to_string(), 7, 9)]);
    }

    #[tokio::test]
    async fn current_month_queries_and_single_direction_depleted_cleanup() {
        let pool = setup().await;
        // Add a second client whose up+down >= total (60+60 >= 100) but neither direction reaches 100.
        sqlx::query(
            "INSERT INTO clients (id, inbound_id, email, total, up, down, created_at, updated_at)
             VALUES (2, 1, 'bob', 100, 60, 60, 1, 1),
                    (3, 1, 'carol', 100, 100, 10, 1, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();

        let december = 1_796_054_400; // 2026-12-01 00:00:00 UTC+8
        apply_tick(&pool, &plan(&[(1, Some(120), Some(340))]), &[], december)
            .await
            .unwrap();

        let map = current_month_map(&pool, "2026-12").await.unwrap();
        assert_eq!(map.get(&1), Some(&(120, 340)));
        assert_eq!(month_for_client(&pool, 1, "2026-12").await.unwrap(), (120, 340));
        assert_eq!(month_for_client(&pool, 1, "2026-11").await.unwrap(), (0, 0));

        // Only carol (up >= total) should be deleted; bob (60 + 60 >= 100, max = 60 < 100) stays.
        let deleted = crate::db::clients::delete_depleted(&pool).await.unwrap();
        assert_eq!(deleted, 1);
        assert!(crate::db::clients::get(&pool, 2).await.unwrap().is_some());
        assert!(crate::db::clients::get(&pool, 3).await.unwrap().is_none());
    }
}
