use aes_gcm::{aead::{Aead, KeyInit}, Aes256Gcm, Nonce};
use argon2::{password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString}, Argon2};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::{invalid, AppError, AppResult};

pub fn validate_password(pw: &str, email: &str) -> AppResult<()> {
    if pw.len() < 10 || pw.len() > 128 {
        return Err(invalid("Password must be 10 to 128 characters long"));
    }
    if !pw.chars().any(|c| c.is_alphabetic()) || !pw.chars().any(|c| c.is_ascii_digit()) {
        return Err(invalid("Password must contain at least one letter and one number"));
    }
    if pw.to_lowercase().contains(&email.split('@').next().unwrap_or("-").to_lowercase()) && email.split('@').next().map(|l| l.len() >= 4).unwrap_or(false) {
        return Err(invalid("Password must not contain your email name"));
    }
    Ok(())
}

pub async fn hash_password(pw: String) -> AppResult<String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| anyhow::anyhow!("hash failed: {e}"))
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))?
    .map_err(AppError::Internal)
}

pub async fn verify_password(pw: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || match PasswordHash::new(&hash) {
        Ok(parsed) => Argon2::default().verify_password(pw.as_bytes(), &parsed).is_ok(),
        Err(_) => false,
    })
    .await
    .unwrap_or(false)
}

pub fn dummy_hash() -> &'static str {
    "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$Vz0HOeXn7xvS4s3ipS0pQxZ2kqZ2G1P3xCz3M8l0o1k"
}

pub fn random_token() -> String {
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

pub fn sha256(data: &str) -> Vec<u8> {
    Sha256::digest(data.as_bytes()).to_vec()
}

pub fn ct_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

pub fn new_totp_secret() -> String {
    let mut b = [0u8; 20];
    rand::rngs::OsRng.fill_bytes(&mut b);
    data_encoding::BASE32_NOPAD.encode(&b)
}

pub fn totp_at(secret_b32: &str, step: u64) -> Option<String> {
    let key = data_encoding::BASE32_NOPAD.decode(secret_b32.as_bytes()).ok()?;
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(&key).ok()?;
    mac.update(&step.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let off = (h[19] & 0xf) as usize;
    let code = ((h[off] as u32 & 0x7f) << 24) | ((h[off + 1] as u32) << 16) | ((h[off + 2] as u32) << 8) | (h[off + 3] as u32);
    Some(format!("{:06}", code % 1_000_000))
}

pub fn current_step() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 30).unwrap_or(0)
}

/// Returns the matched time step when the code is valid (window of one step either side).
pub fn verify_totp(secret_b32: &str, code: &str) -> Option<i64> {
    let now = current_step();
    for s in [now.saturating_sub(1), now, now + 1] {
        if let Some(expected) = totp_at(secret_b32, s) {
            if ct_eq(&expected, code.trim()) {
                return Some(s as i64);
            }
        }
    }
    None
}

pub fn encrypt_secret(key: &[u8; 32], plain: &str) -> AppResult<String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let ct = cipher.encrypt(Nonce::from_slice(&nonce), plain.as_bytes()).map_err(|e| anyhow::anyhow!("encrypt: {e}"))?;
    Ok(format!("{}{}", hex::encode(nonce), hex::encode(ct)))
}

pub fn decrypt_secret(key: &[u8; 32], stored: &str) -> AppResult<String> {
    let raw = hex::decode(stored).map_err(|e| anyhow::anyhow!("{e}"))?;
    if raw.len() < 13 {
        return Err(AppError::Internal(anyhow::anyhow!("bad secret")));
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| anyhow::anyhow!("{e}"))?;
    let pt = cipher.decrypt(Nonce::from_slice(&raw[..12]), &raw[12..]).map_err(|e| anyhow::anyhow!("decrypt: {e}"))?;
    Ok(String::from_utf8(pt).map_err(|e| anyhow::anyhow!("{e}"))?)
}

pub fn recovery_code() -> String {
    let mut b = [0u8; 6];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totp_matches_rfc6238_vector() {
        assert_eq!(totp_at("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 1).as_deref(), Some("287082"));
        assert_eq!(totp_at("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 37037036).as_deref(), Some("081804"));
    }

    #[test]
    fn totp_accepts_current_and_rejects_wrong_code() {
        let secret = new_totp_secret();
        let code = totp_at(&secret, current_step()).unwrap();
        assert!(verify_totp(&secret, &code).is_some());
        let wrong = if code == "000000" { "000001" } else { "000000" };
        assert!(verify_totp(&secret, wrong).is_none());
    }

    #[test]
    fn password_policy() {
        assert!(validate_password("short1", "a@b.com").is_err());
        assert!(validate_password("onlyletterslong", "a@b.com").is_err());
        assert!(validate_password("1234567890123", "a@b.com").is_err());
        assert!(validate_password("alicewonder12345", "alice@b.com").is_err());
        assert!(validate_password("Str0ngPassw0rd!", "a@b.com").is_ok());
    }

    #[test]
    fn secrets_round_trip_and_tamper_fails() {
        let key = [7u8; 32];
        let enc = encrypt_secret(&key, "JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(decrypt_secret(&key, &enc).unwrap(), "JBSWY3DPEHPK3PXP");
        assert!(decrypt_secret(&[8u8; 32], &enc).is_err());
        let mut bad = enc.clone();
        bad.replace_range(30..32, "00");
        assert!(decrypt_secret(&key, &bad).is_err());
    }

    #[tokio::test]
    async fn argon2id_hashes_verify() {
        let h = hash_password("Str0ngPassw0rd!".into()).await.unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password("Str0ngPassw0rd!".into(), h.clone()).await);
        assert!(!verify_password("wrong-password1".into(), h).await);
    }

    #[test]
    fn tokens_are_unique_and_long() {
        assert_ne!(random_token(), random_token());
        assert_eq!(random_token().len(), 64);
    }
}
