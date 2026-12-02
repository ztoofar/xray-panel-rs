use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::{
    db::{
        client_traffic::AttachmentSample,
        models::{Client, Inbound},
    },
    state::{AppState, SpeedSample, TrafficSpeeds},
    traffic::counter_delta,
    xray::{identity::stat_email, stats::FamilyStats},
};
pub(super) struct OnlineSnapshot {
    pub(super) emails: HashSet<String>,
    pub(super) ips: HashMap<String, Vec<crate::xray::stats::OnlineIp>>,
    pub(super) inbounds: HashMap<String, Vec<String>>,
}

/// Memory-lean baseline key for the live display engine. A stat name is
/// ~50 bytes of which ~30 are fixed family/traffic/direction text; keeping
/// only the family byte, the direction and the variable key (identity or
/// tag) keeps the bounded map small on the low-memory target even at tens of
/// thousands of clients.
#[derive(Hash, PartialEq, Eq, Clone)]
pub(super) struct DeltaKey {
    pub(super) kind: u8,
    pub(super) uplink: bool,
    pub(super) key: String,
}

/// One poll's display deltas, keyed the way the UI reads them: inbounds by
/// tag, clients by panel email.
#[derive(Default)]
pub(super) struct DisplayDeltas {
    pub(super) inbound_up: HashMap<String, i64>,
    pub(super) inbound_down: HashMap<String, i64>,
    pub(super) client_up: HashMap<String, i64>,
    pub(super) client_down: HashMap<String, i64>,
    /// Any counter (including outbound, which has no live display) moved.
    pub(super) changed: bool,
}

// Advance the in-memory delta baseline and produce this poll's display
// deltas. Mirrors 3x-ui GetXrayTraffic (internal/xray/api.go GetTraffic):
// - the first successful sample of a family only records baselines, since
//   the counters may already hold traffic the panel cannot attribute;
// - a counter the panel has not seen, or one that moved backwards because
//   the core restarted, counts from zero so no traffic is dropped;
// - a failed family keeps its baselines and yields nothing this round —
//   the next success measures the gap, not the whole counters again;
// - baselines for counters that no longer exist are pruned once the map has
//   drifted past twice the live set (3x-ui), so the steady-state hot path
//   stays allocation-free.
pub(super) fn display_deltas(
    families: &[FamilyStats],
    stats_last: &mut HashMap<DeltaKey, i64>,
    baselined: &mut HashSet<&'static str>,
    email_by_identity: &HashMap<String, String>,
    client_emails: &HashSet<String>,
) -> DisplayDeltas {
    let mut out = DisplayDeltas::default();
    for family in families {
        if family.error.is_some() {
            // The family failed: its baselines are not gone, so the next
            // success must not count the whole counters again.
            continue;
        }
        let kind = family.kind();
        let kind_byte = kind.as_bytes()[0];
        // HashSet::insert reports whether the family was new, i.e. baseline
        // pass: record baselines only, no deltas this round.
        let baseline_pass = baselined.insert(family.family);
        for stat in &family.stats {
            let Some((key, uplink)) = parse_stat(&stat.name, kind) else {
                // Non-traffic counters need no display baseline.
                continue;
            };
            let previous = stats_last.insert(
                DeltaKey {
                    kind: kind_byte,
                    uplink,
                    key: key.to_string(),
                },
                stat.value,
            );
            let last = match previous {
                Some(previous) if stat.value >= previous => previous,
                // Unseen or backward counter counts from zero (3x-ui).
                _ => 0,
            };
            if baseline_pass {
                continue;
            }
            let value = stat.value - last;
            if value > 0 {
                // Count any family and any direction: outbound counters are
                // billed even though they have no live speed display.
                out.changed = true;
            }
            match kind {
                "inbound" => {
                    if value > 0 {
                        let slot = if uplink {
                            &mut out.inbound_up
                        } else {
                            &mut out.inbound_down
                        };
                        *slot.entry(key.to_string()).or_insert(0) += value;
                    }
                }
                // Outbound tags have no live display: the outbounds page reads
                // stored totals, not per-poll speeds.
                "outbound" => {}
                _ => {
                    // Map the per-attachment identity back to the panel email;
                    // configs written outside the panel meter the bare email,
                    // accepted whenever it is a live client (online view does
                    // the same).
                    let Some(email) = email_by_identity
                        .get(key)
                        .cloned()
                        .or_else(|| client_emails.contains(key).then(|| key.to_string()))
                    else {
                        continue;
                    };
                    if value > 0 {
                        let slot = if uplink {
                            &mut out.client_up
                        } else {
                            &mut out.client_down
                        };
                        *slot.entry(email).or_insert(0) += value;
                    }
                }
            }
        }
    }

    let failures = families.iter().any(|family| family.error.is_some());
    let live: usize = families
        .iter()
        .filter(|family| family.error.is_none())
        .map(|family| family.stats.len())
        .sum();
    if !failures && live > 0 && stats_last.len() > 2 * live {
        let live_keys: HashSet<DeltaKey> = families
            .iter()
            .filter(|family| family.error.is_none())
            .flat_map(|family| {
                family.stats.iter().filter_map(|stat| {
                    parse_stat(&stat.name, family.kind()).map(|(key, uplink)| DeltaKey {
                        kind: family.kind().as_bytes()[0],
                        uplink,
                        key: key.to_string(),
                    })
                })
            })
            .collect();
        stats_last.retain(|key, _| live_keys.contains(key));
    }
    out
}

