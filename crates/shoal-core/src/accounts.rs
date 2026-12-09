use sha2::{Digest as _, Sha256};
use shoal_protocol::executions::AccountFingerprint;

pub fn fingerprint(key: &str) -> AccountFingerprint {
    AccountFingerprint::of_digest(hex::encode(Sha256::digest(key.as_bytes())))
}

#[cfg(test)]
mod tests;
