use super::*;

#[test]
fn speed_divides_the_delta_by_the_real_sample_interval() {
    assert_eq!(
        speed_sample(1_000, 2_000, 5_000),
        Some(SpeedSample { up: 200, down: 400 })
    );
    // A delayed tick spans a longer window, so the same bytes are a lower
    // rate rather than the old fixed-divisor inflation.
    assert_eq!(
        speed_sample(1_000, 0, 10_000),
        Some(SpeedSample { up: 100, down: 0 })
    );
    // Idle or unmeasured windows produce no entry, which clears the UI.
    assert_eq!(speed_sample(0, 0, 5_000), None);
    assert_eq!(speed_sample(100, 100, 0), None);
}

#[test]
fn speed_frame_carries_absolute_rates_and_a_ttl() {
    let mut speeds = TrafficSpeeds::default();
    speeds.inbounds.insert(
        "in-a".into(),
        SpeedSample {
            up: 1_500,
            down: 3_000,
        },
    );
    speeds.clients.insert(
        "alice".into(),
        SpeedSample {
            up: 700,
            down: 1_400,
        },
    );
    let alice = "alice".to_string();
    let online = [&alice];
    let active = vec!["in-a".to_string()];
    let last_online = HashMap::from([("alice", 1_700_000_000_000)]);
    let frame = encode_traffic_frame(1_000, &speeds, &online, &active, &last_online)
        .expect("frame encodes");
    let value: serde_json::Value = serde_json::from_str(&frame).unwrap();
    // The browser renders these numbers directly: bytes/second, no delta
    // and no divisor field.
    assert_eq!(value["payload"]["inbounds"]["in-a"]["up"], 1_500);
    assert_eq!(value["payload"]["inbounds"]["in-a"]["down"], 3_000);
    assert_eq!(value["payload"]["clients"]["alice"]["up"], 700);
    assert_eq!(value["payload"]["intervalMs"], 1_000);
    assert_eq!(value["payload"]["ttlMs"], 3_000);
    assert!(value["payload"].get("traffics").is_none());
    assert!(value["payload"].get("clientTrafficIntervalMs").is_none());
}

#[test]
fn speed_frame_ttl_scales_with_a_slow_display_cadence() {
    let speeds = TrafficSpeeds::default();
    let online: [&String; 0] = [];
    let frame = encode_traffic_frame(5_000, &speeds, &online, &[], &HashMap::new()).unwrap();
    let value: serde_json::Value = serde_json::from_str(&frame).unwrap();
    assert_eq!(value["payload"]["ttlMs"], 11_000);
}

#[test]
fn grace_scales_with_poll_and_never_undercuts_xui() {
    // 3x-ui's 5s poll uses a 20s window.
    assert_eq!(online_grace_secs(5), 20);
    assert_eq!(online_grace_secs(10), 20);
    assert_eq!(online_grace_secs(30), 60);
    // A slow poll stays capped: 2×300s would keep ghosts for 10 minutes.
    assert_eq!(online_grace_secs(300), 60);
}

#[test]
fn online_window_unions_live_connections_and_traffic_movers() {
    let moved = HashSet::from(["burst".to_string()]);
    let mut seen = HashMap::new();
    let api = HashSet::from(["idle".to_string()]);
    let online = fold_online_signals(&mut seen, 1_000, 20, Some(&api), &moved);
    assert_eq!(
        online,
        HashSet::from(["burst".to_string(), "idle".to_string()])
    );
}

#[test]
fn online_window_drops_disconnects_after_grace_like_xui() {
    let no_moved = HashSet::new();
    let mut seen = HashMap::from([("old".to_string(), 980)]);
    // Idle exactly `grace` seconds: half-open window means offline.
    let api: HashSet<String> = HashSet::new();
    let online = fold_online_signals(&mut seen, 1_000, 20, Some(&api), &no_moved);
    assert!(online.is_empty());
    assert!(!seen.contains_key("old"));

    // One second inside the window: still online.
    let mut seen = HashMap::from([("edge".to_string(), 981)]);
    let online = fold_online_signals(&mut seen, 1_000, 20, Some(&api), &no_moved);
    assert_eq!(online, HashSet::from(["edge".to_string()]));
}

