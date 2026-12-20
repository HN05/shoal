//! Checks the headers a job's cache proxy signs as forgejo-runner's cache
//! server checks them.
use hmac::{Hmac, KeyInit, Mac};
use hyper::HeaderMap;
use sha2::Sha256;

use crate::time::UnixTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub repository: String,
    pub run: String,
    pub proxy: String,
    /// The proxy's URLs begin with it.
    pub proxy_run: String,
}

pub struct Signed {
    pub signer: Signer,
    message: String,
    signature: Vec<u8>,
}

impl Signed {
    pub fn is_signed_with(&self, secret: &[u8]) -> bool {
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret) else {
            return false;
        };
        mac.update(self.message.as_bytes());
        // Compares in constant time, so the time taken tells nothing of the
        // expected signature.
        mac.verify_slice(&self.signature).is_ok()
    }
}

pub fn signed(headers: &HeaderMap, now: UnixTime) -> Option<Signed> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let (repository, run) = (
        header("forgejo-cache-repo")?,
        header("forgejo-cache-runnumber")?,
    );
    let timestamp = header("forgejo-cache-timestamp")?;
    let isolation = header("forgejo-cache-writeisolationkey").unwrap_or_default();
    let signed_at: i64 = timestamp.parse().ok()?;
    if signed_at > now.seconds() {
        return None;
    }
    Some(Signed {
        signer: Signer {
            repository: repository.to_owned(),
            run: run.to_owned(),
            proxy: header("forgejo-cache-host")?.to_owned(),
            proxy_run: header("forgejo-cache-runid")?.to_owned(),
        },
        message: [repository, run, timestamp, isolation].join(">"),
        signature: hex::decode(header("forgejo-cache-mac")?).ok()?,
    })
}

#[cfg(test)]
pub(super) mod tests;
