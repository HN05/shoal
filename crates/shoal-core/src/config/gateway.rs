use std::{collections::BTreeSet, net::SocketAddr};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use shoal_protocol::{config::value::Value, gateway::WebUrl};

use crate::value;

/// `[machine.gateway]`: whether this machine runs a gateway, where, and the
/// provider it signs people in with.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gateway {
    pub enabled: bool,
    pub listen: SocketAddr,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<WebUrl>,
    pub accounts: Vec<String>,
    pub provider: Provider,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Provider {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issuer: Option<WebUrl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<Value>,
}

impl Default for Gateway {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: SocketAddr::from(([127, 0, 0, 1], 7475)),
            url: None,
            accounts: Vec::new(),
            provider: Provider::default(),
        }
    }
}

impl Gateway {
    /// The address apps and the provider reach the gateway at: `url`, else
    /// the listen address over `http`.
    pub fn advertised(&self) -> WebUrl {
        (self.url.clone()).unwrap_or_else(|| WebUrl::of_listener(self.listen))
    }

    /// The provider's issuer: `issuer`, else the one forge that the
    /// registered repositories, whose forges' web origins are `forges`,
    /// share.
    pub fn issuer(&self, forges: &BTreeSet<String>) -> Result<WebUrl> {
        if let Some(issuer) = &self.provider.issuer {
            return Ok(issuer.clone());
        }
        let mut origins = forges.iter();
        match (origins.next(), origins.next()) {
            (Some(origin), None) => origin.parse(),
            (None, _) => bail!(
                "machine.gateway.provider.issuer is not set, and no registered repository names a forge to default to"
            ),
            (Some(_), Some(_)) => bail!(
                "machine.gateway.provider.issuer is not set, and the registered repositories name several forges: {}",
                (forges.iter().cloned()).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            (self.accounts.iter()).all(|account| !account.trim().is_empty()),
            "machine.gateway.accounts takes the provider's usernames, none of them empty"
        );
        if let Some(secret) = &self.provider.client_secret {
            value::validate(secret, "machine.gateway.provider.client_secret")?;
        }
        if !self.enabled {
            return Ok(());
        }
        ensure!(
            self.provider
                .client_id
                .as_ref()
                .is_some_and(|id| !id.is_empty()),
            "machine.gateway.provider.client_id is needed while the gateway is enabled"
        );
        ensure!(
            self.provider.client_secret.is_some(),
            "machine.gateway.provider.client_secret is needed while the gateway is enabled"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
