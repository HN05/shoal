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

/// The job that signed `headers` with `secret`, or `None` when the
/// signature is wrong or dated after `now`.
pub fn signer(headers: &HeaderMap, secret: &[u8], now: UnixTime) -> Option<Signer> {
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
    let signature = hex::decode(header("forgejo-cache-mac")?).ok()?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).ok()?;
    for (index, part) in [repository, run, timestamp, isolation].iter().enumerate() {
        if index > 0 {
            mac.update(b">");
        }
        mac.update(part.as_bytes());
    }
    // Compares in constant time, so the time taken tells nothing of the
    // expected signature.
    mac.verify_slice(&signature).ok()?;
    Some(Signer {
        repository: repository.to_owned(),
        run: run.to_owned(),
        proxy: header("forgejo-cache-host")?.to_owned(),
        proxy_run: header("forgejo-cache-runid")?.to_owned(),
    })
}

#[cfg(test)]
mod tests;
