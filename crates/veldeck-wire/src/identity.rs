use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use veldeck_proto::NOISE_BINDING_DOMAIN;

use crate::error::WireError;

/// Long-term Ed25519 identity keypair used exclusively for node/server
/// authentication and signing ephemeral Noise X25519 keys.
#[derive(Clone)]
pub struct IdentityKeypair {
    signing_key: SigningKey,
}

impl IdentityKeypair {
    pub fn generate() -> Self {
        let signing_key = SigningKey::generate(&mut OsRng);
        Self { signing_key }
    }

    pub fn from_secret_bytes(bytes: [u8; 32]) -> Self {
        Self {
            signing_key: SigningKey::from_bytes(&bytes),
        }
    }

    pub fn to_secret_bytes(&self) -> [u8; 32] {
        self.signing_key.to_bytes()
    }

    pub fn public_key(&self) -> IdentityPublicKey {
        IdentityPublicKey {
            verifying_key: self.signing_key.verifying_key(),
        }
    }

    /// Sign a domain-separated binding statement tying this Ed25519 identity
    /// to a specific Noise X25519 public key.
    pub fn sign_noise_binding(&self, noise_x25519_pk: &[u8]) -> [u8; 64] {
        let mut msg = Vec::with_capacity(NOISE_BINDING_DOMAIN.len() + noise_x25519_pk.len());
        msg.extend_from_slice(NOISE_BINDING_DOMAIN);
        msg.extend_from_slice(noise_x25519_pk);
        self.signing_key.sign(&msg).to_bytes()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityPublicKey {
    verifying_key: VerifyingKey,
}

impl IdentityPublicKey {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WireError> {
        let arr: [u8; 32] = bytes.try_into().map_err(|_| {
            WireError::InvalidIdentity("expected 32-byte Ed25519 public key".into())
        })?;
        let verifying_key = VerifyingKey::from_bytes(&arr)
            .map_err(|e| WireError::InvalidIdentity(e.to_string()))?;
        Ok(Self { verifying_key })
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        self.verifying_key.as_bytes()
    }

    /// Lowercase hex encoding of the 32-byte Ed25519 public key.
    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(64);
        for b in self.as_bytes() {
            use std::fmt::Write;
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    }

    pub fn verify_noise_binding(
        &self,
        noise_x25519_pk: &[u8],
        signature_bytes: &[u8],
    ) -> Result<(), WireError> {
        let sig_arr: [u8; 64] = signature_bytes
            .try_into()
            .map_err(|_| WireError::InvalidIdentity("expected 64-byte Ed25519 signature".into()))?;
        let signature = Signature::from_bytes(&sig_arr);
        let mut msg = Vec::with_capacity(NOISE_BINDING_DOMAIN.len() + noise_x25519_pk.len());
        msg.extend_from_slice(NOISE_BINDING_DOMAIN);
        msg.extend_from_slice(noise_x25519_pk);
        self.verifying_key
            .verify(&msg, &signature)
            .map_err(|e| WireError::InvalidIdentity(format!("Noise key binding mismatch: {e}")))
    }
}

impl std::fmt::Display for IdentityPublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_hex())
    }
}
