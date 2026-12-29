use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use tokio::sync::{Mutex, Notify};

use super::{
    display::{client_samples, direction_deltas},
    ENFORCE_INTERVAL, HEARTBEAT_INTERVAL, MAX_HISTORY,
};
use crate::{
    db::{
        self,
        client_traffic::{ClientSamples, LegacySample},
        models::{Client, Inbound},
    },
    memtrace, notify, service,
    state::{AppState, TrafficPoint},
    traffic::counter_delta,
};
/// One poll's raw counters handed to the serialized billing writer. Values
/// are raw (not deltas): the writer compares them against the stored DB
/// baselines itself, so a newer sample subsumes any still-pending older one —
/// bytes are neither dropped nor billed twice by coalescing.
pub(super) struct BillingSample {
    pub(super) epoch: u64,
    pub(super) now: i64,
    pub(super) online_ip_counts: HashMap<String, i64>,
    pub(super) user_stats: HashMap<String, (Option<i64>, Option<i64>)>,
    pub(super) inbound_up: HashMap<String, i64>,
    pub(super) inbound_down: HashMap<String, i64>,
    pub(super) outbound_up: HashMap<String, i64>,
    pub(super) outbound_down: HashMap<String, i64>,
    pub(super) moved_emails: HashSet<String>,
    pub(super) online_emails: HashSet<String>,
    /// Some counter moved since the previous sample. When false and the
    /// enforcement cadence is not due, the writer can record history and
    /// skip the transactional billing path entirely.
    pub(super) counters_changed: bool,
    /// Settings value cached by the tick loop; the writer no longer decodes
    /// `x3ui_settings` for every sample.
    pub(super) restart_on_client_disable: bool,
}

/// Single-slot coalescing queue between the display tick and the billing
/// writer (3x-ui's serialized traffic writer, Rust form). The slot holds at
/// most one sample, so a writer that falls behind costs bounded memory and
/// the newest counters always win.
#[derive(Clone)]
pub(super) struct BillingSink {
    pending: Arc<Mutex<Option<BillingSample>>>,
    notify: Arc<Notify>,
}

impl BillingSink {
    pub(super) fn new() -> Self {
        Self {
            pending: Arc::new(Mutex::new(None)),
            notify: Arc::new(Notify::new()),
        }
    }

    pub(super) async fn push(&self, mut sample: BillingSample) {
        let mut pending = self.pending.lock().await;
        if let Some(previous) = pending.as_ref() {
            // The newer raw counters subsume the older sample, but its "some
            // counter moved" flag must survive: the writer never applied that
            // movement, and the newer sample only describes what changed after
            // it. Without this OR an idle sample could replace a dirty one and
            // the writer would skip the bytes the dirty sample carried.
            sample.counters_changed |= previous.counters_changed;
        }
        *pending = Some(sample);
        drop(pending);
        self.notify.notify_one();
    }

    pub(super) async fn next(&self) -> BillingSample {
        loop {
            // Arm the notification before checking the slot: a push racing
            // between the check and the wait leaves a permit behind, so the
            // writer cannot sleep on a sample it has already been given.
            let notified = self.notify.notified();
            if let Some(sample) = self.pending.lock().await.take() {
                return sample;
            }
            notified.await;
        }
    }
}

pub(super) async fn run_billing_writer(state: AppState, sink: BillingSink) {
    // Enforcement is time-based (quota, expiry, scheduled resets) and must
    // keep working while no traffic moves, but it does not need the poll
    // cadence: once per ENFORCE_INTERVAL is enough. A counter change always
    // forces a pass so quota decisions stay tied to the bytes that just
    // arrived.
    // Monotonic clock: a wall-clock jump must not stall the enforcement pass.
    let mut last_enforce_at: Option<Instant> = None;
    // A failed write must not wait for new traffic: the next sample is forced
    // through the billing path so the cumulative counters span the gap.
    let mut retry_billing = false;
    // Heartbeat throttle for idle-online clients. Kept on the writer because
    // the successful sample path persists through apply_billing.
    let mut heartbeat_at: Option<Instant> = None;
    loop {
        let sample = sink.next().await;
        let traffic_dirty = sample.counters_changed || retry_billing;
        let enforce = traffic_dirty
            || last_enforce_at
                .map(|at| at.elapsed() >= ENFORCE_INTERVAL)
                .unwrap_or(true);
        let mem_before = memtrace::rss_kb();
        match apply_billing(&state, &sample, traffic_dirty, enforce, &mut heartbeat_at).await {
            Ok(()) => {
                retry_billing = false;
                if enforce {
                    last_enforce_at = Some(Instant::now());
                }
            }
            Err(err) => {
                retry_billing = true;
                // The speed columns and the WS frame were committed before
                // this write; a failure here only delays accounting to the
                // next sample, which re-reads the raw counters and spans the
                // gap.
                tracing::warn!(error = %err, "traffic billing failed");
            }
        }
        memtrace::log_delta(
            &state.mem_log,
            "billing_write",
            mem_before,
            memtrace::rss_kb(),
        );
    }
}

