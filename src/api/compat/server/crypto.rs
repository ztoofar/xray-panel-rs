use std::collections::HashSet;

use axum::{
    extract::{Request, State},
    Json,
};
use serde_json::{json, Value};

use crate::{
    api::compat::{fail, ok, read_params},
    db,
    state::AppState,
};

pub async fn server_new_uuid() -> Json<Value> {
    ok(json!(uuid::Uuid::new_v4().to_string()))
}

pub async fn generate_x25519(state: &AppState) -> Result<(String, String), String> {
    let text = run_xray_generator(state, &["x25519"]).await?;
    let private = text
        .lines()
        .find(|line| line.to_ascii_lowercase().contains("private"))
        .and_then(|line| {
            line.split_once(':')
                .map(|(_, value)| value.trim().to_string())
        });
    let public = text
        .lines()
        .find(|line| line.to_ascii_lowercase().contains("public"))
        .and_then(|line| {
            line.split_once(':')
                .map(|(_, value)| value.trim().to_string())
        });
    match (private, public) {
        (Some(private_key), Some(public_key)) => Ok((private_key, public_key)),
        _ => Err("无法解析 Xray x25519 输出".into()),
    }
}

pub async fn server_new_x25519(State(state): State<AppState>) -> Json<Value> {
    match generate_x25519(&state).await {
        Ok((private_key, public_key)) => {
            ok(json!({ "privateKey": private_key, "publicKey": public_key }))
        }
        Err(err) => fail(err),
    }
}

pub async fn server_new_vless_enc(State(state): State<AppState>) -> Json<Value> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        tokio::process::Command::new(&state.cfg.xray_bin)
            .arg("vlessenc")
            .output(),
    )
    .await;
    let output = match output {
        Ok(Ok(output)) if output.status.success() => output,
        _ => return fail("Xray vlessenc 执行失败（版本过低或文件缺失）"),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    ok(json!({ "auths": vless_enc_auths(&text) }))
}

// `xray vlessenc` prints an "Authentication: <label>" line followed by a
// {decryption, encryption} block, one pair per auth kind.
pub(in crate::api::compat) fn vless_enc_auths(text: &str) -> Vec<Value> {
    let mut auths = Vec::new();
    let mut label: Option<String> = None;
    let mut body = String::new();
    let push_block = |label: &str, body: &str, auths: &mut Vec<Value>| {
        let (Some(decryption), Some(encryption)) = (
            json_string_field(body, "decryption"),
            json_string_field(body, "encryption"),
        ) else {
            return;
        };
        let normalized: String = label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        let base_id = if normalized.contains("mlkem768") {
            "mlkem768"
        } else if normalized.contains("x25519") {
            "x25519"
        } else {
            return;
        };
        for (suffix, mode, mode_label) in [
            ("", "native", ""),
            ("_xorpub", "xorpub", " (xorpub)"),
            ("_random", "random", " (random)"),
        ] {
            auths.push(json!({
                "id": format!("{base_id}{suffix}"),
                "label": format!("{label}{mode_label}"),
                "decryption": decryption.replacen(".native.", &format!(".{mode}."), 1),
                "encryption": encryption.replacen(".native.", &format!(".{mode}."), 1),
            }));
        }
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Authentication:") {
            if let Some(previous) = label.take() {
                push_block(&previous, &body, &mut auths);
            }
            body.clear();
            label = Some(rest.trim().to_string());
        } else if label.is_some() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(previous) = label {
        push_block(&previous, &body, &mut auths);
    }
    auths
}

fn json_string_field(body: &str, field: &str) -> Option<String> {
    let start = body.find(&format!("\"{field}\""))?;
    let rest = &body[start..];
    let rest = &rest[rest.find(':')? + 1..];
    let rest = &rest[rest.find('"')? + 1..];
    Some(rest[..rest.find('"')?].to_string())
}