// The generated config meters each (inbound, client) attachment under its own
// identity (`<inbound id>:<email>`). These maps turn those identities back
// into the panel email and the inbound tag it belongs to.
pub(super) fn identity_maps(
    clients: &[Client],
    inbounds: &[Inbound],
    associations: &HashMap<i64, Vec<i64>>,
) -> (HashMap<String, String>, HashMap<String, String>) {
    let tags: HashMap<i64, &str> = inbounds
        .iter()
        .map(|inbound| (inbound.id, inbound.tag.as_str()))
        .collect();
    let mut email_by_identity = HashMap::new();
    let mut tag_by_identity = HashMap::new();
    for client in clients {
        let ids = associations
            .get(&client.id)
            .cloned()
            .unwrap_or_else(|| vec![client.inbound_id]);
        for id in ids {
            let Some(tag) = tags.get(&id) else {
                continue;
            };
            let identity = stat_email(id, &client.email);
            email_by_identity.insert(identity.clone(), client.email.clone());
            tag_by_identity.insert(identity, (*tag).to_string());
        }
    }
    (email_by_identity, tag_by_identity)
}

pub(super) fn decode_online_users(
    users: &[crate::xray::OnlineUser],
    email_by_identity: &HashMap<String, String>,
    tag_by_identity: &HashMap<String, String>,
    client_emails: &HashSet<String>,
) -> OnlineSnapshot {
    let mut emails = HashSet::new();
    let mut ips: HashMap<String, HashMap<String, crate::xray::stats::OnlineIp>> = HashMap::new();
    let mut inbounds: HashMap<String, HashSet<String>> = HashMap::new();
    for user in users {
        // Only identities that map back to a live client may enter the online
        // set. A fallback to the raw email used to admit deleted users and
        // stale stat identities, inflating the dashboard and the IP counts;
        // the raw form is still accepted when it is a real client email
        // (configs written outside the panel).
        let email = match email_by_identity.get(&user.email) {
            Some(email) => email.clone(),
            None if client_emails.contains(&user.email) => user.email.clone(),
            None => {
                tracing::debug!(identity = %user.email, "ignoring unknown online identity");
                continue;
            }
        };
        emails.insert(email.clone());
        for ip in &user.ips {
            ips.entry(email.clone())
                .or_default()
                .insert(ip.ip.clone(), ip.clone());
        }
        if let Some(tag) = tag_by_identity.get(&user.email) {
            inbounds.entry(email).or_default().insert(tag.clone());
        }
    }
    OnlineSnapshot {
        emails,
        ips: ips
            .into_iter()
            .map(|(email, by_ip)| (email, by_ip.into_values().collect()))
            .collect(),
        inbounds: inbounds
            .into_iter()
            .map(|(email, tags)| (email, tags.into_iter().collect()))
            .collect(),
    }
}