pub(super) async fn apply_billing(
    state: &AppState,
    sample: &BillingSample,
    traffic_dirty: bool,
    enforce: bool,
    heartbeat_at: &mut Option<Instant>,
) -> anyhow::Result<()> {
    // Counters from a process that is already gone would bill that process's
    // whole lifetime against the fresh zeroed baselines: drop the sample, the
    // next one belongs to the new process.
    if state.xray.start_epoch() != sample.epoch {
        tracing::debug!("skipping billing sample from a previous xray process");
        return Ok(());
    }
    let now = sample.now;
    // Idle fast path: no counter moved since the previous sample and the
    // enforcement cadence is not due. Keep the traffic chart fed, but skip the
    // roster reads and the transactional billing pass entirely.
    if !traffic_dirty && !enforce {
        record_history(state, now).await?;
        return Ok(());
    }
    // Rows are re-read here (cheap indexed WAL reads) so the writer charges
    // against current state; the display tick never waits for this.
    let clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let inbounds = db::inbounds::list(&state.db).await?;
    // Cached by the tick loop. The value only changes when a settings save
    // wakes the loop, which reloads it with the roster.
    let restart_on_client_disable = sample.restart_on_client_disable;

    let mut moved: HashSet<String> = HashSet::new();
    let mut legacy_samples: Vec<LegacySample> = Vec::new();
    let applied = if traffic_dirty {
        // Split every client's counters per attachment. The old code summed
        // all attachments into one baseline, so a single reset attachment
        // corrupted the deltas of the others. Samples are applied in one
        // transaction that also advances the per-attachment baselines.
        // MASQUE rejects `:` in emails, so its clients are metered under the
        // bare panel email. Knowing which inbounds those are lets a client
        // attached to both MASQUE and a normal inbound bill both counters
        // instead of silently dropping the MASQUE half with the legacy
        // fallback below.
        let masque_inbounds: HashSet<i64> = inbounds
            .iter()
            .filter(|inbound| inbound.protocol == "masque")
            .map(|inbound| inbound.id)
            .collect();
        let mut plans: Vec<ClientSamples> = Vec::with_capacity(clients.len());
        for client in &clients {
            let ids = associations
                .get(&client.id)
                .cloned()
                .unwrap_or_else(|| vec![client.inbound_id]);
            let client_attachment_samples =
                client_samples(&client.email, &ids, &masque_inbounds, &sample.user_stats);
            if !client_attachment_samples.is_empty() {
                plans.push(ClientSamples {
                    client_id: client.id,
                    samples: client_attachment_samples,
                });
                continue;
            }

            // Configs written outside the panel may meter the bare email.
            // Keep that path on the legacy aggregate columns.
            if let Some(&(up, down)) = sample.user_stats.get(&client.email) {
                let (delta_up, current_up) =
                    counter_delta(up, client.last_up).unwrap_or((0, client.last_up));
                let (delta_down, current_down) =
                    counter_delta(down, client.last_down).unwrap_or((0, client.last_down));
                if delta_up > 0
                    || delta_down > 0
                    || current_up != client.last_up
                    || current_down != client.last_down
                {
                    let last_online = if delta_up > 0 || delta_down > 0 {
                        now
                    } else {
                        client.last_online
                    };
                    legacy_samples.push(LegacySample {
                        client_id: client.id,
                        delta_up,
                        delta_down,
                        last_up: current_up,
                        last_down: current_down,
                        last_online,
                    });
                }
            }
        }
        db::client_traffic::apply_tick(&state.db, &plans, &legacy_samples, now).await?
    } else {
        HashMap::new()
    };

    let mut need_restart = false;
    for client in &clients {
        let (delta_up, delta_down) = applied.get(&client.id).copied().unwrap_or((0, 0));
        if delta_up > 0 || delta_down > 0 {
            moved.insert(client.email.clone());
        }

        let used = (client.up + delta_up).max(client.down + delta_down);
        let over_quota = client.total > 0 && used >= client.total;
        let expired = expired_at(client.expiry_time, now);
        let over_ip_limit = client.limit_ip > 0
            && sample
                .online_ip_counts
                .get(&client.email)
                .is_some_and(|count| *count > client.limit_ip);
        if client.enable && (over_quota || expired || over_ip_limit) {
            db::clients::set_enable(&state.db, client.id, false).await?;
            tracing::info!(
                email = %client.email,
                over_quota,
                expired,
                over_ip_limit,
                "client disabled"
            );
            if restart_on_client_disable {
                need_restart = true;
            }
        }

        if client.enable && client.reset_days > 0 {
            let interval = client.reset_days.saturating_mul(86_400);
            let due = client.last_reset_time == 0
                || now.saturating_sub(client.last_reset_time) >= interval;
            if due {
                // 3x-ui zeroes only the stored total: Xray keeps counting and
                // the per-attachment baselines stay, so the bytes that follow
                // are billed exactly once and a reset can never re-bill the
                // pre-reset counter.
                db::clients::reset_traffic(&state.db, client.id).await?;
                tracing::info!(email = %client.email, days = client.reset_days, "client traffic reset");
            }
        }
    }

    for inbound in &inbounds {
        let (delta_up, delta_down, next_up, next_down) = direction_deltas(
            sample.inbound_up.get(&inbound.tag).copied(),
            sample.inbound_down.get(&inbound.tag).copied(),
            inbound.last_up,
            inbound.last_down,
        );

        if (sample.inbound_up.contains_key(&inbound.tag)
            || sample.inbound_down.contains_key(&inbound.tag))
            && (delta_up > 0
                || delta_down > 0
                || next_up != inbound.last_up
                || next_down != inbound.last_down)
        {
            db::inbounds::add_traffic(
                &state.db, inbound.id, delta_up, delta_down, next_up, next_down,
            )
            .await?;
        }

        let used = inbound.up + delta_up + inbound.down + delta_down;
        let over_quota = inbound.total > 0 && used >= inbound.total;
        let expired = expired_at(inbound.expiry_time, now);
        if inbound.enable && (over_quota || expired) {
            db::inbounds::set_enable(&state.db, inbound.id, false).await?;
            tracing::info!(tag = %inbound.tag, over_quota, expired, "inbound disabled");
            need_restart = true;
        }

        if inbound.enable && reset_due(inbound, now) {
            reset_inbound_traffic(state, inbound, &clients, &associations).await?;
        }
    }

    // Clients that moved bytes by the display engine's account count as seen
    // too: their billing write may still be pending or may have failed.
    moved.extend(sample.moved_emails.iter().cloned());
    persist_online_heartbeat(
        state,
        &clients,
        &sample.online_emails,
        &moved,
        now,
        heartbeat_at,
    )
    .await?;

    let outbound_outcome = update_and_enforce_outbounds(
        state,
        now,
        traffic_dirty,
        &sample.outbound_up,
        &sample.outbound_down,
    )
    .await?;
    if !outbound_outcome.disabled.is_empty() || !outbound_outcome.restored.is_empty() {
        need_restart = true;
    }

    if need_restart {
        if let Err(err) = service::apply(state).await {
            tracing::warn!(error = %err, "apply after enforcement failed");
        }
    }

    if !outbound_outcome.restored.is_empty() {
        notify::spawn_outbound_monthly_restored(
            state.clone(),
            outbound_outcome.restored,
            crate::traffic::month_key(now),
        );
    }
    if !outbound_outcome.disabled.is_empty() {
        notify::spawn_outbound_quota_disabled(state.clone(), outbound_outcome.disabled);
    }

    record_history(state, now).await?;
    Ok(())
}

