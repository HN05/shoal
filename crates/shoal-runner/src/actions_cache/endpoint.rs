//! Where the machine's cache server listens and the secret its jobs'
//! proxies sign with, kept across restarts so that a job the daemon left
//! running still reaches the next daemon's server.
use std::{
    fmt, fs,
    io::{ErrorKind, Write as _},
    net::{Ipv4Addr, SocketAddr},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use anyhow::{Context, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use shoal_ids::queue_entry_ids::QueueEntryId;
use tokio::net::TcpListener;

const FILE: &str = "actions-cache.json";

/// The secret a job's cache proxy signs its requests with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    fn generate() -> Self {
        let bytes = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()];
        Self(bytes.iter().map(|id| id.simple().to_string()).collect())
    }

    /// The secret of the job of `claim` alone, which binds its requests to
    /// its claim: jobs of two forges may name the same repository and run.
    pub fn for_job(&self, claim: &QueueEntryId) -> Secret {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.as_bytes())
            .expect("HMAC takes a key of any length");
        mac.update(claim.as_str().as_bytes());
        Self(hex::encode(mac.finalize().into_bytes()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

/// The server's address on the loopback interface, which only the jobs'
/// proxies on this machine reach, and their secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub secret: Secret,
}

impl Endpoint {
    pub fn url(&self) -> String {
        format!(
            "http://{}/",
            SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
        )
    }
}

/// A listener for the cache server, on the port and with the secret the
/// state directory `state` kept, else on a free port with a new secret,
/// which it then keeps.
pub async fn bind(state: &Path) -> Result<(TcpListener, Endpoint)> {
    let path = state.join(FILE);
    let kept = read(&path)?;
    if let Some(kept) = kept.clone()
        && let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, kept.port)).await
    {
        return Ok((listener, kept));
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let endpoint = Endpoint {
        port: listener.local_addr()?.port(),
        secret: kept.map_or_else(Secret::generate, |kept| kept.secret),
    };
    write(&path, &endpoint)?;
    Ok((listener, endpoint))
}

fn read(path: &Path) -> Result<Option<Endpoint>> {
    match fs::read(path) {
        Ok(text) => Ok(serde_json::from_slice(&text).ok()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

/// Written readable by the user alone, as it holds the secret.
fn write(path: &Path, endpoint: &Endpoint) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("write {}", path.display()))?;
    file.write_all(&serde_json::to_vec(endpoint)?)?;
    Ok(())
}

#[cfg(test)]
mod tests;