async fn run_xray_generator(state: &AppState, args: &[&str]) -> Result<String, String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::process::Command::new(&state.cfg.xray_bin)
            .args(args)
            .output(),
    )
    .await
    .map_err(|_| "Xray 命令执行超时".to_string())?
    .map_err(|err| format!("运行 Xray {} 失败：{err}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "Xray {} 执行失败：{}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

// Both `xray mldsa65` and `xray mlkem768` print two labelled "Label: value"
// lines (Seed plus the public half).
fn parse_key_pair_output(text: &str) -> Option<(String, String)> {
    let mut values = text.lines().filter_map(|line| {
        line.split_once(':')
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty())
    });
    Some((values.next()?.to_string(), values.next()?.to_string()))
}

pub async fn server_new_mldsa65(State(state): State<AppState>) -> Json<Value> {
    match run_xray_generator(&state, &["mldsa65"]).await {
        Ok(text) => match parse_key_pair_output(&text) {
            Some((seed, verify)) => ok(json!({ "seed": seed, "verify": verify })),
            None => fail("无法解析 Xray ML-DSA-65 输出"),
        },
        Err(err) => fail(err),
    }
}

pub async fn server_new_mlkem768(State(state): State<AppState>) -> Json<Value> {
    match run_xray_generator(&state, &["mlkem768"]).await {
        Ok(text) => match parse_key_pair_output(&text) {
            Some((seed, client)) => ok(json!({ "seed": seed, "client": client })),
            None => fail("无法解析 Xray ML-KEM-768 输出"),
        },
        Err(err) => fail(err),
    }
}

pub async fn server_new_ech_cert(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let sni = params.get("sni").map(|value| value.trim()).unwrap_or("");
    if sni.is_empty() {
        return fail("生成 ECH 需要填写 SNI（serverName）");
    }
    match run_xray_generator(&state, &["tls", "ech", "--serverName", sni]).await {
        Ok(text) => {
            let lines: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            // Stock xray prints a short two-line banner before the two keys:
            // config list on line 2 and server keys on line 4.
            if lines.len() < 4 {
                return fail("Xray TLS ECH 输出格式异常");
            }
            ok(json!({
                "echConfigList": lines[1],
                "echServerKeys": lines[3],
            }))
        }
        Err(err) => fail(err),
    }
}

pub async fn server_cert_hash(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let cert_file = params
        .get("certFile")
        .map(|value| value.trim())
        .unwrap_or("");
    let cert_content = params.get("certContent").cloned().unwrap_or_default();
    let bytes = if !cert_file.is_empty() {
        let known = match known_cert_files(&state).await {
            Ok(known) => known,
            Err(err) => return fail(format!("读取面板设置失败：{err}")),
        };
        let requested = std::path::PathBuf::from(cert_file);
        let canonical = match requested.canonicalize() {
            Ok(path) => path,
            Err(err) => return fail(format!("证书文件错误：{err}")),
        };
        if !known.contains(&canonical) {
            return fail("证书文件未被任何入站或面板设置引用");
        }
        match tokio::fs::read(&canonical).await {
            Ok(bytes) if bytes.len() <= 1 << 20 => bytes,
            Ok(_) => return fail("证书文件超过 1 MiB"),
            Err(err) => return fail(format!("读取证书失败：{err}")),
        }
    } else if !cert_content.trim().is_empty() {
        cert_content.into_bytes()
    } else {
        return fail("未提供证书");
    };
    match certificate_der_hashes(&bytes) {
        Ok(hashes) => ok(json!(hashes)),
        Err(err) => fail(err),
    }
}

// `xray tls ping` prints one section without SNI and one with it. The SNI
// handshake is the one the inbound will actually present, so prefer it.
fn remote_cert_hashes(stdout: &str) -> Vec<String> {
    let (section, has_sni) = match stdout.rsplit_once("Pinging with SNI") {
        Some((_, rest)) => (rest, true),
        None => (stdout, false),
    };
    let mut hashes = extract_cert_hashes(section);
    if has_sni && hashes.is_empty() {
        hashes = extract_cert_hashes(stdout);
    }
    hashes
}

fn extract_cert_hashes(text: &str) -> Vec<String> {
    let mut hashes: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some((label, value)) = line.split_once("SHA256:") else {
            continue;
        };
        if !label.contains("Cert's ") {
            continue;
        }
        let hash = value.trim().to_ascii_lowercase();
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && !hashes.contains(&hash)
        {
            hashes.push(hash);
        }
    }
    hashes
}