#[test]
fn user_stats_keep_each_attachment_separate() {
    use crate::xray::stats::proto::Stat;

    let stats = [
        Stat {
            name: "user>>>1:alice>>>traffic>>>uplink".into(),
            value: 10,
        },
        Stat {
            name: "user>>>1:alice>>>traffic>>>downlink".into(),
            value: 20,
        },
        Stat {
            name: "user>>>2:alice>>>traffic>>>uplink".into(),
            value: 5,
        },
        Stat {
            name: "user>>>bob>>>traffic>>>downlink".into(),
            value: 3,
        },
    ];
    let parsed = parse_user_stats(stats.iter());
    assert_eq!(parsed.get("1:alice"), Some(&(Some(10), Some(20))));
    // Downlink was not reported for this attachment: None, not zero.
    assert_eq!(parsed.get("2:alice"), Some(&(Some(5), None)));
    assert_eq!(parsed.get("bob"), Some(&(None, Some(3))));
}

#[test]
fn masque_bare_email_counter_survives_a_normal_attachment() {
    let user_stats = HashMap::from([
        ("1:alice".to_string(), (Some(10_i64), Some(20_i64))),
        ("alice".to_string(), (Some(7_i64), Some(3_i64))),
    ]);
    let masque = HashSet::from([9_i64]);
    let samples = client_samples("alice", &[1, 9], &masque, &user_stats);

    assert_eq!(samples.len(), 2);
    assert_eq!(
        (samples[0].inbound_id, samples[0].up, samples[0].down),
        (1, Some(10), Some(20))
    );
    assert_eq!(
        (samples[1].inbound_id, samples[1].up, samples[1].down),
        (9, Some(7), Some(3))
    );

    // Two MASQUE attachments share one bare-email counter, so it must be
    // billed once, not once per attachment.
    let samples = client_samples("alice", &[9, 10], &HashSet::from([9, 10]), &user_stats);
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].inbound_id, 9);
}

#[test]
fn online_identities_map_to_email_and_inbound_tags() {
    use crate::xray::stats::OnlineIp;
    use crate::xray::OnlineUser;

    let email_by_identity = HashMap::from([
        ("1:alice".to_string(), "alice".to_string()),
        ("2:alice".to_string(), "alice".to_string()),
    ]);
    let tag_by_identity = HashMap::from([
        ("1:alice".to_string(), "in-a".to_string()),
        ("2:alice".to_string(), "in-b".to_string()),
    ]);
    let users = vec![
        OnlineUser {
            email: "1:alice".into(),
            ips: vec![OnlineIp {
                ip: "1.2.3.4".into(),
                last_seen: 1,
            }],
            inbounds: Vec::new(),
        },
        OnlineUser {
            email: "2:alice".into(),
            ips: vec![
                OnlineIp {
                    ip: "1.2.3.4".into(),
                    last_seen: 2,
                },
                OnlineIp {
                    ip: "5.6.7.8".into(),
                    last_seen: 2,
                },
            ],
            inbounds: Vec::new(),
        },
    ];
    let client_emails = HashSet::from(["alice".to_string()]);
    let snapshot =
        decode_online_users(&users, &email_by_identity, &tag_by_identity, &client_emails);
    assert_eq!(snapshot.emails, HashSet::from(["alice".to_string()]));
    assert_eq!(snapshot.ips["alice"].len(), 2, "IPs are deduped");
    let mut tags = snapshot.inbounds["alice"].clone();
    tags.sort();
    assert_eq!(tags, vec!["in-a".to_string(), "in-b".to_string()]);
}

#[test]
fn unknown_online_identities_are_ignored() {
    use crate::xray::stats::OnlineIp;
    use crate::xray::OnlineUser;

    let email_by_identity = HashMap::from([("1:alice".to_string(), "alice".to_string())]);
    let tag_by_identity = HashMap::new();
    let users = vec![
        OnlineUser {
            email: "1:alice".into(),
            ips: Vec::new(),
            inbounds: Vec::new(),
        },
        // Deleted client / stale identity from the running core.
        OnlineUser {
            email: "999:ghost".into(),
            ips: vec![OnlineIp {
                ip: "6.6.6.6".into(),
                last_seen: 1,
            }],
            inbounds: Vec::new(),
        },
        // A plain email that still exists in the panel is accepted.
        OnlineUser {
            email: "bob".into(),
            ips: Vec::new(),
            inbounds: Vec::new(),
        },
    ];
    let client_emails = HashSet::from(["alice".to_string(), "bob".to_string()]);
    let snapshot =
        decode_online_users(&users, &email_by_identity, &tag_by_identity, &client_emails);
    assert_eq!(
        snapshot.emails,
        HashSet::from(["alice".to_string(), "bob".to_string()])
    );
    assert!(!snapshot.ips.contains_key("ghost"));
}

