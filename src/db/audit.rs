use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, QueryBuilder, Sqlite};

use crate::db::Db;

#[derive(Debug, Clone)]
pub struct AuditHitBatchRow {
    pub day: String,
    pub email: String,
    pub host: String,
    pub root_domain: String,
    pub is_ip: bool,
    pub hits: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditTotals {
    pub total_hits: i64,
    pub unique_domains: i64,
    pub active_clients: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AuditDomainStat {
    pub domain: String,
    pub is_ip: bool,
    pub hits: i64,
    pub client_count: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AuditClientStat {
    pub email: String,
    pub hits: i64,
    pub unique_domains: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AuditDomainClientStat {
    pub email: String,
    pub hits: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Default)]
pub struct AuditFilter {
    pub from_day: Option<String>,
    pub to_day: Option<String>,
    pub email: Option<String>,
    pub query: Option<String>,
    pub include_ip: bool,
    pub group_by_root: bool,
}

/// Batch upsert aggregated hits inside a single transaction.
pub async fn upsert_batch(db: &Db, rows: &[AuditHitBatchRow]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    for row in rows {
        if row.hits <= 0 {
            continue;
        }
        sqlx::query(
            "INSERT INTO audit_domain_daily (day, email, host, root_domain, is_ip, hits, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(day, email, host) DO UPDATE SET
               hits = hits + excluded.hits,
               last_seen = MAX(last_seen, excluded.last_seen),
               root_domain = excluded.root_domain,
               is_ip = excluded.is_ip",
        )
        .bind(&row.day)
        .bind(&row.email)
        .bind(&row.host)
        .bind(&row.root_domain)
        .bind(if row.is_ip { 1_i64 } else { 0_i64 })
        .bind(row.hits)
        .bind(row.last_seen)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Delete records strictly older than `cutoff_day` (`YYYY-MM-DD`).
pub async fn prune_before(db: &Db, cutoff_day: &str) -> Result<u64> {
    let res = sqlx::query("DELETE FROM audit_domain_daily WHERE day < ?1")
        .bind(cutoff_day)
        .execute(db)
        .await?;
    Ok(res.rows_affected())
}

/// Clear audit records (optionally scoped to a single client email).
pub async fn clear(db: &Db, email: Option<&str>) -> Result<u64> {
    let res = if let Some(email) = email.map(str::trim).filter(|v| !v.is_empty()) {
        sqlx::query("DELETE FROM audit_domain_daily WHERE email = ?1")
            .bind(email)
            .execute(db)
            .await?
    } else {
        sqlx::query("DELETE FROM audit_domain_daily")
            .execute(db)
            .await?
    };
    Ok(res.rows_affected())
}

fn domain_expr(group_by_root: bool) -> &'static str {
    if group_by_root {
        "CASE WHEN is_ip = 1 OR root_domain = '' THEN host ELSE root_domain END"
    } else {
        "host"
    }
}

fn push_common_where<'a>(qb: &mut QueryBuilder<'a, Sqlite>, filter: &'a AuditFilter) {
    qb.push(" WHERE 1=1");
    if let Some(ref from) = filter.from_day {
        qb.push(" AND day >= ").push_bind(from.as_str());
    }
    if let Some(ref to) = filter.to_day {
        qb.push(" AND day <= ").push_bind(to.as_str());
    }
    if let Some(ref email) = filter.email {
        qb.push(" AND email = ").push_bind(email.as_str());
    }
    if !filter.include_ip {
        qb.push(" AND is_ip = 0");
    }
    if let Some(ref q) = filter.query {
        let pattern = format!("%{}%", q.to_lowercase());
        if filter.group_by_root {
            qb.push(" AND (host LIKE ")
                .push_bind(pattern.clone())
                .push(" OR root_domain LIKE ")
                .push_bind(pattern)
                .push(")");
        } else {
            qb.push(" AND host LIKE ").push_bind(pattern);
        }
    }
}

pub async fn totals(db: &Db, filter: &AuditFilter) -> Result<AuditTotals> {
    let expr = domain_expr(filter.group_by_root);
    let mut qb: QueryBuilder<'_, Sqlite> = QueryBuilder::new(format!(
        "SELECT
            COALESCE(SUM(hits), 0) AS total_hits,
            COUNT(DISTINCT {expr}) AS unique_domains,
            COUNT(DISTINCT email) AS active_clients
         FROM audit_domain_daily"
    ));
    push_common_where(&mut qb, filter);
    let row: (i64, i64, i64) = qb.build_query_as().fetch_one(db).await?;
    Ok(AuditTotals {
        total_hits: row.0,
        unique_domains: row.1,
        active_clients: row.2,
    })
}

pub async fn top_domains(
    db: &Db,
    filter: &AuditFilter,
    offset: i64,
    limit: i64,
) -> Result<(i64, Vec<AuditDomainStat>)> {
    let expr = domain_expr(filter.group_by_root);

    let mut count_qb: QueryBuilder<'_, Sqlite> = QueryBuilder::new(format!(
        "SELECT COUNT(DISTINCT {expr}) FROM audit_domain_daily"
    ));
    push_common_where(&mut count_qb, filter);
    let total: i64 = count_qb.build_query_scalar().fetch_one(db).await?;

    let mut qb: QueryBuilder<'_, Sqlite> = QueryBuilder::new(format!(
        "SELECT
            {expr} AS domain,
            MAX(is_ip) AS is_ip,
            SUM(hits) AS hits,
            COUNT(DISTINCT email) AS client_count,
            MAX(last_seen) AS last_seen
         FROM audit_domain_daily"
    ));
    push_common_where(&mut qb, filter);
    qb.push(format!(
        " GROUP BY {expr} ORDER BY hits DESC, last_seen DESC LIMIT "
    ))
    .push_bind(limit)
    .push(" OFFSET ")
    .push_bind(offset);

    let items: Vec<AuditDomainStat> = qb.build_query_as().fetch_all(db).await?;
    Ok((total, items))
}

