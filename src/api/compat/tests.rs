use super::{clients::*, inbounds::*, server::*, xray::*, *};
use crate::db::models::Inbound;

fn sample(protocol: &str, settings: Value, stream: Value, enable: bool) -> Inbound {
    Inbound {
        id: 1,
        user_id: 1,
        up: 0,
        down: 0,
        last_up: 0,
        last_down: 0,
        total: 0,
        remark: "sample".into(),
        sub_sort_index: 1,
        exclude_from_sub: false,
        enable,
        expiry_time: 0,
        traffic_reset: "never".into(),
        traffic_reset_day: 0,
        last_traffic_reset_time: 0,
        listen: "".into(),
        port: 443,
        protocol: protocol.into(),
        settings: sqlx::types::Json(settings),
        stream_settings: sqlx::types::Json(stream),
        sniffing: sqlx::types::Json(json!({})),
        tag: "in-443-tcp".into(),
        share_addr_strategy: "node".into(),
        share_addr: String::new(),
        disable_flow: false,
        created_at: 0,
        updated_at: 0,
    }
}

#[test]
fn inbound_input_rejects_malformed_json_instead_of_dropping_it() {
    let mut params = HashMap::new();
    params.insert("protocol".into(), "vless".into());
    params.insert("port".into(), "443".into());
    params.insert("settings".into(), "{not json".into());
    let err = inbound_input_from_params(&params).expect_err("malformed settings");
    assert!(err.contains("settings 不是有效的 JSON"), "{err}");

    let mut params = HashMap::new();
    params.insert("protocol".into(), "vless".into());
    params.insert("port".into(), "443".into());
    params.insert("streamSettings".into(), "[]".into());
    let err = inbound_input_from_params(&params).expect_err("non-object stream");
    assert!(err.contains("streamSettings 必须为 JSON 对象"), "{err}");
}

#[test]
fn inbound_input_accepts_every_xray_native_protocol() {
    for protocol in crate::xray::config::XRAY_INBOUND_PROTOCOLS {
        let mut params = HashMap::new();
        params.insert("protocol".into(), protocol.to_string());
        params.insert("port".into(), "443".into());
        let input =
            inbound_input_from_params(&params).unwrap_or_else(|err| panic!("{protocol}: {err}"));
        assert_eq!(input.protocol, protocol);
    }
    for rejected in ["mtproto", "tuic", "amneziawg", "socks", ""] {
        let mut params = HashMap::new();
        params.insert("protocol".into(), rejected.to_string());
        params.insert("port".into(), "443".into());
        assert!(
            inbound_input_from_params(&params).is_err(),
            "{rejected} must be rejected"
        );
    }
}

#[test]
fn wireguard_credentials_are_generated_and_addresses_unique() {
    let settings = json!({"subnetIp":"10.9.0.0","subnetCidr":24});
    let mut first = Map::new();
    ensure_wireguard_credentials(&mut first, &settings, &[]);
    let private = first["privateKey"].as_str().unwrap().to_string();
    let public = first["publicKey"].as_str().unwrap().to_string();
    assert!(!private.is_empty() && !public.is_empty());
    assert_eq!(first["allowedIPs"][0], "10.9.0.2/32");

    let used = vec!["10.9.0.2/32".to_string()];
    let mut second = Map::new();
    ensure_wireguard_credentials(&mut second, &settings, &used);
    assert_eq!(second["allowedIPs"][0], "10.9.0.3/32");

    // A supplied private key derives the matching public key.
    let mut derived = Map::new();
    derived.insert("privateKey".into(), json!(private));
    ensure_wireguard_credentials(&mut derived, &settings, &[]);
    assert_eq!(derived["publicKey"], json!(public));
}

#[test]
fn editable_extra_round_trips_user_blocks_and_drops_panel_blocks() {
    let parsed = json!({
        "inbounds": [{ "tag": "api" }],
        "api": { "tag": "api" },
        "stats": {},
        "policy": { "levels": { "0": { "connIdle": 123 } } },
        "metrics": { "listen": "127.0.0.1:11111" },
        "log": { "loglevel": "info" },
        "customBlock": { "keep": true }
    });
    let extra = editable_extra_from_setting(&parsed);
    assert!(extra.get("inbounds").is_none());
    assert!(extra.get("api").is_none());
    assert!(extra.get("stats").is_none());
    assert_eq!(extra["policy"]["levels"]["0"]["connIdle"], 123);
    assert_eq!(extra["metrics"]["listen"], "127.0.0.1:11111");
    assert_eq!(extra["customBlock"]["keep"], true);
}

#[test]
fn default_extra_seeds_policy_and_connection_stats() {
    let extra = crate::xray::config::default_extra();
    assert_eq!(extra["policy"]["levels"]["0"]["statsUserUplink"], true);
    assert_eq!(extra["policy"]["system"]["statsInboundUplink"], true);
    assert!(extra.get("inbounds").is_none());
}

#[tokio::test]
async fn reads_multipart_form_fields() {
    use axum::body::Body;

    let boundary = "lumen-boundary";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"enable\"\r\n\r\ntrue\r\n--{boundary}--\r\n"
    );
    let request = Request::builder()
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let params = read_params(request).await.unwrap();
    assert_eq!(params.get("enable").map(String::as_str), Some("true"));
}