#[test]
fn expiry_handles_milliseconds_and_legacy_seconds() {
    let now = 1_700_000_000;
    assert!(expired_at(1_699_999_999, now));
    assert!(expired_at(1_699_999_999_000, now));
    assert!(!expired_at(1_700_000_001, now));
    assert!(!expired_at(1_700_000_001_000, now));
    assert!(!expired_at(0, now));
    assert!(!expired_at(-86_400_000, now));
}

#[test]
fn missing_or_invalid_directions_keep_their_baselines() {
    // Downlink moved, uplink was not reported: only down is billed.
    assert_eq!(
        direction_deltas(None, Some(260), 100, 200),
        (0, 60, 100, 260)
    );
    // The mirror case: a missing downlink must not reset last_down.
    assert_eq!(
        direction_deltas(Some(150), None, 100, 200),
        (50, 0, 150, 200)
    );
    assert_eq!(direction_deltas(None, None, 100, 200), (0, 0, 100, 200));
    // Negative samples are treated like missing ones.
    assert_eq!(
        direction_deltas(Some(-1), Some(0), 100, 200),
        (0, 0, 100, 0)
    );
}

#[test]
fn parses_user_and_inbound_stats_only() {
    assert_eq!(
        parse_stat("user>>>a@b>>>traffic>>>uplink", "user"),
        Some(("a@b", true))
    );
    assert_eq!(
        parse_stat("inbound>>>in-443>>>traffic>>>downlink", "inbound"),
        Some(("in-443", false))
    );
    assert_eq!(parse_stat("user>>>a@b>>>traffic>>>uplink", "inbound"), None);
    assert_eq!(parse_stat("garbage", "user"), None);
}

use crate::xray::stats::{FAMILY_INBOUND, FAMILY_USER};

fn family(family: &'static str, stats: Vec<(&str, i64)>) -> FamilyStats {
    FamilyStats {
        family,
        stats: stats
            .into_iter()
            .map(|(name, value)| crate::xray::stats::proto::Stat {
                name: name.into(),
                value,
            })
            .collect(),
        error: None,
    }
}

fn empty_maps() -> (HashMap<String, String>, HashSet<String>) {
    (HashMap::new(), HashSet::new())
}

