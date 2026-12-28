use std::fs;
use std::path::Path;

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::CoreError;

/// Symmetric encryption vault using XChaCha20-Poly1305 for credentials at rest.
#[derive(Clone)]
pub struct Vault {
    key: [u8; 32],
}

impl Vault {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    /// Load master key from `VELDECK_MASTER_KEY` (64-char hex) or create/load a
    /// restricted / Windows DPAPI-protected local key file inside the data directory.
    pub fn load_or_create(key_path: &Path) -> Result<Self, CoreError> {
        if let Ok(hex_key) = std::env::var("VELDECK_MASTER_KEY") {
            let bytes = decode_hex_32(hex_key.trim()).ok_or_else(|| {
                CoreError::Crypto("VELDECK_MASTER_KEY must be 64 hex chars".into())
            })?;
            return Ok(Self::new(bytes));
        }

        let key = load_or_create_protected_key_32(key_path)?;
        Ok(Self::new(key))
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<(Vec<u8>, [u8; 24]), CoreError> {
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let mut nonce_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut nonce_bytes);
        let ciphertext = cipher
            .encrypt(XNonce::from_slice(&nonce_bytes), plaintext)
            .map_err(|e| CoreError::Crypto(format!("encrypt failed: {e}")))?;
        Ok((ciphertext, nonce_bytes))
    }

    pub fn decrypt(&self, ciphertext: &[u8], nonce: &[u8]) -> Result<Vec<u8>, CoreError> {
        if nonce.len() != 24 {
            return Err(CoreError::Crypto("invalid XChaCha20 nonce length".into()));
        }
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        cipher
            .decrypt(XNonce::from_slice(nonce), ciphertext)
            .map_err(|e| CoreError::Crypto(format!("decrypt failed: {e}")))
    }
}

