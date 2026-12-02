//! Xray HandlerService (`AlterInbound`) client used to add users to a running
//! inbound without restarting the core (DECISIONS D072).
//!
//! Only the handful of messages the panel needs are declared here with
//! `prost` derives; field numbers mirror Xray-core's
//! `app/proxyman/command/command.proto`, `common/protocol/user.proto`,
//! `common/serial/typed_message.proto` and the per-protocol `account.proto`.
//! Names do not matter on the wire, only tags and the TypedMessage type
//! strings do.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use prost::Message;
use serde_json::Value;
use tonic::transport::Endpoint;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const RPC_TIMEOUT: Duration = Duration::from_secs(8);
const ALTER_INBOUND_PATH: &str = "/xray.app.proxyman.command.HandlerService/AlterInbound";

#[derive(Clone, PartialEq, Message)]
pub struct TypedMessage {
    #[prost(string, tag = "1")]
    pub r#type: String,
    #[prost(bytes = "vec", tag = "2")]
    pub value: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct User {
    #[prost(uint32, tag = "1")]
    pub level: u32,
    #[prost(string, tag = "2")]
    pub email: String,
    #[prost(message, optional, tag = "3")]
    pub account: Option<TypedMessage>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AddUserOperation {
    #[prost(message, optional, tag = "1")]
    pub user: Option<User>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AlterInboundRequest {
    #[prost(string, tag = "1")]
    pub tag: String,
    #[prost(message, optional, tag = "2")]
    pub operation: Option<TypedMessage>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AlterInboundResponse {}

#[derive(Clone, PartialEq, Message)]
struct VlessAccount {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "2")]
    flow: String,
}

#[derive(Clone, PartialEq, Message)]
struct VmessAccount {
    #[prost(string, tag = "1")]
    id: String,
}

#[derive(Clone, PartialEq, Message)]
struct TrojanAccount {
    #[prost(string, tag = "1")]
    password: String,
}

/// One user to add to the inbound `tag`.
#[derive(Debug, Clone, PartialEq)]
pub struct UserAddition {
    pub tag: String,
    pub user: User,
}

fn typed<M: Message>(type_name: &str, message: &M) -> TypedMessage {
    TypedMessage {
        r#type: type_name.to_string(),
        value: message.encode_to_vec(),
    }
}

fn str_field<'a>(object: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

/// Convert one generated client entry (as written by `build_credentials`)
/// into a HandlerService user. Returns `None` for anything the hot path does
/// not understand, so the caller falls back to a full restart instead of
/// guessing.
pub fn user_from_client(protocol: &str, client: &Value) -> Option<User> {
    let object = client.as_object()?;
    let allowed: &[&str] = match protocol {
        "vless" => &["email", "level", "id", "flow"],
        "vmess" => &["email", "level", "id", "alterId", "security"],
        "trojan" => &["email", "level", "password"],
        _ => return None,
    };
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return None;
    }
    let email = str_field(object, "email").filter(|email| !email.is_empty())?;
    let level = match object.get("level") {
        None => 0,
        Some(value) => u32::try_from(value.as_u64()?).ok()?,
    };
    let account = match protocol {
        "vless" => {
            let id = str_field(object, "id").filter(|id| !id.is_empty())?;
            let flow = match object.get("flow") {
                None => "",
                Some(value) => value.as_str()?,
            };
            typed(
                "xray.proxy.vless.Account",
                &VlessAccount {
                    id: id.to_string(),
                    flow: flow.to_string(),
                },
            )
        }
        "vmess" => {
            let id = str_field(object, "id").filter(|id| !id.is_empty())?;
            // AEAD-only cores require alterId 0; anything else is legacy
            // config the hot path should not touch.
            if let Some(alter) = object.get("alterId") {
                if alter.as_u64() != Some(0) {
                    return None;
                }
            }
            typed(
                "xray.proxy.vmess.Account",
                &VmessAccount { id: id.to_string() },
            )
        }
        "trojan" => {
            let password = str_field(object, "password").filter(|pw| !pw.is_empty())?;
            typed(
                "xray.proxy.trojan.Account",
                &TrojanAccount {
                    password: password.to_string(),
                },
            )
        }
        _ => return None,
    };
    Some(User {
        level,
        email: email.to_string(),
        account: Some(account),
    })
}

const HOT_PROTOCOLS: &[&str] = &["vless", "vmess", "trojan"];

fn take_clients(inbound: &mut Value) -> Vec<Value> {
    match inbound
        .get_mut("settings")
        .and_then(Value::as_object_mut)
        .and_then(|settings| settings.remove("clients"))
    {
        Some(Value::Array(clients)) => clients,
        Some(other) => vec![other],
        None => Vec::new(),
    }
}

/// Decide whether `new` can be reached from the running `old` config purely
/// by adding users through HandlerService.
///
/// Returns `Some(additions)` only when every difference between the two
/// configs is a client that exists in `new` but not in `old`, inside a
/// vless/vmess/trojan inbound. Any removed or changed client returns `None`:
/// Xray's RemoveUser keeps the user's live connections open, so disabling,
/// deleting or re-keying a client must restart Xray to cut them
/// (`restartXrayOnClientDisable` semantics).
pub fn plan_user_additions(old: &Value, new: &Value) -> Option<Vec<UserAddition>> {
    let mut old = old.clone();
    let mut new = new.clone();
    let mut additions = Vec::new();
    {
        let old_inbounds = old.get_mut("inbounds").and_then(Value::as_array_mut);
        let new_inbounds = new.get_mut("inbounds").and_then(Value::as_array_mut);
        if let (Some(old_inbounds), Some(new_inbounds)) = (old_inbounds, new_inbounds) {
            if old_inbounds.len() != new_inbounds.len() {
                return None;
            }
            for (old_inbound, new_inbound) in old_inbounds.iter_mut().zip(new_inbounds.iter_mut()) {
                let protocol = new_inbound
                    .get("protocol")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !HOT_PROTOCOLS.contains(&protocol.as_str())
                    || old_inbound.get("protocol") != new_inbound.get("protocol")
                    || old_inbound.get("tag") != new_inbound.get("tag")
                {
                    continue;
                }
                let tag = new_inbound
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let old_clients = take_clients(old_inbound);
                let mut new_clients = take_clients(new_inbound);
                for client in &old_clients {
                    let position = new_clients
                        .iter()
                        .position(|candidate| candidate == client)?;
                    new_clients.remove(position);
                }
                if new_clients.is_empty() {
                    continue;
                }
                if tag.is_empty() {
                    return None;
                }
                // VLESS Encryption (non-"none" decryption) keeps per-user
                // state the hot path does not model.
                if protocol == "vless" {
                    let decryption = new_inbound
                        .get("settings")
                        .and_then(|settings| settings.get("decryption"))
                        .and_then(Value::as_str)
                        .unwrap_or("none");
                    if decryption != "none" {
                        return None;
                    }
                }
                for client in &new_clients {
                    additions.push(UserAddition {
                        tag: tag.clone(),
                        user: user_from_client(&protocol, client)?,
                    });
                }
            }
        }
    }
    // Everything except the extracted client lists must be identical,
    // including routing rules that name client identities.
    (old == new).then_some(additions)
}

/// Send every addition over one connection. Stops at the first failure; the
/// caller restarts Xray with the already-written config in that case, so a
/// partial apply never survives.
pub async fn add_users(api_url: &str, additions: &[UserAddition]) -> Result<()> {
    if additions.is_empty() {
        return Ok(());
    }
    let channel = Endpoint::from_shared(api_url.to_string())
        .context("Xray API 地址无效")?
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(RPC_TIMEOUT)
        .connect()
        .await
        .context("连接 Xray gRPC API 失败")?;
    let mut grpc = tonic::client::Grpc::new(channel);
    for addition in additions {
        grpc.ready().await.context("Xray gRPC API 不可用")?;
        let request = AlterInboundRequest {
            tag: addition.tag.clone(),
            operation: Some(typed(
                "xray.app.proxyman.command.AddUserOperation",
                &AddUserOperation {
                    user: Some(addition.user.clone()),
                },
            )),
        };
        let codec =
            tonic::codec::ProstCodec::<AlterInboundRequest, AlterInboundResponse>::default();
        let path = http::uri::PathAndQuery::from_static(ALTER_INBOUND_PATH);
        if let Err(status) = grpc.unary(tonic::Request::new(request), path, codec).await {
            bail!(
                "添加用户 {} 到入站 {} 失败：{}",
                addition.user.email,
                addition.tag,
                status.message()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn vless_client_becomes_typed_account() {
        let user = user_from_client(
            "vless",
            &json!({"email":"1:a","level":0,"id":"uuid-1","flow":"xtls-rprx-vision"}),
        )
        .expect("convertible");
        assert_eq!(user.email, "1:a");
        let account = user.account.expect("account");
        assert_eq!(account.r#type, "xray.proxy.vless.Account");
        let decoded = VlessAccount::decode(account.value.as_slice()).expect("decode");
        assert_eq!(decoded.id, "uuid-1");
        assert_eq!(decoded.flow, "xtls-rprx-vision");
    }

    #[test]
    fn unknown_keys_or_legacy_values_are_rejected() {
        assert!(user_from_client("vless", &json!({"email":"1:a","id":"u","reverse":{}})).is_none());
        assert!(user_from_client("vmess", &json!({"email":"1:a","id":"u","alterId":4})).is_none());
        assert!(user_from_client("trojan", &json!({"email":"1:a"})).is_none());
        assert!(user_from_client("shadowsocks", &json!({"email":"1:a","password":"p"})).is_none());
        assert!(user_from_client("vless", &json!({"id":"u"})).is_none());
    }

    fn config(clients_a: Value, clients_b: Value) -> Value {
        json!({
            "inbounds": [
                {"tag":"in-1","protocol":"vless","port":1,"settings":{"decryption":"none","clients":clients_a}},
                {"tag":"in-2","protocol":"trojan","port":2,"settings":{"clients":clients_b}}
            ],
            "routing": {"rules": []}
        })
    }

    #[test]
    fn pure_additions_are_planned() {
        let a = json!({"email":"1:a","level":0,"id":"u-a"});
        let b = json!({"email":"1:b","level":0,"id":"u-b"});
        let t = json!({"email":"2:t","level":0,"password":"pw"});
        let old = config(json!([a.clone()]), json!([]));
        let new = config(json!([b.clone(), a.clone()]), json!([t]));
        let plan = plan_user_additions(&old, &new).expect("hot plan");
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].tag, "in-1");
        assert_eq!(plan[0].user.email, "1:b");
        assert_eq!(plan[1].tag, "in-2");
        assert_eq!(plan[1].user.email, "2:t");
    }

    #[test]
    fn removed_or_changed_clients_force_a_restart() {
        let a = json!({"email":"1:a","level":0,"id":"u-a"});
        let b = json!({"email":"1:b","level":0,"id":"u-b"});
        // Disabled / deleted client: must restart to cut live connections.
        let old = config(json!([a.clone(), b.clone()]), json!([]));
        let new = config(json!([a.clone()]), json!([]));
        assert!(plan_user_additions(&old, &new).is_none());
        // Re-keyed client (remove + add) also restarts.
        let rekeyed = config(
            json!([a.clone(), {"email":"1:b","level":0,"id":"u-new"}]),
            json!([]),
        );
        assert!(plan_user_additions(&old, &rekeyed).is_none());
    }

    #[test]
    fn other_config_changes_force_a_restart() {
        let a = json!({"email":"1:a","level":0,"id":"u-a"});
        let old = config(json!([]), json!([]));
        let mut new = config(json!([a]), json!([]));
        new["routing"]["rules"] = json!([{"user":["1:a"],"outboundTag":"block"}]);
        assert!(plan_user_additions(&old, &new).is_none());
        let mut port_changed = config(json!([]), json!([]));
        port_changed["inbounds"][0]["port"] = json!(9);
        assert!(plan_user_additions(&old, &port_changed).is_none());
    }

    #[test]
    fn identical_configs_plan_nothing() {
        let a = json!({"email":"1:a","level":0,"id":"u-a"});
        let old = config(json!([a.clone()]), json!([]));
        assert_eq!(plan_user_additions(&old, &old.clone()), Some(Vec::new()));
    }

    #[test]
    fn vmess_and_trojan_accounts_use_xray_type_names() {
        let vmess = user_from_client(
            "vmess",
            &json!({"email":"2:b","level":0,"id":"uuid-2","alterId":0,"security":"auto"}),
        )
        .expect("vmess");
        assert_eq!(
            vmess.account.expect("account").r#type,
            "xray.proxy.vmess.Account"
        );
        let trojan = user_from_client("trojan", &json!({"email":"3:c","level":0,"password":"pw"}))
            .expect("trojan");
        let account = trojan.account.expect("account");
        assert_eq!(account.r#type, "xray.proxy.trojan.Account");
        assert_eq!(
            TrojanAccount::decode(account.value.as_slice())
                .expect("decode")
                .password,
            "pw"
        );
    }
}