// Keep the dashboard traffic chart current even on samples the billing writer
// only passes through (idle fast path). Aggregating with SUM keeps this cheap.
pub(super) async fn record_history(state: &AppState, now: i64) -> anyhow::Result<()> {
    let (sum_up, sum_down): (i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(up), 0), COALESCE(SUM(down), 0) FROM inbounds")
            .fetch_one(&state.db)
            .await?;

    let mut history = state.traffic_history.lock().await;
    history.push_back(TrafficPoint {
        ts: now,
        up: sum_up,
        down: sum_down,
    });
    while history.len() > MAX_HISTORY {
        history.pop_front();
    }
    Ok(())
}

// UPDATE at most every HEARTBEAT_INTERVAL, like 3x-ui's
// BumpClientsLastOnline but throttled so an idle deployment does not pay a
// write on every accounting tick.
pub(super) async fn persist_online_heartbeat(
    state: &AppState,
    clients: &[Client],
    online_emails: &HashSet<String>,
    moved_emails: &HashSet<String>,
    now: i64,
    heartbeat_at: &mut Option<Instant>,
) -> anyhow::Result<()> {
    if heartbeat_at.is_some_and(|at| at.elapsed() < HEARTBEAT_INTERVAL) {
        return Ok(());
    }
    let touch_ids: Vec<i64> = clients
        .iter()
        .filter(|client| {
            online_emails.contains(&client.email) && !moved_emails.contains(&client.email)
        })
        .map(|client| client.id)
        .collect();
    if touch_ids.is_empty() {
        // Nothing to persist: leave the timestamp untouched so the next tick
        // with an idle-online client writes immediately instead of waiting a
        // full interval.
        return Ok(());
    }
    db::clients::touch_last_online(&state.db, &touch_ids, now).await?;
    *heartbeat_at = Some(Instant::now());
    Ok(())
}

