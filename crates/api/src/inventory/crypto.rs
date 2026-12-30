use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::ApiError;

const ENC_PREFIX: &str = "enc:v1:";

fn derive_key(secret: &str) -> Key<Aes256Gcm> {
    let digest = Sha256::digest(secret.as_bytes());
    *Key::<Aes256Gcm>::from_slice(&digest)
}

fn derive_nonce(product_id: Uuid, plaintext: &str, secret: &str) -> [u8; 12] {
    let mut hasher = Sha256::new();
    hasher.update(product_id.as_bytes());
    hasher.update(plaintext.as_bytes());
    hasher.update(secret.as_bytes());
    let digest = hasher.finalize();
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&digest[..12]);
    nonce
}

pub fn encrypt_license_key(
    product_id: Uuid,
    plaintext: &str,
    secret: &str,
) -> Result<String, ApiError> {
    let key = derive_key(secret);
    let cipher = Aes256Gcm::new(&key);
    let nonce_bytes = derive_nonce(product_id, plaintext, secret);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| ApiError::internal("failed to encrypt license key"))?;

    let mut combined = Vec::with_capacity(12 + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);

    Ok(format!("{ENC_PREFIX}{}", STANDARD.encode(combined)))
}

pub fn decrypt_license_key(stored: &str, secret: &str) -> Result<String, ApiError> {
    let encoded = stored
        .strip_prefix(ENC_PREFIX)
        .ok_or_else(|| ApiError::internal("unsupported license key format"))?;
    let raw = STANDARD
        .decode(encoded)
        .map_err(|_| ApiError::internal("corrupt encrypted license key"))?;
    if raw.len() <= 12 {
        return Err(ApiError::internal("corrupt encrypted license key length"));
    }

    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let key = derive_key(secret);
    let cipher = Aes256Gcm::new(&key);
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        .map_err(|_| ApiError::internal("failed to decrypt license key"))?;

    String::from_utf8(plaintext).map_err(|_| ApiError::internal("non-utf8 license key"))
}

#[cfg(test)]
mod tests {
    use super::{decrypt_license_key, encrypt_license_key};
    use uuid::Uuid;

    #[test]
    fn encrypts_and_decrypts_license_key() {
        let product_id = Uuid::new_v4();
        let enc = encrypt_license_key(product_id, "FORGE-9X2K-7M4P", "secret").expect("encrypt");
        assert!(enc.starts_with("enc:v1:"));
        assert!(!enc.contains("FORGE-9X2K-7M4P"));
        let dec = decrypt_license_key(&enc, "secret").expect("decrypt");
        assert_eq!(dec, "FORGE-9X2K-7M4P");
    }
}
