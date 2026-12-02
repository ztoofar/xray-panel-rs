mod billing;
mod display;
#[cfg(test)]
mod tests;

#[cfg(test)]
use billing::expired_at;
use billing::{persist_online_heartbeat, run_billing_writer, BillingSample, BillingSink};
use display::{
    broadcast_traffic, decode_online_users, display_deltas, identity_maps, parse_stat,
    parse_user_stats, refresh_active_inbounds, refresh_online, speed_sample, DeltaKey,
};
#[cfg(test)]
use display::{client_samples, direction_deltas, encode_traffic_frame, fold_online_signals};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

#[cfg(test)]
use crate::xray::stats::FamilyStats;
use crate::{
    db::{
        self,
        models::{Client, Inbound},
    },
    memtrace,
    state::{AppState, SpeedSample, TrafficSpeeds},
};

const MAX_HISTORY: usize = 240;
// 3x-ui runs a 5s traffic poll with a 20s online grace (onlineGracePeriodMs).
// Scale the same window with our configurable poll so a client stays listed
// between polls, then drops once it has really gone quiet. The cap matters
// when a slow poll was configured: a 10-minute grace made disconnected
// clients look online long after they were gone.
const MIN_ONLINE_GRACE_SECS: i64 = 20;
const MAX_ONLINE_GRACE_SECS: i64 = 60;
// Speed frames tick at 1s while a panel page is watching. That is cheap for
// the panels this project targets, but on a very large client set the reply
// itself can be tens of MB, so above this size the display falls back to the
// configured poll instead of multiplying that load by five.
const FAST_DISPLAY_MAX_CLIENTS: usize = 2_000;
// The display path only needs the roster for identity mapping and client
// metadata. Reloading three tables on every (as short as 2s) accounting tick
// was a steady allocation source; a new client or inbound is visible within
// this window instead.
const ROSTER_REFRESH_SECS: u64 = 10;
// Idle-but-connected clients only need an occasional `last_online` bump;
// active clients already get the exact timestamp in apply_tick.
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
// Quota/expiry/scheduled resets are time-based, so they can still run while no
// counters move. Checking them every 30s avoids re-reading the roster and
// settings on every idle accounting tick.
const ENFORCE_INTERVAL: Duration = Duration::from_secs(30);

pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        // `None` forces the first tick to initialise every counter baseline
        // from the current Xray process, even if the panel missed the start
        // event. Xray is our child, so its counters restart with the panel.
        let mut generation: Option<u64> = None;
        // Epoch of the process whose counters the stored baselines belong to.
        // The generation also moves on stop, so it cannot tell "a new process
        // started" from "the old one is going away"; this only moves on start.
        let mut stats_epoch: Option<u64> = None;
        // Monotonic timestamp of the previous committed stats sample. Rates
        // are billed deltas divided by this real interval, not by the
        // configured poll length: a slow tick or a missed RPC must not skew
        // the speed, and a wall-clock jump must not either.
        let mut last_stats_at: Option<std::time::Instant> = None;
        // The live-display baseline lives in memory: it advances on every
        // successful query and is decoupled from the database, so a failed DB
        // billing write can never blank the speed columns or the WS frame. The
        // DB baselines stay authoritative for billing on their own
        // transactional path.
        let mut stats_last: HashMap<DeltaKey, i64> = HashMap::new();
        // The first successful sample of a family only records baselines,
        // since the counters may already hold traffic the panel cannot
        // attribute.
        let mut stats_baselined: HashSet<&'static str> = HashSet::new();
        // DB accounting runs on a serialized writer instead of inside the
        // stats poll, so a slow write cannot stretch the gap between samples.
        // A coalescing single-slot queue keeps the extra memory to one sample.
        let billing = BillingSink::new();
        tokio::spawn(run_billing_writer(state.clone(), billing.clone()));
        // Clients/inbounds/identity maps used by the display path. Reused by
        // the faster display ticks and refreshed at most every
        // ROSTER_REFRESH_SECS on accounting ticks (or immediately when a
        // settings save wakes us), so a 1s speed sample does not run four
        // unnecessary SELECTs each second.
        let mut roster: Option<Roster> = None;
        let mut roster_loaded_at: Option<Instant> = None;
        // Settings used by the hot loop are cached instead of decoded every
        // tick; `refresh_notify` drops these on a save and the next tick
        // re-reads them.
        let mut poll_secs: Option<u64> = None;
        let mut restart_on_client_disable: Option<bool> = None;
        // Some raw counter moved since the last billing sample. Accumulated
        // across fast display ticks and consumed when the sample is handed to
        // the writer, so an idle deployment can skip the transactional billing
        // path entirely. Starts true: the first sample must reconcile counters
        // that may already have advanced while the panel was down (a surviving
        // Xray process or a missed startup window), and the old loop always
        // billed the first sample.
        let mut counters_since_bill = true;
        let mut last_heartbeat_at: Option<Instant> = None;
        // The accounting writer keeps the configured poll cadence; the speed
        // path only exists while a panel page holds the WS open. A page that
        // renders speeds subscribes in `useWebSocket`, so the receiver count is
        // the right "somebody is watching" signal.
        let mut last_bill_at: Option<std::time::Instant> = None;
        // Display deltas are summed across the faster ticks and handed to the
        // billing writer as one sample, so a client that moved bytes early in
        // the window still gets its last-online bump.
        let mut moved_since_bill: HashSet<String> = HashSet::new();
        let mut active_since_bill: HashSet<String> = HashSet::new();
        loop {
            // Xray restarts (manual, config apply, crash) drop every live
            // connection. 3x-ui keeps its online map inside the Xray process;
            // ours lives in the panel, so clear it here instead of showing
            // ghosts until the grace expires.
            let current = state.xray.generation();
            if generation != Some(current) {
                clear_online_state(&state).await;
                state.stats.invalidate_online_api_probe();
                *state.traffic_speeds.lock().await = TrafficSpeeds::default();
                generation = Some(current);
                roster = None;
                roster_loaded_at = None;
                last_heartbeat_at = None;
                counters_since_bill = false;
                moved_since_bill.clear();
                active_since_bill.clear();
                last_bill_at = None;
            }

            // A new process starts with zero counters, so every stored
            // baseline belongs to a dead process and must be zeroed
            // (accumulated up/down stay untouched). Epoch 0 means no child
            // has started in this panel run yet: keep the baselines, which
            // still match a surviving process if one was left behind.
            let epoch = state.xray.start_epoch();
            if epoch > 0 && stats_epoch != Some(epoch) {
                match db::client_traffic::reset_all_baselines(&state.db).await {
                    Ok(()) => {
                        stats_epoch = Some(epoch);
                        // The first sample after a restart only establishes the
                        // new process's counters; there is no interval to rate.
                        last_stats_at = None;
                        // The new counters belong to another process: the
                        // in-memory display baseline (and the family
                        // first-pass flags) restart with them.
                        stats_last.clear();
                        stats_baselined.clear();
                        roster = None;
                        roster_loaded_at = None;
                        last_heartbeat_at = None;
                        // The stored baselines are now zero; bill the first
                        // sample so any traffic that landed before it is
                        // reconciled instead of waiting for the next movement.
                        counters_since_bill = true;
                        moved_since_bill.clear();
                        active_since_bill.clear();
                        last_bill_at = None;
                        tracing::info!(epoch, "xray started; traffic baselines reset");
                    }
                    Err(err) => {
                        // Do not sample counters against baselines that
                        // belong to the previous process: retry instead.
                        tracing::warn!(error = %err, "reset traffic baselines failed");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                }
            }
            // Read the two hot-path settings once and keep them until a save
            // wakes this loop (`refresh_notify`), instead of decoding the
            // settings row on every 1-2s tick.
            if poll_secs.is_none() || restart_on_client_disable.is_none() {
                poll_secs = Some(poll_seconds(&state).await);
                restart_on_client_disable = Some(
                    db::settings::ui_settings(&state.db)
                        .await
                        .ok()
                        .and_then(|settings| {
                            settings
                                .get("restartXrayOnClientDisable")
                                .and_then(|value| value.as_bool())
                        })
                        .unwrap_or(true),
                );
            }
            let secs = poll_secs.unwrap_or(5);
            let bill = last_bill_at
                .map(|at| at.elapsed() >= Duration::from_secs(secs))
                .unwrap_or(true);
            // Refresh the roster at most every ROSTER_REFRESH_SECS. The data
            // only feeds the display/online mapping; billing re-reads the DB
            // in apply_billing, so a short lag cannot mis-bill a changed row.
            let roster_stale = roster_loaded_at
                .map(|at| at.elapsed() >= Duration::from_secs(ROSTER_REFRESH_SECS))
                .unwrap_or(true);
            if roster.is_none() || (bill && roster_stale) {
                match load_roster(&state).await {
                    Ok(loaded) => {
                        roster = Some(loaded);
                        roster_loaded_at = Some(Instant::now());
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "traffic roster load failed");
                        *state.traffic_speeds.lock().await = TrafficSpeeds::default();
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                }
            }
            // Speed display only exists while a panel page holds the WS open.
            // Without a subscriber we skip rate computation entirely and keep
            // the accounting loop on the configured poll; traffic billing
            // never depends on somebody watching the UI.
            let watching = state.ws_events.receiver_count() > 0;
            let fast_display = watching
                && roster
                    .as_ref()
                    .is_some_and(|roster| roster.clients.len() <= FAST_DISPLAY_MAX_CLIENTS);
            let tick_secs = if fast_display { 1 } else { secs };
            // Tick before sleeping so a freshly started panel knows who is
            // online without waiting a full interval first.
            let started = std::time::Instant::now();
            let mem_before = memtrace::rss_kb();
            match tick(
                &state,
                secs,
                TrafficTick {
                    last_stats_at: &mut last_stats_at,
                    stats_last: &mut stats_last,
                    stats_baselined: &mut stats_baselined,
                    billing: &billing,
                    roster: roster.as_ref().expect("roster loaded above"),
                    bill,
                    watching,
                    display_interval_ms: tick_secs.saturating_mul(1000),
                    moved_since_bill: &mut moved_since_bill,
                    active_since_bill: &mut active_since_bill,
                    heartbeat_at: &mut last_heartbeat_at,
                    counters_changed: &mut counters_since_bill,
                    restart_on_client_disable: restart_on_client_disable.unwrap_or(true),
                },
            )
            .await
            {
                Ok(billed) => {
                    if billed {
                        last_bill_at = Some(started);
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "traffic tick failed");
                    // Never leave a rate from an earlier, unrelated sample on
                    // the panel after a failed accounting round.
                    *state.traffic_speeds.lock().await = TrafficSpeeds::default();
                }
            }
            memtrace::log_delta(
                &state.mem_log,
                "traffic_tick",
                mem_before,
                memtrace::rss_kb(),
            );
            // Keep the display cadence when a tick ran slow (e.g. an
            // unreachable stats API): sleep only the remainder of the period.
            // A setting change wakes us early so a shorter interval applies
            // without waiting out the old sleep, and forces a roster reload.
            let elapsed = started.elapsed();
            let wait = Duration::from_secs(tick_secs).saturating_sub(elapsed);
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = state.refresh_notify.notified() => {
                    roster = None;
                    roster_loaded_at = None;
                    poll_secs = None;
                    restart_on_client_disable = None;
                }
            }
        }
    });
}