pub(super) async fn reset_inbound_traffic(
    state: &AppState,
    inbound: &Inbound,
    clients: &[Client],
    associations: &HashMap<i64, Vec<i64>>,
) -> anyhow::Result<()> {
    let members: Vec<&Client> = clients
        .iter()
        .filter(|client| {
            associations
                .get(&client.id)
                .map(|ids| ids.contains(&inbound.id))
                .unwrap_or(client.inbound_id == inbound.id)
        })
        .collect();

    // A client's stored total is an aggregate across every attachment, so an
    // inbound-level reset must clear it whole; the baselines stay so the next
    // sample bills only what happened after this point (3x-ui's model).
    for client in &members {
        db::clients::reset_traffic(&state.db, client.id).await?;
    }
    db::inbounds::reset_traffic(&state.db, inbound.id).await?;
    tracing::info!(tag = %inbound.tag, "scheduled traffic reset");
    Ok(())
}

#[derive(Default)]
pub(super) struct OutboundEnforceOutcome {
    pub disabled: Vec<notify::OutboundQuotaDisable>,
    pub restored: Vec<String>,
}

pub(super) async fn update_and_enforce_outbounds(
    state: &AppState,
    now: i64,
    traffic_dirty: bool,
    up: &HashMap<String, i64>,
    down: &HashMap<String, i64>,
) -> anyhow::Result<OutboundEnforceOutcome> {
    enforce_outbound_traffic(&state.db, now, traffic_dirty, up, down).await
}

