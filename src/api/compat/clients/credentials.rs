use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::db::{self, models::Client};

pub(in crate::api::compat) async fn compat_client_settings(
    db: &sqlx::SqlitePool,
    params: &HashMap<String, String>,
    email: &str,
    existing: Option<&Client>,
    inbound_ids: &[i64],
) -> Result<Value, String> {
    let mut map = existing
        .and_then(|client| client.settings.0.as_object().cloned())
        .unwrap_or_default();
    for (param, key) in [
        ("uuid", "id"),
        ("flow", "flow"),
        ("password", "password"),
        ("privateKey", "privateKey"),
        ("publicKey", "publicKey"),
        ("preSharedKey", "preSharedKey"),
    ] {
        if let Some(value) = params.get(param).filter(|value| !value.is_empty()) {
            map.insert(key.to_string(), json!(value));
        }
    }
    for (param, key) in [("allowedIPs", "allowedIPs"), ("keepAlive", "keepAlive")] {
        if let Some(raw) = params.get(param).filter(|value| !value.is_empty()) {
            let value = serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!(raw));
            map.insert(key.to_string(), value);
        }
    }
    if let Some(auth) = params.get("auth").filter(|value| !value.is_empty()) {
        map.insert("user".into(), json!(auth));
        if let Some(password) = params.get("password").filter(|value| !value.is_empty()) {
            map.insert("pass".into(), json!(password));
        }
    }

    for inbound_id in inbound_ids {
        let inbound = db::inbounds::get(db, *inbound_id)
            .await
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("入站不存在: {inbound_id}"))?;
        match inbound.protocol.as_str() {
            "vless" | "vmess" => {
                let missing = map
                    .get("id")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty);
                if missing {
                    map.insert("id".into(), json!(uuid::Uuid::new_v4().to_string()));
                }
            }
            "trojan" => {
                if map
                    .get("password")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("password".into(), json!(random_alnum(20)));
                }
            }
            "shadowsocks" => {
                if map
                    .get("password")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    let method = inbound
                        .settings
                        .0
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("2022-blake3-aes-128-gcm");
                    let bytes = if method.contains("256") { 32 } else { 16 };
                    map.insert("password".into(), json!(random_b64(bytes)));
                }
            }
            "http" | "mixed" => {
                if map
                    .get("user")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("user".into(), json!(email));
                }
                if map
                    .get("pass")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("pass".into(), json!(random_alnum(16)));
                }
            }
            "hysteria" => {
                if let Some(auth) = params.get("auth").filter(|value| !value.is_empty()) {
                    map.insert("auth".into(), json!(auth));
                }
                if map
                    .get("auth")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("auth".into(), json!(random_alnum(16)));
                }
            }
            "wireguard" => {
                let used: Vec<String> = db::clients::list_by_inbound(db, *inbound_id)
                    .await
                    .unwrap_or_default()
                    .iter()
                    .flat_map(|client| {
                        client
                            .settings
                            .0
                            .get("allowedIPs")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .collect();
                ensure_wireguard_credentials(&mut map, &inbound.settings.0, &used);
            }
            "masque"
                if map
                    .get("password")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty) =>
            {
                map.insert("password".into(), json!(random_alnum(16)));
            }
            _ => {}
        }
    }
    Ok(Value::Object(map))
}

pub(in crate::api::compat) fn ensure_sub_id(settings: &mut Value) {
    let Some(object) = settings.as_object_mut() else {
        return;
    };
    let missing = object
        .get("subId")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty);
    if missing {
        object.insert("subId".into(), json!(random_alnum(16).to_ascii_lowercase()));
    }
}

pub(in crate::api::compat) fn random_alnum(len: usize) -> String {
    use rand::{distributions::Alphanumeric, Rng};
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(len)
        .map(char::from)
        .collect()
}

pub(in crate::api::compat) fn random_b64(len: usize) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use rand::RngCore;
    let mut buffer = vec![0u8; len];
    rand::rngs::OsRng.fill_bytes(&mut buffer);
    STANDARD.encode(buffer)
}

pub(in crate::api::compat) fn wireguard_keypair() -> (String, String) {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use rand::RngCore;
    use x25519_dalek::{PublicKey, StaticSecret};
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes[0] &= 248;
    bytes[31] &= 127;
    bytes[31] |= 64;
    let secret = StaticSecret::from(bytes);
    let public = PublicKey::from(&secret);
    (STANDARD.encode(bytes), STANDARD.encode(public.as_bytes()))
}

pub(in crate::api::compat) fn wireguard_public_from_private(private_key: &str) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use x25519_dalek::{PublicKey, StaticSecret};
    let bytes = STANDARD.decode(private_key).ok()?;
    let array: [u8; 32] = bytes.try_into().ok()?;
    Some(STANDARD.encode(PublicKey::from(&StaticSecret::from(array)).as_bytes()))
}

pub(in crate::api::compat) fn ipv4_number(text: &str) -> Option<u32> {
    let mut octets = text.split('.');
    let mut value = 0u32;
    for _ in 0..4 {
        let octet: u32 = octets.next()?.parse().ok()?;
        if octet > 255 {
            return None;
        }
        value = (value << 8) | octet;
    }
    if octets.next().is_some() {
        return None;
    }
    Some(value)
}

pub(in crate::api::compat) fn ipv4_text(value: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        (value >> 24) & 0xff,
        (value >> 16) & 0xff,
        (value >> 8) & 0xff,
        value & 0xff
    )
}

// Mirrors 3x-ui: allocate the next free tunnel address inside the inbound's
// configured subnet (default 10.0.0.0/24), skipping the network and gateway.
pub(in crate::api::compat) fn allocate_wireguard_ip(settings: &Value, used: &[String]) -> String {
    let base = settings
        .get("subnetIp")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("10.0.0.0");
    let cidr = settings
        .get("subnetCidr")
        .and_then(Value::as_i64)
        .unwrap_or(24)
        .clamp(8, 30) as u32;
    let network = ipv4_number(base).unwrap_or(0x0a00_0000) & (u32::MAX << (32 - cidr));
    let size = 1u32 << (32 - cidr);
    let used: std::collections::HashSet<u32> = used
        .iter()
        .filter_map(|entry| entry.split('/').next().and_then(ipv4_number))
        .collect();
    for offset in 2..size.saturating_sub(1) {
        let candidate = network.wrapping_add(offset);
        if !used.contains(&candidate) {
            return format!("{}/32", ipv4_text(candidate));
        }
    }
    format!("{}/32", ipv4_text(network.wrapping_add(2)))
}

pub(in crate::api::compat) fn ensure_wireguard_credentials(
    client: &mut Map<String, Value>,
    inbound_settings: &Value,
    used: &[String],
) {
    let private = client
        .get("privateKey")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let (private_key, public_key) = match private {
        Some(private_key) => {
            let public = client
                .get("publicKey")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .or_else(|| wireguard_public_from_private(&private_key))
                .unwrap_or_default();
            (private_key, public)
        }
        None => wireguard_keypair(),
    };
    client.insert("privateKey".into(), json!(private_key));
    client.insert("publicKey".into(), json!(public_key));
    let has_allowed = client
        .get("allowedIPs")
        .and_then(Value::as_array)
        .is_some_and(|values| !values.is_empty());
    if !has_allowed {
        client.insert(
            "allowedIPs".into(),
            json!([allocate_wireguard_ip(inbound_settings, used)]),
        );
    }
    client.entry("keepAlive").or_insert_with(|| json!(0));
}