pub fn hash_password(password: &str) -> Result<String, CoreError> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| CoreError::Crypto(format!("password hash failed: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn random_token_hex(bytes_len: usize) -> String {
    let mut buf = vec![0u8; bytes_len];
    OsRng.fill_bytes(&mut buf);
    hex_encode(&buf)
}

pub fn sha256_hex(input: &[u8]) -> String {
    let digest = Sha256::digest(input);
    hex_encode(&digest)
}

pub fn ct_eq_str(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn decode_hex_32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, chunk) in s.as_bytes().chunks_exact(2).enumerate() {
        let hi = from_hex_digit(chunk[0])?;
        let lo = from_hex_digit(chunk[1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn from_hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(unix)]
fn write_restricted_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn write_restricted_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    use std::io::Write;
    let mut f = fs::File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

/// Load or create a 32-byte secret key at `path`.
/// On Windows, wraps the key with user-scoped DPAPI (`VDK_DPAPI_V1`) and
/// transparently upgrades legacy 32-byte raw key files in place.
pub fn load_or_create_protected_key_32(path: &Path) -> Result<[u8; 32], CoreError> {
    #[cfg(windows)]
    {
        return windows_dpapi::load_or_create_dpapi_key_32(path);
    }

    #[cfg(not(windows))]
    {
        if path.exists() {
            let bytes = fs::read(path)?;
            if bytes.len() != 32 {
                return Err(CoreError::Crypto(format!(
                    "key file must be 32 bytes, got {}",
                    bytes.len()
                )));
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let mut key = [0u8; 32];
        OsRng.fill_bytes(&mut key);
        write_restricted_file(path, &key)?;
        Ok(key)
    }
}

#[cfg(windows)]
mod windows_dpapi {
    use super::*;
    use std::ffi::c_void;

    const DPAPI_MAGIC: &[u8] = b"VDK_DPAPI_V1";
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[repr(C)]
    struct CryptDataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            p_data_in: *const CryptDataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const CryptDataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut CryptDataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const CryptDataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const CryptDataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut CryptDataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, CoreError> {
        let mut in_blob = CryptDataBlob {
            cb_data: u32::try_from(plain.len())
                .map_err(|_| CoreError::Crypto("DPAPI input too large".into()))?,
            pb_data: plain.as_ptr() as *mut u8,
        };
        let mut out_blob = CryptDataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        // SAFETY: `in_blob` points to valid `plain` bytes for the duration of the call,
        // and `out_blob` is populated and freed via `LocalFree` when the call succeeds.
        let ok = unsafe {
            CryptProtectData(
                &mut in_blob,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err(CoreError::Crypto(format!(
                "Windows DPAPI CryptProtectData failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        // SAFETY: `out_blob.pb_data` is valid for `out_blob.cb_data` bytes until `LocalFree`.
        let out = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pb_data.cast());
            vec
        };
        Ok(out)
    }

    fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, CoreError> {
        let mut in_blob = CryptDataBlob {
            cb_data: u32::try_from(cipher.len())
                .map_err(|_| CoreError::Crypto("DPAPI ciphertext too large".into()))?,
            pb_data: cipher.as_ptr() as *mut u8,
        };
        let mut out_blob = CryptDataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        // SAFETY: `in_blob` points to valid `cipher` bytes for the call,
        // and `out_blob.pb_data` is freed with `LocalFree` on success.
        let ok = unsafe {
            CryptUnprotectData(
                &mut in_blob,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err(CoreError::Crypto(format!(
                "Windows DPAPI CryptUnprotectData failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        // SAFETY: `out_blob.pb_data` is valid for `out_blob.cb_data` bytes until `LocalFree`.
        let out = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pb_data.cast());
            vec
        };
        Ok(out)
    }

    fn build_dpapi_envelope(key: &[u8; 32]) -> Result<Vec<u8>, CoreError> {
        let protected = dpapi_protect(key)?;
        let verify = dpapi_unprotect(&protected)?;
        if verify.as_slice() != key {
            return Err(CoreError::Crypto(
                "Windows DPAPI verification round-trip mismatch".into(),
            ));
        }
        let mut out = Vec::with_capacity(DPAPI_MAGIC.len() + protected.len());
        out.extend_from_slice(DPAPI_MAGIC);
        out.extend_from_slice(&protected);
        Ok(out)
    }

    fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
        use std::io::Write;
        let tmp = path.with_extension("key.tmp");
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(tmp, path)?;
        Ok(())
    }

    pub(super) fn load_or_create_dpapi_key_32(path: &Path) -> Result<[u8; 32], CoreError> {
        if path.exists() {
            let bytes = fs::read(path)?;
            if let Some(cipher) = bytes.strip_prefix(DPAPI_MAGIC) {
                let plain = dpapi_unprotect(cipher)?;
                if plain.len() != 32 {
                    return Err(CoreError::Crypto(format!(
                        "DPAPI-unwrapped key must be 32 bytes, got {}",
                        plain.len()
                    )));
                }
                let mut key = [0u8; 32];
                key.copy_from_slice(&plain);
                return Ok(key);
            }

            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                let envelope = build_dpapi_envelope(&key)?;
                write_atomic(path, &envelope)?;
                return Ok(key);
            }

            return Err(CoreError::Crypto(format!(
                "key file must be DPAPI envelope or 32 raw bytes, got {} bytes",
                bytes.len()
            )));
        }

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let mut key = [0u8; 32];
        OsRng.fill_bytes(&mut key);
        let envelope = build_dpapi_envelope(&key)?;
        write_restricted_file(path, &envelope)?;
        Ok(key)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn dpapi_key_roundtrip_and_not_plaintext() {
        let dir = std::env::temp_dir().join(format!(
            "veldeck-dpapi-test-{}-{}",
            std::process::id(),
            random_token_hex(4)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("master.key");

        let k1 = load_or_create_protected_key_32(&key_path).unwrap();
        let disk = std::fs::read(&key_path).unwrap();
        assert!(disk.starts_with(b"VDK_DPAPI_V1"));
        assert!(disk.len() > 32);

        let k2 = load_or_create_protected_key_32(&key_path).unwrap();
        assert_eq!(k1, k2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dpapi_upgrades_legacy_raw_32_byte_key_in_place() {
        let dir = std::env::temp_dir().join(format!(
            "veldeck-dpapi-upgrade-{}-{}",
            std::process::id(),
            random_token_hex(4)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("server_identity.key");

        let raw = [0x5Au8; 32];
        std::fs::write(&key_path, &raw).unwrap();

        let loaded = load_or_create_protected_key_32(&key_path).unwrap();
        assert_eq!(loaded, raw);

        let upgraded_disk = std::fs::read(&key_path).unwrap();
        assert!(upgraded_disk.starts_with(b"VDK_DPAPI_V1"));
        assert!(upgraded_disk.len() > 32);

        let reloaded = load_or_create_protected_key_32(&key_path).unwrap();
        assert_eq!(reloaded, raw);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
