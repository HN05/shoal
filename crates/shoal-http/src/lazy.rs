use std::sync::{Arc, OnceLock};

use anyhow::Result;

use crate::{Client, Proxies};

#[derive(Clone, Default)]
pub struct LazyClient {
    proxies: Arc<Proxies>,
    client: Arc<OnceLock<Client>>,
}

impl LazyClient {
    pub fn new(proxies: Proxies) -> Self {
        Self {
            proxies: Arc::new(proxies),
            client: Arc::default(),
        }
    }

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