#[test]
fn first_pass_records_baselines_only_like_xui() {
    let mut stats_last = HashMap::new();
    let mut baselined = HashSet::new();
    let (email_by_identity, client_emails) = empty_maps();
    let families = vec![family(
        FAMILY_INBOUND,
        vec![("inbound>>>in-a>>>traffic>>>uplink", 100)],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    // Counters may already hold unattributable traffic: no deltas.
    assert!(display.inbound_up.is_empty());
    assert!(!display.changed);
    assert!(baselined.contains(&FAMILY_INBOUND));
    assert_eq!(stats_last.len(), 1);

    // The next sample against those baselines shows the delta.
    let families = vec![family(
        FAMILY_INBOUND,
        vec![("inbound>>>in-a>>>traffic>>>uplink", 160)],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(display.inbound_up.get("in-a"), Some(&60));
    assert!(display.changed);
}

#[test]
fn outbound_only_traffic_still_marks_the_billing_window_dirty() {
    let mut stats_last = HashMap::new();
    let mut baselined = HashSet::new();
    let (email_by_identity, client_emails) = empty_maps();
    // Outbounds have no live speed display, but their counters still drive
    // the stored outbound totals. A poll where only an outbound moved must
    // reach the billing writer.
    let families = vec![family(
        crate::xray::stats::FAMILY_OUTBOUND,
        vec![("outbound>>>direct>>>traffic>>>uplink", 100)],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert!(!display.changed);

    let families = vec![family(
        crate::xray::stats::FAMILY_OUTBOUND,
        vec![("outbound>>>direct>>>traffic>>>uplink", 140)],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert!(display.changed);
    assert!(display.inbound_up.is_empty());
    assert!(display.client_up.is_empty());

    // No movement: the idle fast path stays enabled.
    let families = vec![family(
        crate::xray::stats::FAMILY_OUTBOUND,
        vec![("outbound>>>direct>>>traffic>>>uplink", 140)],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert!(!display.changed);
}

#[test]
fn unseen_and_backward_counters_count_from_zero_like_xui() {
    let mut stats_last = HashMap::new();
    let mut baselined = HashSet::new();
    let (email_by_identity, client_emails) = empty_maps();
    let families = vec![family(
        FAMILY_INBOUND,
        vec![("inbound>>>in-a>>>traffic>>>uplink", 100)],
    )];
    display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );

    // A counter created by a user's first use has no baseline: it counts
    // from zero, so nothing is dropped for a whole poll.
    let families = vec![family(
        FAMILY_INBOUND,
        vec![
            ("inbound>>>in-a>>>traffic>>>uplink", 150),
            ("inbound>>>in-b>>>traffic>>>uplink", 40),
        ],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(display.inbound_up.get("in-a"), Some(&50));
    assert_eq!(display.inbound_up.get("in-b"), Some(&40));

    // A counter that moved backwards (core restart without an epoch
    // event) also counts from zero instead of dropping the traffic.
    let families = vec![family(
        FAMILY_INBOUND,
        vec![("inbound>>>in-a>>>traffic>>>uplink", 10)],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(display.inbound_up.get("in-a"), Some(&10));
}

#[test]
fn failed_family_keeps_baselines_and_the_next_success_spans_the_gap() {
    let mut stats_last = HashMap::new();
    let mut baselined = HashSet::new();
    let email_by_identity = HashMap::from([("1:alice".to_string(), "alice".to_string())]);
    let client_emails = HashSet::from(["alice".to_string()]);

    let families = vec![family(
        FAMILY_USER,
        vec![("user>>>1:alice>>>traffic>>>uplink", 100)],
    )];
    display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );

    // The user family fails for one poll: nothing displayed for it, no
    // baseline touched for that family.
    let failed = FamilyStats {
        family: FAMILY_USER,
        stats: Vec::new(),
        error: Some("boom".into()),
    };
    let display = display_deltas(
        &[failed],
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert!(display.client_up.is_empty());

    // Recovering: the delta spans the failed gap (30), rather than
    // recounting the whole counter (130) because the family baseline was
    // dropped.
    let families = vec![family(
        FAMILY_USER,
        vec![("user>>>1:alice>>>traffic>>>uplink", 130)],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(display.client_up.get("alice"), Some(&30));
}

#[test]
fn display_client_deltas_collapse_identities_into_the_panel_email() {
    let mut stats_last = HashMap::new();
    let mut baselined = HashSet::new();
    let email_by_identity = HashMap::from([("1:alice".to_string(), "alice".to_string())]);
    // A bare-email counter (config written outside the panel) is accepted
    // like the online view does.
    let client_emails = HashSet::from(["alice".to_string(), "bob".to_string()]);

    let families = vec![family(
        FAMILY_USER,
        vec![
            ("user>>>1:alice>>>traffic>>>uplink", 60),
            ("user>>>bob>>>traffic>>>downlink", 20),
            // Not a panel client's counter: nothing to display it under.
            ("user>>>ghost>>>traffic>>>uplink", 500),
        ],
    )];
    display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );

    let families = vec![family(
        FAMILY_USER,
        vec![
            ("user>>>1:alice>>>traffic>>>uplink", 80),
            ("user>>>bob>>>traffic>>>downlink", 35),
            ("user>>>ghost>>>traffic>>>uplink", 600),
        ],
    )];
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(display.client_up.get("alice"), Some(&20));
    assert_eq!(display.client_down.get("bob"), Some(&15));
    assert!(!display.client_up.contains_key("ghost"));
}

#[test]
fn drifted_baselines_are_pruned_but_never_after_a_failure() {
    let mut stats_last = HashMap::new();
    let mut baselined = HashSet::new();
    let (email_by_identity, client_emails) = empty_maps();

    let families = vec![family(
        FAMILY_INBOUND,
        vec![("inbound>>>in-a>>>traffic>>>uplink", 100)],
    )];
    display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    // Simulate deleted clients whose baselines linger in the map.
    let stale = DeltaKey {
        kind: b'u',
        uplink: true,
        key: "9:ghost".into(),
    };
    stats_last.insert(stale.clone(), 7);
    assert_eq!(stats_last.len(), 2);
    // 2 live entries > 2x1 live stat: no prune yet.
    display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(stats_last.len(), 2);
    // One more stale key tips it over 2x the live set.
    stats_last.insert(
        DeltaKey {
            kind: b'u',
            uplink: false,
            key: "9:ghost".into(),
        },
        8,
    );
    let display = display_deltas(
        &families,
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(stats_last.len(), 1);
    assert!(
        display.inbound_up.is_empty(),
        "equal counters mean no delta"
    );
    assert!(stats_last.contains_key(&DeltaKey {
        kind: b'i',
        uplink: true,
        key: "in-a".into()
    }));

    // With any family failure the map is not rebuilt: missing stats are
    // not deleted ones.
    let failed = FamilyStats {
        family: FAMILY_USER,
        stats: Vec::new(),
        error: Some("boom".into()),
    };
    stats_last.insert(stale, 7);
    display_deltas(
        &[failed],
        &mut stats_last,
        &mut baselined,
        &email_by_identity,
        &client_emails,
    );
    assert_eq!(stats_last.len(), 2);
}

fn billing_sample(now: i64) -> BillingSample {
    BillingSample {
        epoch: 0,
        now,
        online_ip_counts: HashMap::new(),
        user_stats: HashMap::new(),
        inbound_up: HashMap::new(),
        inbound_down: HashMap::new(),
        outbound_up: HashMap::new(),
        outbound_down: HashMap::new(),
        moved_emails: HashSet::new(),
        online_emails: HashSet::new(),
        counters_changed: true,
        restart_on_client_disable: true,
    }
}

#[tokio::test]
async fn billing_slot_keeps_only_the_newest_sample() {
    let sink = BillingSink::new();
    let mut dirty = billing_sample(1);
    dirty.counters_changed = true;
    let mut idle = billing_sample(2);
    idle.counters_changed = false;
    sink.push(dirty).await;
    sink.push(idle).await;
    // The writer was still busy applying an earlier round: the stale raw
    // sample is replaced, not queued. Raw counters subsume older ones,
    // so coalescing bills nothing twice and drops nothing.
    let sample = sink.next().await;
    assert_eq!(sample.now, 2);
    // The newer sample saw no movement, but the replaced one did: the
    // writer must still enter the billing path for the bytes it carried.
    assert!(sample.counters_changed);
}

#[tokio::test]
async fn billing_slot_wakes_a_waiter() {
    let sink = BillingSink::new();
    let waiter = {
        let sink = sink.clone();
        tokio::spawn(async move { sink.next().await.now })
    };
    // Works whether the waiter parked before or after this push: the
    // notification stores a permit, and `next` arms it before checking.
    sink.push(billing_sample(7)).await;
    assert_eq!(waiter.await.unwrap(), 7);
}

#[tokio::test]
async fn outbound_quota_disables_when_either_uplink_or_downlink_reaches_total() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();

    // 2026-12-15 12:00:00 +08:00
    let dec_ts = 1_797_307_200;
    let dec_month = crate::traffic::month_key(dec_ts);
    db::outbounds::set_total(&pool, "up-hit", 1_000, &dec_month)
        .await
        .unwrap();
    db::outbounds::set_total(&pool, "down-hit", 1_000, &dec_month)
        .await
        .unwrap();
    db::outbounds::set_total(&pool, "under-each", 1_000, &dec_month)
        .await
        .unwrap();

    let up = HashMap::from([
        ("up-hit".to_string(), 1_000),
        ("down-hit".to_string(), 200),
        ("under-each".to_string(), 600),
    ]);
    let down = HashMap::from([
        ("up-hit".to_string(), 100),
        ("down-hit".to_string(), 1_200),
        ("under-each".to_string(), 600),
    ]);

    let outcome = billing::enforce_outbound_traffic(&pool, dec_ts, true, &up, &down)
        .await
        .unwrap();
    let tags: Vec<&str> = outcome
        .disabled
        .iter()
        .map(|item| item.tag.as_str())
        .collect();
    assert_eq!(tags, vec!["down-hit", "up-hit"]);
    assert!(outcome.restored.is_empty());

    // Sum is 1200 >= 1000, but neither uplink nor downlink reached 1000.
    let under = db::outbounds::get(&pool, "under-each")
        .await
        .unwrap()
        .unwrap();
    assert!(under.enabled && !under.quota_disabled);
    let up_hit = db::outbounds::get(&pool, "up-hit").await.unwrap().unwrap();
    assert!(!up_hit.enabled && up_hit.quota_disabled);
    let down_hit = db::outbounds::get(&pool, "down-hit")
        .await
        .unwrap()
        .unwrap();
    assert!(!down_hit.enabled && down_hit.quota_disabled);

    // Subsequent ticks in the same month must not notify again for already-disabled outbounds.
    let second = billing::enforce_outbound_traffic(
        &pool,
        dec_ts + 60,
        false,
        &HashMap::new(),
        &HashMap::new(),
    )
    .await
    .unwrap();
    assert!(second.disabled.is_empty());
    assert!(second.restored.is_empty());
}

#[tokio::test]
async fn outbound_monthly_reset_clears_traffic_and_restores_only_quota_disabled() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();

    // 2026-12-31 23:59:59 +08:00 and 2027-01-01 00:00:00 +08:00.
    let dec_end = 1_798_732_799;
    let jan_start = 1_798_732_800;
    let dec_month = crate::traffic::month_key(dec_end);
    assert_eq!(dec_month, "2026-12");
    assert_eq!(crate::traffic::month_key(jan_start), "2027-01");

    db::outbounds::set_total(&pool, "auto-off", 1_000, &dec_month)
        .await
        .unwrap();
    db::outbounds::set_total(&pool, "manual-off", 1_000, &dec_month)
        .await
        .unwrap();
    db::outbounds::set_enable(&pool, "manual-off", false, false)
        .await
        .unwrap();
    db::outbounds::upsert_traffic(&pool, "unlimited", 5_000, 6_000, 5_000, 6_000, dec_end)
        .await
        .unwrap();

    // Exceed auto-off in December; manual-off stays manually disabled.
    let dec_up = HashMap::from([
        ("auto-off".to_string(), 1_200),
        ("manual-off".to_string(), 500),
    ]);
    let dec_down = HashMap::from([("auto-off".to_string(), 100)]);
    let dec_outcome = billing::enforce_outbound_traffic(&pool, dec_end, true, &dec_up, &dec_down)
        .await
        .unwrap();
    assert_eq!(dec_outcome.disabled.len(), 1);
    assert_eq!(dec_outcome.disabled[0].tag, "auto-off");

    // Roll into January with 50 new bytes on auto-off (counter 1200 -> 1250).
    let jan_up = HashMap::from([("auto-off".to_string(), 1_250)]);
    let jan_down = HashMap::from([("auto-off".to_string(), 100)]);
    let jan_outcome = billing::enforce_outbound_traffic(&pool, jan_start, true, &jan_up, &jan_down)
        .await
        .unwrap();

    assert_eq!(jan_outcome.restored, vec!["auto-off"]);
    assert!(jan_outcome.disabled.is_empty());

    let auto_off = db::outbounds::get(&pool, "auto-off")
        .await
        .unwrap()
        .unwrap();
    assert!(auto_off.enabled);
    assert!(!auto_off.quota_disabled);
    assert_eq!(auto_off.reset_month, "2027-01");
    assert_eq!(auto_off.up, 50);
    assert_eq!(auto_off.down, 0);

    // Manually disabled outbound resets traffic but stays disabled.
    let manual_off = db::outbounds::get(&pool, "manual-off")
        .await
        .unwrap()
        .unwrap();
    assert!(!manual_off.enabled);
    assert!(!manual_off.quota_disabled);
    assert_eq!(manual_off.up, 0);
    assert_eq!(manual_off.reset_month, "2027-01");

    // Unlimited outbound resets current-month counters on rollover too, while
    // December traffic remains intact in outbound_traffic_monthly.
    let unlimited = db::outbounds::get(&pool, "unlimited")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unlimited.up, 0);
    assert_eq!(unlimited.down, 0);
    assert_eq!(unlimited.reset_month, "2027-01");

    let months = db::outbounds::list_months(&pool).await.unwrap();
    assert_eq!(months, vec!["2027-01", "2026-12"]);

    let dec_map = db::outbounds::list_traffic_for_month(&pool, "2026-12")
        .await
        .unwrap();
    assert_eq!(dec_map.get("auto-off"), Some(&(1_200, 100)));
    assert_eq!(dec_map.get("unlimited"), Some(&(5_000, 6_000)));

    let auto_history = db::outbounds::monthly_for_tag(&pool, "auto-off")
        .await
        .unwrap();
    assert_eq!(auto_history.len(), 2);
    assert_eq!(auto_history[0].month, "2027-01");
    assert_eq!((auto_history[0].up, auto_history[0].down), (50, 0));
    assert_eq!(auto_history[1].month, "2026-12");
    assert_eq!((auto_history[1].up, auto_history[1].down), (1_200, 100));
}
