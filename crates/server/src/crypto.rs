use aes_gcm::aead::consts::U16;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::aes::Aes256;
use aes_gcm::{AesGcm, Nonce};
use base64::Engine;
use rand::RngCore;
use scrypt::{scrypt, Params};

type Aes256Gcm16 = AesGcm<Aes256, U16>;

const ENCRYPTION_KEY_SALT: &[u8] = b"opencode-ssh-key-salt-v1";

fn derive_key(secret: &str) -> anyhow::Result<[u8; 32]> {
    let params = Params::new(14, 8, 1, 32)
        .map_err(|e| anyhow::anyhow!("scrypt params failed: {e}"))?;
    let mut key = [0u8; 32];
    scrypt(secret.as_bytes(), ENCRYPTION_KEY_SALT, &params, &mut key)
        .map_err(|e| anyhow::anyhow!("scrypt derive failed: {e}"))?;
    Ok(key)
}

pub fn encrypt_secret(plaintext: &str, secret: &str) -> anyhow::Result<String> {
    let key = derive_key(secret)?;
    let cipher = Aes256Gcm16::new_from_slice(&key)
        .map_err(|e| anyhow::anyhow!("cipher init failed: {e}"))?;

    let mut iv = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut iv);
    let nonce = Nonce::from_slice(&iv);

    let ciphertext_with_tag = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| anyhow::anyhow!("encrypt failed: {e}"))?;

    // aes-gcm appends the 16-byte tag at the end; Node stores [iv(16) || tag(16) || ciphertext]
    let ct_len = ciphertext_with_tag.len() - 16;
    let ciphertext = &ciphertext_with_tag[..ct_len];
    let tag = &ciphertext_with_tag[ct_len..];

    let mut combined = Vec::with_capacity(32 + ct_len);
    combined.extend_from_slice(&iv);
    combined.extend_from_slice(tag);
    combined.extend_from_slice(ciphertext);

    Ok(base64::engine::general_purpose::STANDARD.encode(combined))
}

pub fn decrypt_secret(encrypted: &str, secret: &str) -> anyhow::Result<String> {
    let combined = base64::engine::general_purpose::STANDARD.decode(encrypted)?;
    if combined.len() < 32 {
        anyhow::bail!("Invalid encrypted data format");
    }

    let iv = &combined[0..16];
    let tag = &combined[16..32];
    let ciphertext = &combined[32..];

    let mut ct_with_tag = Vec::with_capacity(ciphertext.len() + 16);
    ct_with_tag.extend_from_slice(ciphertext);
    ct_with_tag.extend_from_slice(tag);

    let key = derive_key(secret)?;
    let cipher = Aes256Gcm16::new_from_slice(&key)
        .map_err(|e| anyhow::anyhow!("cipher init failed: {e}"))?;
    let nonce = Nonce::from_slice(iv);

    let decrypted = cipher
        .decrypt(nonce, ct_with_tag.as_ref())
        .map_err(|e| anyhow::anyhow!("decrypt failed: {e}"))?;

    Ok(String::from_utf8(decrypted)?)
}
