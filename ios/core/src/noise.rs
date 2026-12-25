//! Noise_IK_25519_ChaChaPoly_SHA256, initiator side (the device), on `snow` like the desktop
//! (crates/monocode-core/src/mobile/web_link/noise.rs). Identities follow web/app/src/link/noise.ts:
//! prologue `"monoptah-web/1" || desktopId(16) || deviceId(16) || channel(u16 BE)`, fingerprint = hex SHA-256.

use sha2::{Digest, Sha256};
use thiserror::Error;
use zeroize::Zeroizing;

pub const PROTOCOL_NAME: &str = "Noise_IK_25519_ChaChaPoly_SHA256";
pub const PROLOGUE_PREFIX: &[u8] = b"monoptah-web/1";
pub const DHLEN: usize = 32;
pub const MAX_NOISE_MESSAGE: usize = 65_535;
pub const TAG_LEN: usize = 16;

#[derive(Debug, Error)]
pub enum NoiseError {
    #[error("bad_key: {0}")]
    BadKey(&'static str),
    #[error("handshake: {0}")]
    Handshake(String),
    #[error("decrypt")]
    Decrypt,
    #[error("bad_state: {0}")]
    BadState(&'static str),
}

fn params() -> snow::params::NoiseParams {
    PROTOCOL_NAME.parse().expect("valid Noise protocol name")
}

/// A fresh X25519 key pair `(private, public)`.
pub fn generate_keypair() -> (Zeroizing<Vec<u8>>, Vec<u8>) {
    let kp = snow::Builder::new(params())
        .generate_keypair()
        .expect("the default resolver generates X25519 keys");
    (Zeroizing::new(kp.private), kp.public)
}

/// The X25519 public key of `private`, with snow's own DH implementation.
pub fn public_key(private: &[u8]) -> Result<Vec<u8>, NoiseError> {
    use snow::resolvers::{CryptoResolver, DefaultResolver};
    if private.len() != DHLEN {
        return Err(NoiseError::BadKey("a private key is 32 bytes"));
    }
    let mut dh = DefaultResolver
        .resolve_dh(&snow::params::DHChoice::Curve25519)
        .ok_or(NoiseError::BadKey("no X25519"))?;
    dh.set(private);
    Ok(dh.pubkey().to_vec())
}

pub fn fingerprint(public_key: &[u8]) -> String {
    hex::encode(Sha256::digest(public_key))
}

pub fn prologue(desktop_id: &[u8; 16], device_id: &[u8; 16], channel: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(PROLOGUE_PREFIX.len() + 34);
    out.extend_from_slice(PROLOGUE_PREFIX);
    out.extend_from_slice(desktop_id);
    out.extend_from_slice(device_id);
    out.extend_from_slice(&channel.to_be_bytes());
    out
}

/// The initiator handshake: `write_hs1` then `read_hs2`, then `into_transport`.
pub struct Initiator {
    state: snow::HandshakeState,
}

impl Initiator {
    pub fn new(
        prologue: &[u8],
        device_private: &[u8],
        desktop_public: &[u8],
    ) -> Result<Self, NoiseError> {
        Self::build(prologue, device_private, desktop_public, None)
    }

    /// Fixed ephemeral key: deterministic tests only (the Noise test vectors).
    #[cfg(test)]
    pub fn with_ephemeral(
        prologue: &[u8],
        device_private: &[u8],
        desktop_public: &[u8],
        ephemeral: &[u8],
    ) -> Result<Self, NoiseError> {
        Self::build(prologue, device_private, desktop_public, Some(ephemeral))
    }

    fn build(
        prologue: &[u8],
        device_private: &[u8],
        desktop_public: &[u8],
        ephemeral: Option<&[u8]>,
    ) -> Result<Self, NoiseError> {
        if device_private.len() != DHLEN {
            return Err(NoiseError::BadKey("the device private key is 32 bytes"));
        }
        if desktop_public.len() != DHLEN {
            return Err(NoiseError::BadKey("the desktop public key is 32 bytes"));
        }
        let hs = |e: snow::Error| NoiseError::Handshake(e.to_string());
        let mut builder = snow::Builder::new(params())
            .local_private_key(device_private)
            .map_err(hs)?
            .remote_public_key(desktop_public)
            .map_err(hs)?
            .prologue(prologue)
            .map_err(hs)?;
        if let Some(e) = ephemeral {
            builder = builder.fixed_ephemeral_key_for_testing_only(e);
        }
        Ok(Self {
            state: builder.build_initiator().map_err(hs)?,
        })
    }

    pub fn write_hs1(&mut self, payload: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let mut out = vec![0u8; MAX_NOISE_MESSAGE];
        let n = self
            .state
            .write_message(payload, &mut out)
            .map_err(|e| NoiseError::Handshake(e.to_string()))?;
        out.truncate(n);
        Ok(out)
    }

    pub fn read_hs2(&mut self, message: &[u8]) -> Result<Vec<u8>, NoiseError> {
        if message.len() > MAX_NOISE_MESSAGE {
            return Err(NoiseError::Handshake("message too large".into()));
        }
        let mut out = vec![0u8; MAX_NOISE_MESSAGE];
        let n = self
            .state
            .read_message(message, &mut out)
            .map_err(|_| NoiseError::Decrypt)?;
        out.truncate(n);
        Ok(out)
    }

    pub fn handshake_hash(&self) -> Vec<u8> {
        self.state.get_handshake_hash().to_vec()
    }

    pub fn into_transport(self) -> Result<Transport, NoiseError> {
        if !self.state.is_handshake_finished() {
            return Err(NoiseError::BadState("the handshake is not complete"));
        }
        Ok(Transport {
            state: self
                .state
                .into_transport_mode()
                .map_err(|e| NoiseError::Handshake(e.to_string()))?,
        })
    }
}

/// Transport ciphers after Split. AD is empty (secure-channel.ts `NO_AD`). Rekey keeps the nonce (spec 4.2).
pub struct Transport {
    state: snow::TransportState,
}

impl Transport {
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let mut out = vec![0u8; plaintext.len() + TAG_LEN];
        let n = self
            .state
            .write_message(plaintext, &mut out)
            .map_err(|e| NoiseError::Handshake(e.to_string()))?;
        out.truncate(n);
        Ok(out)
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        if ciphertext.len() < TAG_LEN {
            return Err(NoiseError::Decrypt);
        }
        let mut out = vec![0u8; ciphertext.len()];
        let n = self
            .state
            .read_message(ciphertext, &mut out)
            .map_err(|_| NoiseError::Decrypt)?;
        out.truncate(n);
        Ok(out)
    }

    pub fn rekey_outgoing(&mut self) {
        self.state.rekey_outgoing();
    }

    pub fn rekey_incoming(&mut self) {
        self.state.rekey_incoming();
    }
}