pub async fn top_clients(
    db: &Db,
    filter: &AuditFilter,
    limit: i64,
) -> Result<Vec<AuditClientStat>> {
    let expr = domain_expr(filter.group_by_root);
    let mut qb: QueryBuilder<'_, Sqlite> = QueryBuilder::new(format!(
        "SELECT
            email,
            SUM(hits) AS hits,
            COUNT(DISTINCT {expr}) AS unique_domains,
            MAX(last_seen) AS last_seen
         FROM audit_domain_daily"
    ));
    push_common_where(&mut qb, filter);
    qb.push(" GROUP BY email ORDER BY hits DESC, last_seen DESC LIMIT ")
        .push_bind(limit);

    let items: Vec<AuditClientStat> = qb.build_query_as().fetch_all(db).await?;
    Ok(items)
}

pub async fn domain_clients(
    db: &Db,
    domain: &str,
    filter: &AuditFilter,
    offset: i64,
    limit: i64,
) -> Result<(i64, Vec<AuditDomainClientStat>)> {
    let expr = domain_expr(filter.group_by_root);

    let mut count_qb: QueryBuilder<'_, Sqlite> = QueryBuilder::new(
        "SELECT COUNT(DISTINCT email) FROM audit_domain_daily",
    );
    push_common_where(&mut count_qb, filter);
    count_qb
        .push(format!(" AND {expr} = "))
        .push_bind(domain);
    let total: i64 = count_qb.build_query_scalar().fetch_one(db).await?;

    let mut qb: QueryBuilder<'_, Sqlite> = QueryBuilder::new(
        "SELECT
            email,
            SUM(hits) AS hits,
            MAX(last_seen) AS last_seen
         FROM audit_domain_daily",
    );
    push_common_where(&mut qb, filter);
    qb.push(format!(" AND {expr} = "))
        .push_bind(domain)
        .push(" GROUP BY email ORDER BY hits DESC, last_seen DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);

    let items: Vec<AuditDomainClientStat> = qb.build_query_as().fetch_all(db).await?;
    Ok((total, items))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_db() -> Db {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("open in-memory sqlite");
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .expect("run migrations");
        pool
    }

    #[tokio::test]
    async fn upsert_query_and_prune_work() {
        let pool = test_db().await;
        upsert_batch(
            &pool,
            &[
                AuditHitBatchRow {
                    day: "2026-12-19".into(),
                    email: "alice".into(),
                    host: "api.github.com".into(),
                    root_domain: "github.com".into(),
                    is_ip: false,
                    hits: 3,
                    last_seen: 1000,
                },
                AuditHitBatchRow {
                    day: "2026-12-20".into(),
                    email: "alice".into(),
                    host: "www.github.com".into(),
                    root_domain: "github.com".into(),
                    is_ip: false,
                    hits: 2,
                    last_seen: 2000,
                },
                AuditHitBatchRow {
                    day: "2026-12-20".into(),
                    email: "bob".into(),
                    host: "1.1.1.1".into(),
                    root_domain: String::new(),
                    is_ip: true,
                    hits: 5,
                    last_seen: 2100,
                },
            ],
        )
        .await
        .unwrap();

        // Accumulate into existing (day, email, host)
        upsert_batch(
            &pool,
            &[AuditHitBatchRow {
                day: "2026-12-20".into(),
                email: "alice".into(),
                host: "www.github.com".into(),
                root_domain: "github.com".into(),
                is_ip: false,
                hits: 4,
                last_seen: 2500,
            }],
        )
        .await
        .unwrap();

        let filter_root = AuditFilter {
            include_ip: false,
            group_by_root: true,
            ..Default::default()
        };
        let t = totals(&pool, &filter_root).await.unwrap();
        assert_eq!(t.total_hits, 9);
        assert_eq!(t.unique_domains, 1);
        assert_eq!(t.active_clients, 1);

        let (total, domains) = top_domains(&pool, &filter_root, 0, 10).await.unwrap();
        assert_eq!(total, 1);
        assert_eq!(domains[0].domain, "github.com");
        assert_eq!(domains[0].hits, 9);
        assert_eq!(domains[0].last_seen, 2500);

        let filter_host = AuditFilter {
            include_ip: true,
            group_by_root: false,
            ..Default::default()
        };
        let (total_all, _) = top_domains(&pool, &filter_host, 0, 10).await.unwrap();
        assert_eq!(total_all, 3);

        let deleted = prune_before(&pool, "2026-12-20").await.unwrap();
        assert_eq!(deleted, 1);
    }
}