#[tokio::test]
async fn tails_last_lines_from_log_file() {
    let path = std::env::temp_dir().join(format!("lumen-log-{}.log", uuid::Uuid::new_v4()));
    tokio::fs::write(&path, "a\nb\nc\nd\n").await.unwrap();
    assert_eq!(
        crate::api::logs::tail_lines(&path, 2).await.unwrap(),
        ["c", "d"]
    );
    assert_eq!(
        crate::api::logs::tail_lines(&path, 10).await.unwrap(),
        ["a", "b", "c", "d"]
    );
    let _ = tokio::fs::remove_file(&path).await;
}

#[test]
fn ensure_sub_id_fills_missing_values_only() {
    let mut settings = json!({});
    ensure_sub_id(&mut settings);
    let generated = settings["subId"].as_str().unwrap();
    assert_eq!(generated.len(), 16);

    let mut existing = json!({ "subId": "keepme" });
    ensure_sub_id(&mut existing);
    assert_eq!(existing["subId"], json!("keepme"));
}

#[test]
fn vless_enc_parses_auth_blocks_and_derives_wire_modes() {
    let text = "Authentication: X25519, not Post-Quantum\n\
{\n  \"decryption\": \"mlkem768x25519plus.native.600s.SERVERX\",\n  \"encryption\": \"mlkem768x25519plus.native.0rtt.CLIENTX\"\n}\n\n\
Authentication: ML-KEM-768, Post-Quantum\n\
{\n  \"decryption\": \"mlkem768x25519plus.native.600s.SERVERM\",\n  \"encryption\": \"mlkem768x25519plus.native.0rtt.CLIENTM\",\n}\n";
    let auths = vless_enc_auths(text);
    let ids: Vec<_> = auths.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "x25519",
            "x25519_xorpub",
            "x25519_random",
            "mlkem768",
            "mlkem768_xorpub",
            "mlkem768_random"
        ]
    );
    assert_eq!(
        auths[1]["decryption"],
        json!("mlkem768x25519plus.xorpub.600s.SERVERX")
    );
    assert_eq!(
        auths[2]["encryption"],
        json!("mlkem768x25519plus.random.0rtt.CLIENTX")
    );
    assert_eq!(
        auths[4]["decryption"],
        json!("mlkem768x25519plus.xorpub.600s.SERVERM")
    );
}

#[test]
fn inbound_option_carries_fields_the_client_picker_filters_on() {
    let vless = sample(
        "vless",
        json!({}),
        json!({"network": "tcp", "security": "reality"}),
        true,
    );
    let option = inbound_option(&vless);
    assert_eq!(option["enable"], json!(true));
    assert_eq!(option["tlsFlowCapable"], json!(true));
    assert_eq!(option["ssMethod"], json!(""));

    let ss = sample(
        "shadowsocks",
        json!({"method": "2022-blake3-aes-128-gcm"}),
        json!({}),
        false,
    );
    let option = inbound_option(&ss);
    assert_eq!(option["enable"], json!(false));
    assert_eq!(option["network"], json!("tcp"));
    assert_eq!(option["security"], json!("none"));
    assert_eq!(option["tlsFlowCapable"], json!(false));
    assert_eq!(option["ssMethod"], json!("2022-blake3-aes-128-gcm"));
}

#[tokio::test]
async fn attaching_non_uuid_client_to_vmess_inbound_generates_uuid_credential() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();

    let trojan_id = crate::db::inbounds::create(
        &pool,
        &crate::db::inbounds::InboundInput {
            user_id: 1,
            total: 0,
            remark: "tr".into(),
            sub_sort_index: 1,
            exclude_from_sub: false,
            enable: true,
            expiry_time: 0,
            traffic_reset: "never".into(),
            traffic_reset_day: 1,
            listen: String::new(),
            port: 1443,
            protocol: "trojan".into(),
            settings: json!({}),
            stream_settings: json!({"network":"tcp","security":"none"}),
            sniffing: json!({}),
            tag: "in-trojan".into(),
            share_addr_strategy: "node".into(),
            share_addr: String::new(),
            disable_flow: false,
        },
    )
    .await
    .unwrap();

    let vmess_id = crate::db::inbounds::create(
        &pool,
        &crate::db::inbounds::InboundInput {
            user_id: 1,
            total: 0,
            remark: "vm".into(),
            sub_sort_index: 2,
            exclude_from_sub: false,
            enable: true,
            expiry_time: 0,
            traffic_reset: "never".into(),
            traffic_reset_day: 1,
            listen: String::new(),
            port: 2443,
            protocol: "vmess".into(),
            settings: json!({}),
            stream_settings: json!({"network":"tcp","security":"none"}),
            sniffing: json!({}),
            tag: "in-vmess".into(),
            share_addr_strategy: "node".into(),
            share_addr: String::new(),
            disable_flow: false,
        },
    )
    .await
    .unwrap();

    let client_id = crate::db::clients::create(
        &pool,
        &crate::db::clients::ClientInput {
            inbound_id: trojan_id,
            email: "alice".into(),
            enable: true,
            total: 0,
            expiry_time: 0,
            settings: json!({"password": "secret"}),
            comment: String::new(),
            group_name: String::new(),
            limit_ip: 0,
            limit_hwid: 0,
            reset_days: 0,
        },
    )
    .await
    .unwrap();
    let client = crate::db::clients::get(&pool, client_id)
        .await
        .unwrap()
        .unwrap();

    let empty = std::collections::HashMap::new();
    let next_settings =
        super::clients::compat_client_settings(&pool, &empty, "alice", Some(&client), &[vmess_id])
            .await
            .unwrap();
    assert_eq!(next_settings["password"], json!("secret"));
    let generated_id = next_settings["id"].as_str().unwrap_or("");
    assert!(!generated_id.is_empty());
}
