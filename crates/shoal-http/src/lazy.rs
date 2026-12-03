//! A client a short-lived process builds the first time it sends, so a
//! command that sends nothing never builds one.
use std::sync::{Arc, OnceLock};

use anyhow::Result;

use crate::{Client, Proxies};

/// The client of a process, built on first use with the proxies the
/// process read at startup. Clones share the one client.
#[derive(Clone, Default)]
pub struct LazyClient {
    proxies: Arc<Proxies>,
    client: Arc<OnceLock<Client>>,
}

impl LazyClient {
    /// A client that sends through `proxies` once built.
    pub fn new(proxies: Proxies) -> Self {
        Self {
            proxies: Arc::new(proxies),
            client: Arc::default(),
        }
    }

    /// The client, built now unless an earlier call built it.
    pub fn get(&self) -> Result<&Client> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        let built = Client::new(&self.proxies)?;
        Ok(self.client.get_or_init(|| built))
    }
}

#[cfg(test)]
mod tests;
