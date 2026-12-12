//! Minimal RFC 6238 TOTP (HMAC-SHA1, 6 digits, 30s period) with zero extra
//! crate dependencies. Compatible with Google Authenticator, 1Password,
//! Bitwarden, Authy, and Microsoft Authenticator.

use rand::RngCore;
use subtle::ConstantTimeEq;

use crate::db;

pub const SETTING_ENABLED_KEY: &str = "panel_2fa_enabled";
pub const SETTING_SECRET_KEY: &str = "panel_2fa_secret";
const TOTP_PERIOD_SECS: u64 = 30;
const TOTP_DIGITS: u32 = 6;
const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Generate a fresh 160-bit (20-byte) secret encoded as uppercase unpadded Base32.
pub fn generate_secret() -> String {
    let mut raw = [0u8; 20];
    rand::rngs::OsRng.fill_bytes(&mut raw);
    base32_encode(&raw)
}

/// Build a standard `otpauth://totp/...` URI for authenticator QR codes.
pub fn otpauth_uri(username: &str, secret: &str) -> String {
    let account =
        percent_encoding::utf8_percent_encode(username.trim(), percent_encoding::NON_ALPHANUMERIC);
    format!(
        "otpauth://totp/Lumen:{account}?secret={secret}&issuer=Lumen&algorithm=SHA1&digits={TOTP_DIGITS}&period={TOTP_PERIOD_SECS}"
    )
}

/// Normalize a user-supplied Base32 secret (strip spaces/hyphens, uppercase)
/// and validate that it decodes to at least 10 bytes.
pub fn normalize_secret(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '-' && *ch != '=')
        .map(|ch| ch.to_ascii_uppercase())
        .collect();
    let decoded = base32_decode(&cleaned)?;
    (decoded.len() >= 10).then_some(cleaned)
}

/// Verify a 6-digit TOTP code at `unix_secs`, allowing ±1 time step (±30s)
/// to tolerate small clock skew between the VPS and the user's phone.
pub fn verify_code(secret: &str, code: &str, unix_secs: i64) -> bool {
    let digits: String = code.chars().filter(|ch| !ch.is_whitespace()).collect();
    if digits.len() != TOTP_DIGITS as usize || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Some(key) = base32_decode(secret) else {
        return false;
    };
    if unix_secs < 0 {
        return false;
    }
    let step = (unix_secs as u64) / TOTP_PERIOD_SECS;
    for offset in [-1i64, 0, 1] {
        let Some(candidate_step) = step.checked_add_signed(offset) else {
            continue;
        };
        let expected = format!("{:06}", hotp(&key, candidate_step));
        if bool::from(expected.as_bytes().ct_eq(digits.as_bytes())) {
            return true;
        }
    }
    false
}

/// Load persisted 2FA status and secret from `settings`.
pub async fn load_state(db: &db::Db) -> (bool, Option<String>) {
    let enabled = db::settings::get(db, SETTING_ENABLED_KEY)
        .await
        .ok()
        .flatten()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let secret = db::settings::get(db, SETTING_SECRET_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|v| normalize_secret(&v));
    if enabled && secret.is_some() {
        (true, secret)
    } else {
        (false, None)
    }
}

pub async fn enable(db: &db::Db, secret: &str) -> anyhow::Result<()> {
    db::settings::set(db, SETTING_SECRET_KEY, secret).await?;
    db::settings::set(db, SETTING_ENABLED_KEY, "1").await?;
    Ok(())
}

pub async fn disable(db: &db::Db) -> anyhow::Result<()> {
    db::settings::set(db, SETTING_ENABLED_KEY, "0").await?;
    db::settings::set(db, SETTING_SECRET_KEY, "").await?;
    Ok(())
}

fn hotp(key: &[u8], counter: u64) -> u32 {
    let mac = hmac_sha1(key, &counter.to_be_bytes());
    let offset = (mac[19] & 0x0f) as usize;
    let bin_code = ((u32::from(mac[offset] & 0x7f)) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    bin_code % 10u32.pow(TOTP_DIGITS)
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    const BLOCK: usize = 64;
    let mut key_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let hashed = sha1(key);
        key_block[..20].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Vec::with_capacity(BLOCK + msg.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(msg);
    let inner_hash = sha1(&inner);

    let mut outer = [0u8; BLOCK + 20];
    outer[..BLOCK].copy_from_slice(&opad);
    outer[BLOCK..].copy_from_slice(&inner_hash);
    sha1(&outer)
}

/// FIPS 180-4 SHA-1 (used solely for RFC 6238 TOTP HMAC-SHA1).
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xefcd_ab89;
    let mut h2: u32 = 0x98ba_dcfe;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xc3d2_e1f0;

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc_u32),
                _ => (b ^ c ^ d, 0xca62_c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, h) in [h0, h1, h2, h3, h4].into_iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&h.to_be_bytes());
    }
    out
}

fn base32_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in input {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((buffer >> bits) & 0x1f) as usize;
            out.push(BASE32_ALPHABET[idx] as char);
        }
    }
    if bits > 0 {
        let idx = ((buffer << (5 - bits)) & 0x1f) as usize;
        out.push(BASE32_ALPHABET[idx] as char);
    }
    out
}

fn base32_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for ch in input.bytes() {
        if ch == b'=' || ch.is_ascii_whitespace() || ch == b'-' {
            continue;
        }
        let val = match ch.to_ascii_uppercase() {
            b'A'..=b'Z' => ch.to_ascii_uppercase() - b'A',
            b'2'..=b'7' => ch - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(val);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_sha1_test_vector_matches() {
        // RFC 6238 Appendix B test secret: "12345678901234567890"
        let secret = base32_encode(b"12345678901234567890");
        assert_eq!(secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        // At t = 59s (step 1), 8-digit code is 94287082 -> 6-digit is 287082.
        assert!(verify_code(&secret, "287082", 59));
        // Adjacent ±30s window also accepted.
        assert!(verify_code(&secret, "287082", 89));
        assert!(!verify_code(&secret, "287082", 120));
        assert!(!verify_code(&secret, "000000", 59));
    }

    #[test]
    fn generated_secret_round_trips_and_builds_otpauth_uri() {
        let secret = generate_secret();
        assert_eq!(secret.len(), 32);
        assert_eq!(normalize_secret(&secret).as_deref(), Some(secret.as_str()));
        let uri = otpauth_uri("admin", &secret);
        assert!(uri.starts_with("otpauth://totp/Lumen:admin?secret="));
        assert!(uri.contains("&issuer=Lumen"));
    }
}
