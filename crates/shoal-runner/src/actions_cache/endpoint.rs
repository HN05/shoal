use std::{
    fmt,
    net::{Ipv4Addr, SocketAddr},
};

use anyhow::Result;
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use shoal_ids::queue_entry_ids::QueueEntryId;
use tokio::net::TcpListener;

pub mod records;

/// The secret a job's cache proxy signs its requests with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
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

/// A listener for the cache server on the port of the endpoint the store
/// `kept`, which a job the daemon left running still reaches, else on a
/// free port. The endpoint keeps the kept secret, or gets a new one.
pub async fn bind(kept: Option<Endpoint>) -> Result<(TcpListener, Endpoint)> {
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
    Ok((listener, endpoint))
}

#[cfg(test)]
mod tests;