pub(super) async fn enforce_outbound_traffic(
    db: &sqlx::SqlitePool,
    now: i64,
    traffic_dirty: bool,
    up: &HashMap<String, i64>,
    down: &HashMap<String, i64>,
) -> anyhow::Result<OutboundEnforceOutcome> {
    let rows = db::outbounds::list_traffic(db).await?;
    let mut known: HashMap<String, db::models::OutboundTraffic> =
        rows.into_iter().map(|row| (row.tag.clone(), row)).collect();
    let current_month = crate::traffic::month_key(now);
    let mut outcome = OutboundEnforceOutcome::default();

    // Perform month-start resets for every outbound before charging new deltas
    // so `outbound_traffics.up/down` always represents the current calendar
    // month and bytes crossing midnight on the 1st belong to the new month.
    let mut reset_tags: Vec<String> = known.keys().cloned().collect();
    reset_tags.sort();
    for tag in reset_tags {
        let Some(row) = known.get_mut(&tag) else {
            continue;
        };
        if row.reset_month.is_empty() {
            db::outbounds::seed_monthly_if_missing(
                db,
                &row.tag,
                &current_month,
                row.up,
                row.down,
                now,
            )
            .await?;
            db::outbounds::set_reset_month(db, &row.tag, &current_month).await?;
            row.reset_month = current_month.clone();
            continue;
        }
        if row.reset_month != current_month {
            let re_enable = row.total > 0 && !row.enabled && row.quota_disabled;
            db::outbounds::reset_monthly_traffic(db, &row.tag, &current_month, re_enable).await?;
            tracing::info!(
                tag = %row.tag,
                month = %current_month,
                re_enable,
                "outbound monthly traffic reset"
            );
            row.up = 0;
            row.down = 0;
            row.reset_month = current_month.clone();
            if re_enable {
                row.enabled = true;
                row.quota_disabled = false;
                outcome.restored.push(row.tag.clone());
            }
        }
    }

    if traffic_dirty {
        let tags: HashSet<String> = up.keys().chain(down.keys()).cloned().collect();
        for tag in tags {
            let (last_up, last_down) = known
                .get(&tag)
                .map(|row| (row.last_up, row.last_down))
                .unwrap_or((0, 0));
            let (delta_up, delta_down, next_up, next_down) = direction_deltas(
                up.get(&tag).copied(),
                down.get(&tag).copied(),
                last_up,
                last_down,
            );
            if delta_up > 0 || delta_down > 0 || next_up != last_up || next_down != last_down {
                db::outbounds::upsert_traffic(
                    db, &tag, delta_up, delta_down, next_up, next_down, now,
                )
                .await?;
                if let Some(row) = known.get_mut(&tag) {
                    row.up += delta_up;
                    row.down += delta_down;
                    row.last_up = next_up;
                    row.last_down = next_down;
                }
            }
        }
    }

    let mut tags: Vec<String> = known.keys().cloned().collect();
    tags.sort();
    for tag in tags {
        let row = &known[&tag];
        let over_quota = row.total > 0 && (row.up >= row.total || row.down >= row.total);
        if row.enabled && over_quota {
            db::outbounds::set_enable(db, &row.tag, false, true).await?;
            tracing::info!(
                tag = %row.tag,
                up = row.up,
                down = row.down,
                total = row.total,
                "outbound disabled after reaching monthly traffic limit"
            );
            outcome.disabled.push(notify::OutboundQuotaDisable {
                tag: row.tag.clone(),
                up: row.up,
                down: row.down,
                total: row.total,
            });
        }
    }
    Ok(outcome)
}

// The UI/API write expiry as Unix milliseconds; older rows (native API) may
// hold seconds. Normalize both before comparing against `now_secs`.
pub(super) fn expired_at(expiry: i64, now_secs: i64) -> bool {
    if expiry <= 0 {
        return false;
    }
    let expiry_ms = if expiry < 100_000_000_000 {
        expiry.saturating_mul(1000)
    } else {
        expiry
    };
    expiry_ms <= now_secs.saturating_mul(1000)
}

// Bytes per second for one poll window. `elapsed_ms` is the real time between
// the two samples the deltas were measured over, so a delayed tick does not

pub(super) fn reset_due(inbound: &Inbound, now: i64) -> bool {
    if inbound.traffic_reset == "never" || inbound.last_traffic_reset_time <= 0 {
        return false;
    }
    let Some(last) = Local
        .timestamp_opt(inbound.last_traffic_reset_time, 0)
        .single()
    else {
        return false;
    };
    let Some(current) = Local.timestamp_opt(now, 0).single() else {
        return false;
    };

    match inbound.traffic_reset.as_str() {
        "hourly" => current.hour() != last.hour() || current.date_naive() != last.date_naive(),
        "daily" => current.date_naive() != last.date_naive(),
        "weekly" => current.iso_week() != last.iso_week(),
        "monthly" => {
            let month_changed = current.year() != last.year() || current.month() != last.month();
            let days = days_in_month(current.year(), current.month());
            let target = inbound.traffic_reset_day.clamp(1, days as i64) as u32;
            month_changed && current.day() >= target
        }
        _ => false,
    }
}

pub(super) fn days_in_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(next_year, next_month, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(28)
}