// Per-attachment samples for one client. Xray meters each normal attachment
// under `<inbound id>:<email>`; MASQUE rejects that identity and uses the raw
// email instead, so it is looked up once and attributed to one MASQUE
// attachment. Without that split a client on both inbound kinds lost the
// MASQUE counter whenever the other attachment reported first.
pub(super) fn client_samples(
    email: &str,
    inbound_ids: &[i64],
    masque_inbounds: &HashSet<i64>,
    user_stats: &HashMap<String, (Option<i64>, Option<i64>)>,
) -> Vec<AttachmentSample> {
    let mut samples = Vec::with_capacity(inbound_ids.len());
    let mut masque_inbound: Option<i64> = None;
    for inbound_id in inbound_ids {
        if masque_inbounds.contains(inbound_id) {
            masque_inbound.get_or_insert(*inbound_id);
            continue;
        }
        let identity = stat_email(*inbound_id, email);
        if let Some(&(up, down)) = user_stats.get(&identity) {
            samples.push(AttachmentSample {
                inbound_id: *inbound_id,
                up,
                down,
            });
        }
    }
    if let Some(inbound_id) = masque_inbound {
        if let Some(&(up, down)) = user_stats.get(email) {
            samples.push(AttachmentSample {
                inbound_id,
                up,
                down,
            });
        }
    }
    samples
}

// Raw counters per stat identity: identity -> (uplink, downlink). A direction
// is `None` when xray did not return it; that must not be coerced to zero.
pub(super) fn parse_user_stats<'a>(
    stats: impl Iterator<Item = &'a crate::xray::stats::proto::Stat>,
) -> HashMap<String, (Option<i64>, Option<i64>)> {
    let mut out: HashMap<String, (Option<i64>, Option<i64>)> = HashMap::new();
    for stat in stats {
        let Some((key, uplink)) = parse_stat(&stat.name, "user") else {
            continue;
        };
        let entry = out.entry(key.to_string()).or_insert((None, None));
        if uplink {
            entry.0 = Some(stat.value);
        } else {
            entry.1 = Some(stat.value);
        }
    }
    out
}

// Idle-but-connected clients never write traffic, so persist their heartbeat
// separately; active clients already wrote `now` in apply_tick. One batched

