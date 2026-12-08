//! The fingerprints that tell the accounts agents act as apart, such as a
//! proxy's key, without naming their secrets.
use sha2::{Digest as _, Sha256};
use shoal_protocol::executions::AccountFingerprint;

/// The fingerprint of the account `key` names: its SHA-256, which another
/// machine with the same key computes alike.
pub fn fingerprint(key: &str) -> AccountFingerprint {
    AccountFingerprint::of_digest(hex::encode(Sha256::digest(key.as_bytes())))
}

#[cfg(test)]
mod tests;