fn split_host_port(raw: &str) -> Option<(String, u16)> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 300 {
        return None;
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = if after.is_empty() {
            443
        } else {
            after.strip_prefix(':')?.parse::<u16>().ok()?
        };
        return (!host.is_empty() && port > 0).then(|| (host.to_string(), port));
    }
    if !raw.contains(':') || raw.parse::<std::net::IpAddr>().is_ok() {
        return Some((raw.to_string(), 443));
    }
    let (host, port) = raw.rsplit_once(':')?;
    if host.contains(':') {
        return None;
    }
    let port = port.parse::<u16>().ok()?;
    (!host.is_empty() && port > 0).then(|| (host.to_string(), port))
}

fn valid_remote_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

pub async fn server_remote_cert_hash(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let raw = params.get("server").map(|value| value.trim()).unwrap_or("");
    let allow_private = params
        .get("allowPrivate")
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
    let Some((host, port)) = split_host_port(raw) else {
        return fail("目标地址无效，应为域名或 host:port");
    };
    if !valid_remote_host(&host) {
        return fail("目标地址包含无效字符");
    }
    let addrs = match tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::net::lookup_host((host.as_str(), port)),
    )
    .await
    {
        Err(_) => return fail("解析目标主机超时"),
        Ok(Err(err)) => return fail(format!("无法解析目标主机：{err}")),
        Ok(Ok(addrs)) => addrs.collect::<Vec<_>>(),
    };
    let Some(address) = addrs.first().copied() else {
        return fail("目标主机没有可用地址");
    };
    if !allow_private && crate::outbound_subs::blocked_ip(address.ip()) {
        // The frontend confirms with allowPrivate=true after showing this flag.
        return Json(json!({
            "success": false,
            "msg": "目标地址属于内网或回环地址，确认后才能访问",
            "obj": { "privateTarget": true },
        }));
    }
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut command = tokio::process::Command::new(&state.cfg.xray_bin);
    // The resolved IP is pinned so the TLS handshake cannot be rebound to a
    // different address between the guard and the probe.
    command
        .args(["tls", "ping", "-ip", &address.ip().to_string(), &target])
        .kill_on_drop(true);
    let output =
        match tokio::time::timeout(std::time::Duration::from_secs(20), command.output()).await {
            Err(_) => return fail("获取远程证书超时"),
            Ok(Err(err)) => return fail(format!("运行 Xray TLS 探测失败：{err}")),
            Ok(Ok(output)) => output,
        };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let hashes = remote_cert_hashes(&stdout);
    if hashes.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        return fail(format!(
            "未能从远程服务获取证书 SHA-256{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!("：{detail}")
            }
        ));
    }
    ok(json!(hashes))
}

async fn known_cert_files(state: &AppState) -> Result<HashSet<std::path::PathBuf>, anyhow::Error> {
    let mut known = HashSet::new();
    for inbound in db::inbounds::list(&state.db).await? {
        collect_cert_files(&inbound.stream_settings.0, &mut known);
    }
    let settings = db::settings::ui_settings(&state.db).await?;
    if let Some(path) = settings.get("webCertFile").and_then(Value::as_str) {
        if !path.trim().is_empty() {
            if let Ok(path) = std::path::PathBuf::from(path).canonicalize() {
                known.insert(path);
            }
        }
    }
    Ok(known)
}