async fn poll_seconds(state: &AppState) -> u64 {
    db::settings::get(&state.db, "traffic_poll_secs")
        .await
        .ok()
        .flatten()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(5)
        .clamp(2, 300)
}

fn online_grace_secs(poll_secs: u64) -> i64 {
    (poll_secs as i64 * 2).clamp(MIN_ONLINE_GRACE_SECS, MAX_ONLINE_GRACE_SECS)
}

async fn clear_online_state(state: &AppState) {
    state.online_clients.lock().await.clear();
    state.online_last_seen.lock().await.clear();
    state.active_inbounds.lock().await.clear();
    state.active_inbound_last_seen.lock().await.clear();
}

/// Online set as last computed by an accounting tick. Display ticks use it
/// without paying for another online-users RPC.
async fn current_online(state: &AppState) -> HashSet<String> {
    state.online_clients.lock().await.keys().cloned().collect()
}

/// Everything the display path needs from the database, loaded once per
/// accounting tick and reused by the faster 1s display ticks.
struct Roster {
    clients: Vec<Client>,
    inbounds: Vec<Inbound>,
    client_emails: HashSet<String>,
    email_by_identity: HashMap<String, String>,
    tag_by_identity: HashMap<String, String>,
}

async fn load_roster(state: &AppState) -> anyhow::Result<Roster> {
    let clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let inbounds = db::inbounds::list(&state.db).await?;
    let client_emails = clients.iter().map(|client| client.email.clone()).collect();
    let (email_by_identity, tag_by_identity) = identity_maps(&clients, &inbounds, &associations);
    Ok(Roster {
        clients,
        inbounds,
        client_emails,
        email_by_identity,
        tag_by_identity,
    })
}