// Union of the connection-based online users and the emails whose counters
// moved this poll, then age everything past the grace window, mirroring
// 3x-ui GetOnlineUsers + traffic deltas.
pub(super) async fn refresh_online(
    state: &AppState,
    now: i64,
    grace: i64,
    api: Option<&OnlineSnapshot>,
    moved_emails: &HashSet<String>,
) -> HashSet<String> {
    let online = {
        let mut seen = state.online_last_seen.lock().await;
        fold_online_signals(
            &mut seen,
            now,
            grace,
            api.map(|snapshot| &snapshot.emails),
            moved_emails,
        )
    };

    let mut snapshot = state.online_clients.lock().await;
    snapshot.clear();
    for email in &online {
        let (ips, inbounds) = api
            .map(|api| {
                (
                    api.ips.get(email).cloned().unwrap_or_default(),
                    api.inbounds.get(email).cloned().unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        snapshot.insert(
            email.clone(),
            crate::xray::OnlineUser {
                email: email.clone(),
                ips,
                inbounds,
            },
        );
    }
    online
}

pub(super) fn fold_online_signals(
    seen: &mut HashMap<String, i64>,
    now: i64,
    grace: i64,
    api_emails: Option<&HashSet<String>>,
    moved_emails: &HashSet<String>,
) -> HashSet<String> {
    for email in moved_emails {
        seen.insert(email.clone(), now);
    }
    if let Some(api_emails) = api_emails {
        for email in api_emails {
            seen.insert(email.clone(), now);
        }
    }
    // Half-open window, like 3x-ui's `now-ts < grace`: a client idle for
    // exactly the grace period is offline.
    seen.retain(|_, seen_at| now.saturating_sub(*seen_at) < grace);
    seen.keys().cloned().collect()
}

pub(super) async fn refresh_active_inbounds(
    state: &AppState,
    now: i64,
    grace: i64,
    moved_tags: &[String],
) {
    let mut active = state.active_inbound_last_seen.lock().await;
    for tag in moved_tags {
        active.insert(tag.clone(), now);
    }
    active.retain(|_, seen_at| now.saturating_sub(*seen_at) < grace);
    *state.active_inbounds.lock().await = active.keys().cloned().collect();
}

// Native speed snapshot. The server has already divided this window's bytes
// by the measured interval, so the browser only renders `up`/`down`; it never
// needs the poll length or a delta/divisor protocol.
#[derive(Serialize)]
struct TrafficFrame<'a, 'b> {
    #[serde(rename = "type")]
    pub(super) kind: &'static str,
    payload: TrafficPayload<'a, 'b>,
    time: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrafficPayload<'a, 'b> {
    /// Inbound tag -> bytes/second.
    pub(super) inbounds: &'a HashMap<String, SpeedSample>,
    /// Client email -> bytes/second.
    clients: &'a HashMap<String, SpeedSample>,
    online_clients: &'a [&'a String],
    online_by_guid: HashMap<&'static str, &'a [&'a String]>,
    active_inbounds: HashMap<&'static str, &'b [String]>,
    last_online_map: &'a HashMap<&'a str, i64>,
    interval_ms: u64,
    /// How long the browser may keep this snapshot before clearing it.
    ttl_ms: u64,
}

/// Encode one speed snapshot. Splitting this out keeps the frame shape
/// testable without an `AppState`.
pub(super) fn encode_traffic_frame<'a>(
    interval_ms: u64,
    speeds: &'a TrafficSpeeds,
    online: &'a [&'a String],
    active: &[String],
    last_online: &'a HashMap<&'a str, i64>,
) -> Option<String> {
    let ttl_ms = interval_ms
        .saturating_mul(2)
        .saturating_add(1000)
        .clamp(3_000, 120_000);
    let frame = TrafficFrame {
        kind: "traffic",
        payload: TrafficPayload {
            inbounds: &speeds.inbounds,
            clients: &speeds.clients,
            online_clients: online,
            online_by_guid: HashMap::from([("", online)]),
            active_inbounds: HashMap::from([("", active)]),
            last_online_map: last_online,
            interval_ms,
            ttl_ms,
        },
        time: chrono::Utc::now().timestamp_millis(),
    };
    serde_json::to_string(&frame).ok()
}

/// Push the current rates to every panel page that asked for them. Called only
/// while `watching`; without a subscriber the job does not compute or encode
/// this frame at all.
pub(super) async fn broadcast_traffic<'a>(
    state: &AppState,
    interval_ms: u64,
    speeds: &'a TrafficSpeeds,
    online_emails: &HashSet<String>,
    clients: &'a [Client],
    now: i64,
) {
    if state.ws_events.receiver_count() == 0 {
        return;
    }
    let online: Vec<&String> = online_emails.iter().collect();
    let active = state.active_inbounds.lock().await.clone();
    // Only clients seen online this tick need a fresh timestamp; the browser
    // merges the map, and the REST endpoint returns milliseconds, so keep the
    // same unit here or the inbound info modal renders a 1970 timestamp.
    let last_online: HashMap<&str, i64> = clients
        .iter()
        .filter(|client| online_emails.contains(&client.email))
        .map(|client| (client.email.as_str(), now.saturating_mul(1000)))
        .collect();
    let Some(message) = encode_traffic_frame(interval_ms, speeds, &online, &active, &last_online)
    else {
        return;
    };
    // Err only means nobody is connected; the next tick tries again.
    let _ = state.ws_events.send(message);
}

pub(super) fn speed_sample(up: i64, down: i64, elapsed_ms: i64) -> Option<SpeedSample> {
    if elapsed_ms <= 0 {
        return None;
    }
    let rate = |delta: i64| -> i64 {
        if delta <= 0 {
            0
        } else {
            delta.saturating_mul(1000) / elapsed_ms
        }
    };
    let sample = SpeedSample {
        up: rate(up),
        down: rate(down),
    };
    (sample.up > 0 || sample.down > 0).then_some(sample)
}

// One inbound/outbound tag reports uplink and downlink independently. A
// missing or invalid direction keeps its old baseline while the other one is
// still billed, so a transiently absent stat cannot later be billed twice.
pub(super) fn direction_deltas(
    up: Option<i64>,
    down: Option<i64>,
    last_up: i64,
    last_down: i64,
) -> (i64, i64, i64, i64) {
    let (delta_up, next_up) = counter_delta(up, last_up).unwrap_or((0, last_up));
    let (delta_down, next_down) = counter_delta(down, last_down).unwrap_or((0, last_down));
    (delta_up, delta_down, next_up, next_down)
}

pub(super) fn parse_stat<'a>(name: &'a str, kind: &str) -> Option<(&'a str, bool)> {
    let mut parts = name.split(">>>");
    if parts.next()? != kind {
        return None;
    }
    let key = parts.next()?;
    if parts.next()? != "traffic" {
        return None;
    }
    let direction = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    match direction {
        "uplink" => Some((key, true)),
        "downlink" => Some((key, false)),
        _ => None,
    }
}