fn collect_cert_files(stream: &Value, known: &mut HashSet<std::path::PathBuf>) {
    let Some(certs) = stream
        .get("tlsSettings")
        .and_then(|tls| tls.get("certificates"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for cert in certs {
        let Some(path) = cert.get("certificateFile").and_then(Value::as_str) else {
            continue;
        };
        if let Ok(path) = std::path::PathBuf::from(path).canonicalize() {
            known.insert(path);
        }
    }
}

fn certificate_der_hashes(bytes: &[u8]) -> Result<Vec<String>, String> {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    let mut hashes = Vec::new();
    let text = String::from_utf8_lossy(bytes);
    let mut rest = text.as_ref();
    let begin = "-----BEGIN CERTIFICATE-----";
    let end = "-----END CERTIFICATE-----";
    while let Some(start) = rest.find(begin) {
        let after = &rest[start + begin.len()..];
        let Some(stop) = after.find(end) else {
            return Err("PEM 证书格式不完整".into());
        };
        let der = base64::engine::general_purpose::STANDARD
            .decode(after[..stop].split_whitespace().collect::<String>())
            .map_err(|err| format!("decode PEM certificate: {err}"))?;
        hashes.push(hex::encode(Sha256::digest(&der)));
        rest = &after[stop + end.len()..];
    }
    if hashes.is_empty() {
        if bytes.is_empty() {
            return Err("证书内容为空".into());
        }
        hashes.push(hex::encode(Sha256::digest(bytes)));
    }
    Ok(hashes)
}

#[cfg(test)]
mod security_helper_tests {
    use super::{
        certificate_der_hashes, parse_key_pair_output, remote_cert_hashes, split_host_port,
    };

    #[test]
    fn parses_hashes_from_the_sni_section() {
        let leaf = "a".repeat(64);
        let ca = "b".repeat(64);
        let other = "c".repeat(64);
        let output = format!(
            "TLS ping: example.com:443\nCert's leaf SHA256:\t{other}\n-------------------\n\
             Pinging with SNI\nHandshake succeeded\n\
             Cert's leaf SHA256:\t{leaf}\n\
             Cert's CA <Root> SHA256:\t{ca}\nTLS ping finished\n"
        );
        assert_eq!(remote_cert_hashes(&output), vec![leaf, ca]);
    }

    #[test]
    fn splits_host_port_variants() {
        assert_eq!(
            split_host_port("example.com"),
            Some(("example.com".into(), 443))
        );
        assert_eq!(
            split_host_port("example.com:8443"),
            Some(("example.com".into(), 8443))
        );
        assert_eq!(
            split_host_port("[2001:db8::1]:8443"),
            Some(("2001:db8::1".into(), 8443))
        );
        assert_eq!(
            split_host_port("2001:db8::1"),
            Some(("2001:db8::1".into(), 443))
        );
        assert_eq!(split_host_port("example.com:"), None);
        assert_eq!(split_host_port("example.com:0"), None);
        assert_eq!(split_host_port("https://example.com"), None);
    }

    #[test]
    fn parses_labelled_key_pair_output() {
        let (first, second) = parse_key_pair_output("Seed: abc\nVerify: def\n").expect("parsed");
        assert_eq!((first.as_str(), second.as_str()), ("abc", "def"));
        assert!(parse_key_pair_output("not a key").is_none());
    }

    #[test]
    fn hashes_pem_certificates_and_raw_der() {
        use sha2::{Digest, Sha256};
        let der = [0u8, 1, 2, 3];
        let expected = hex::encode(Sha256::digest(der));
        let raw = certificate_der_hashes(&der).unwrap();
        assert_eq!(raw, vec![expected.clone()]);
        let pem = b"-----BEGIN CERTIFICATE-----\nAAECAw==\n-----END CERTIFICATE-----\n";
        assert_eq!(certificate_der_hashes(pem).unwrap(), vec![expected]);
        assert!(certificate_der_hashes(b"").is_err());
    }
}