/// Mutable loop state handed to one tick. Bundled so the display/billing split
/// keeps the tick signature readable.
struct TrafficTick<'a> {
    last_stats_at: &'a mut Option<std::time::Instant>,
    stats_last: &'a mut HashMap<DeltaKey, i64>,
    stats_baselined: &'a mut HashSet<&'static str>,
    billing: &'a BillingSink,
    roster: &'a Roster,
    bill: bool,
    /// A panel page is watching, so live speeds are wanted this tick.
    watching: bool,
    /// Cadence of the current display tick, used for empty frames.
    display_interval_ms: u64,
    moved_since_bill: &'a mut HashSet<String>,
    active_since_bill: &'a mut HashSet<String>,
    /// Last time idle-online clients were written to `last_online`; throttled
    /// because active clients already get an exact timestamp while billing.
    heartbeat_at: &'a mut Option<Instant>,
    /// Set whenever any raw counter moved since the last billing sample.
    counters_changed: &'a mut bool,
    /// Cached `restartXrayOnClientDisable`, passed to the billing writer so it
    /// no longer decodes the settings row on every sample.
    restart_on_client_disable: bool,
}

async fn tick(state: &AppState, poll_secs: u64, ctx: TrafficTick<'_>) -> anyhow::Result<bool> {
    let TrafficTick {
        last_stats_at,
        stats_last,
        stats_baselined,
        billing,
        roster,
        bill,
        watching,
        display_interval_ms,
        moved_since_bill,
        active_since_bill,
        heartbeat_at,
        counters_changed,
        restart_on_client_disable,
    } = ctx;
    let now = db::models::now();
    let grace = online_grace_secs(poll_secs);
    // Captured before any work: a restart anywhere between the loop's epoch
    // check and the stats query means the sample may belong to a different
    // process than the stored baselines.
    let epoch_before = state.xray.start_epoch();

    // Per-attachment identities are what let us attribute an online email to
    // the inbound it is connected through. They have to exist before the
    // online API result can be decoded.
    let clients = &roster.clients;
    let inbounds = &roster.inbounds;
    let client_emails = &roster.client_emails;
    let email_by_identity = &roster.email_by_identity;
    let tag_by_identity = &roster.tag_by_identity;

    // Connection-based onlines are the primary signal (3x-ui GetUsersStats):
    // they catch idle-but-connected clients that move no bytes this poll.
    // Only the accounting tick pays for the extra API call; display ticks
    // between them reuse the online set already in AppState.
    let api_snapshot = if bill {
        match state.stats.online_users().await {
            Ok(users) => users.as_deref().map(|users| {
                decode_online_users(users, email_by_identity, tag_by_identity, client_emails)
            }),
            Err(err) => {
                tracing::debug!(error = %err, "xray online users unavailable");
                None
            }
        }
    } else {
        None
    };
    let online_ip_counts = if bill {
        api_snapshot
            .as_ref()
            .map(|snapshot| {
                snapshot
                    .ips
                    .iter()
                    .map(|(email, ips)| (email.clone(), ips.len() as i64))
                    .collect::<HashMap<_, _>>()
            })
            .unwrap_or_default()
    } else {
        HashMap::new()
    };

    let sample_at = std::time::Instant::now();
    // One QueryStats per family (3x-ui): a failing family leaves the others
    // live. An outbound tag with a name the core chokes on used to blank every
    // client's counters for the round.
    let families = match state.stats.query_families().await {
        Ok(families) => families,
        Err(err) => {
            tracing::debug!(error = %err, "xray stats unavailable");
            // A rate from an older sample would be stale; drop it instead of
            // pinning the last value in the UI.
            *state.traffic_speeds.lock().await = TrafficSpeeds::default();
            // No traffic deltas this round, but the online API may still work;
            // either way let both windows age out instead of pinning clients.
            let online_emails = if bill {
                refresh_online(state, now, grace, api_snapshot.as_ref(), moved_since_bill).await
            } else {
                current_online(state).await
            };
            if bill {
                let active: Vec<String> = active_since_bill.iter().cloned().collect();
                refresh_active_inbounds(state, now, grace, &active).await;
            }
            // An empty snapshot clears the live speed in the browser while
            // keeping the connection-based online set accurate.
            if watching {
                broadcast_traffic(
                    state,
                    display_interval_ms,
                    &TrafficSpeeds::default(),
                    &online_emails,
                    clients,
                    now,
                )
                .await;
            }
            if bill {
                if let Err(err) = persist_online_heartbeat(
                    state,
                    clients,
                    &online_emails,
                    &HashSet::new(),
                    now,
                    heartbeat_at,
                )
                .await
                {
                    tracing::warn!(error = %err, "online heartbeat persist failed");
                }
            }
            return Ok(false);
        }
    };
    for family in &families {
        if let Some(error) = &family.error {
            // Partial failure: the other families keep counting this round and
            // the failed one keeps its baselines for the next success.
            tracing::debug!(family = family.family, error, "stats family unavailable");
        }
    }
    // The supervisor may restart Xray between the epoch check at the top of
    // the loop and this query. Those counters belong to another process than
    // the stored baselines; billing them would misreport one window. Discard
    // the sample and let the loop reset the baselines first.
    if state.xray.start_epoch() != epoch_before {
        tracing::debug!("xray restarted during the stats sample; discarding it");
        *state.traffic_speeds.lock().await = TrafficSpeeds::default();
        moved_since_bill.clear();
        active_since_bill.clear();
        let online_emails = if bill {
            refresh_online(state, now, grace, api_snapshot.as_ref(), &HashSet::new()).await
        } else {
            current_online(state).await
        };
        if bill {
            refresh_active_inbounds(state, now, grace, &[]).await;
        }
        // Clear any speed label still pinned to the previous process.
        if watching {
            broadcast_traffic(
                state,
                display_interval_ms,
                &TrafficSpeeds::default(),
                &online_emails,
                clients,
                now,
            )
            .await;
        }
        if bill {
            if let Err(err) = persist_online_heartbeat(
                state,
                clients,
                &online_emails,
                &HashSet::new(),
                now,
                heartbeat_at,
            )
            .await
            {
                tracing::warn!(error = %err, "online heartbeat persist failed");
            }
        }
        return Ok(false);
    }
    // Deltas and rates share one window: baselines only advance when a sample
    // is applied, so a missed RPC makes the next delta span the whole gap.
    let elapsed_ms = last_stats_at
        .map(|last| {
            sample_at
                .saturating_duration_since(last)
                .as_millis()
                .min(i64::MAX as u128) as i64
        })
        .unwrap_or(0);
    // The first sample after a (re)start has no previous timestamp: it can be
    // billed, but there is no window to rate it over, so no speed is shown.
    let frame_interval_ms = if elapsed_ms > 0 {
        elapsed_ms as u64
    } else {
        display_interval_ms
    };
    // Rates and the WS snapshot are built before any database work. Billing
    // is handed to the serialized writer afterwards, so a slow DB can never
    // stretch the sample gap or make the displayed rate lag the wire.
    let mut inbound_speeds: HashMap<String, SpeedSample> = HashMap::new();
    let mut client_speeds: HashMap<String, SpeedSample> = HashMap::new();
    // Display baselines live in memory and advance on every successful stats
    // query, independent of the DB billing baselines: a failed write can never
    // stall or blank the speed columns.
    let display = display_deltas(
        &families,
        stats_last,
        stats_baselined,
        email_by_identity,
        client_emails,
    );
    // One flag for the whole polling window: any family (including outbound,
    // which has no live display) moving bytes means the writer may have
    // something to bill. Kept set across fast display ticks until a sample is
    // actually handed to the writer.
    *counters_changed |= display.changed;

    for client in clients {
        let display_up = display.client_up.get(&client.email).copied().unwrap_or(0);
        let display_down = display.client_down.get(&client.email).copied().unwrap_or(0);
        // The moved signal feeds the online set even while nobody watches.
        if display_up > 0 || display_down > 0 {
            moved_since_bill.insert(client.email.clone());
        }
        if watching {
            if let Some(sample) = speed_sample(display_up, display_down, elapsed_ms) {
                client_speeds.insert(client.email.clone(), sample);
            }
        }
    }

    for inbound in inbounds {
        let display_up = display.inbound_up.get(&inbound.tag).copied().unwrap_or(0);
        let display_down = display.inbound_down.get(&inbound.tag).copied().unwrap_or(0);
        if display_up > 0 || display_down > 0 {
            active_since_bill.insert(inbound.tag.clone());
        }
        if watching {
            if let Some(sample) = speed_sample(display_up, display_down, elapsed_ms) {
                inbound_speeds.insert(inbound.tag.clone(), sample);
            }
        }
    }

    let speeds = TrafficSpeeds {
        inbounds: inbound_speeds,
        clients: client_speeds,
    };
    // The sample is consumed here: the next rate measures from this instant
    // even if the billing tail (or the history write) runs long.
    *last_stats_at = Some(sample_at);

    // Online sets and the DB write only run on accounting ticks. Display
    // ticks reuse the online set already in AppState, so a 1s frame cadence
    // does not turn into one online API call and one heartbeat UPDATE per
    // second.
    let online_emails = if bill {
        let online =
            refresh_online(state, now, grace, api_snapshot.as_ref(), moved_since_bill).await;
        let active: Vec<String> = active_since_bill.iter().cloned().collect();
        refresh_active_inbounds(state, now, grace, &active).await;
        online
    } else {
        current_online(state).await
    };

    // No subscriber means no speed display: skip the frame entirely and keep
    // the REST speed fields empty until somebody opens a speed page again.
    if watching {
        broadcast_traffic(
            state,
            frame_interval_ms,
            &speeds,
            &online_emails,
            clients,
            now,
        )
        .await;
    }
    *state.traffic_speeds.lock().await = if watching {
        speeds
    } else {
        TrafficSpeeds::default()
    };

    if !bill {
        return Ok(false);
    }

    // Raw counters for the serialized billing writer. The display path above
    // already ran; whatever the database needs seconds to do next cannot move
    // the sample cadence or the speed columns any more.
    let user_stats = parse_user_stats(
        families
            .iter()
            .filter(|family| family.error.is_none() && family.kind() == "user")
            .flat_map(|family| family.stats.iter()),
    );
    let mut inbound_up: HashMap<String, i64> = HashMap::new();
    let mut inbound_down: HashMap<String, i64> = HashMap::new();
    let mut outbound_up: HashMap<String, i64> = HashMap::new();
    let mut outbound_down: HashMap<String, i64> = HashMap::new();

    for family in families.iter().filter(|family| family.error.is_none()) {
        for stat in &family.stats {
            if let Some((tag, uplink)) = parse_stat(&stat.name, family.kind()) {
                if family.kind() == "outbound" {
                    if uplink {
                        outbound_up.insert(tag.to_string(), stat.value);
                    } else {
                        outbound_down.insert(tag.to_string(), stat.value);
                    }
                } else if uplink {
                    inbound_up.insert(tag.to_string(), stat.value);
                } else {
                    inbound_down.insert(tag.to_string(), stat.value);
                }
            }
        }
    }

    billing
        .push(BillingSample {
            epoch: epoch_before,
            now,
            online_ip_counts,
            user_stats,
            inbound_up,
            inbound_down,
            outbound_up,
            outbound_down,
            moved_emails: std::mem::take(moved_since_bill),
            online_emails,
            counters_changed: std::mem::take(counters_changed),
            restart_on_client_disable,
        })
        .await;
    active_since_bill.clear();

    Ok(true)
}
