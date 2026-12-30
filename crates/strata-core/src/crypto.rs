//! AES-256-GCM with keys derived by Argon2id.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

use crate::{Error, Result};

pub const NONCE_LEN: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub iterations: u32,
    pub lanes: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        KdfParams {
            memory_kib: 128 * 1024,
            iterations: 3,
            lanes: 1,
        }
    }
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(Error::other)?;
    Ok(out)
}

pub struct Key(Aes256Gcm);

impl Key {
    pub fn derive(password: &str, salt: &[u8; 16], p: KdfParams) -> Result<Key> {
        // A hostile header must not be able to demand unbounded memory or time.
        if p.memory_kib > 1024 * 1024 || p.iterations > 16 || p.lanes > 16 {
            return Err(Error::corrupt("unreasonable key-derivation settings"));
        }
        let params =
            Params::new(p.memory_kib, p.iterations, p.lanes, Some(32)).map_err(Error::other)?;
        let mut key = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), salt, key.as_mut())
            .map_err(Error::other)?;
        Ok(Key(Aes256Gcm::new(&(*key).into())))
    }

    /// Returns `nonce || ciphertext || tag`. Nonces are random per call.
    pub fn seal(&self, plain: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        let nonce = random::<NONCE_LEN>()?;
        let sealed = self
            .0
            .encrypt(&Nonce::from(nonce), Payload { msg: plain, aad })
            .map_err(|_| Error::other("encryption failed"))?;
        let mut out = Vec::with_capacity(NONCE_LEN + sealed.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    pub fn open(&self, data: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        if data.len() < NONCE_LEN {
            return Err(Error::BadPassword);
        }
        let (nonce, sealed) = data.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::BadPassword)?;
        self.0
            .decrypt(&Nonce::from(nonce), Payload { msg: sealed, aad })
            .map_err(|_| Error::BadPassword)
    }
}
