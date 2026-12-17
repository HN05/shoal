//! The headers a job's cache proxy signs each request with, as
//! forgejo-runner's cache server checks them.
use hmac::{Hmac, KeyInit, Mac};
use hyper::HeaderMap;
use sha2::Sha256;

use crate::time::UnixTime;

/// The job a request came from, as its runner's cache proxy signed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    /// The repository's path on its forge, such as `owner/name`.
    pub repository: String,
    /// The forge's ID of the job's run.
    pub run: String,
    /// The URL of the proxy, which the job reaches.
    pub proxy: String,
    /// The proxy's name for the job, which its URLs begin with.
    pub proxy_run: String,
}

/// A request its proxy signed, whose signature [`Signed::is_signed_with`]
/// checks against a job's secret.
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

/// The signed request `headers` carry, or `None` when they lack a header
/// or are dated after `now`.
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
