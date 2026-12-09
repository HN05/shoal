//! Shoal's retrying proxy between agents and their API upstream, configured
//! for each agent launch from the `[machine.proxies.<name>]` table its agent
//! names.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::value::Value;

pub mod refused;

/// A `[machine.proxies.<name>]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    /// The `http` or `https` server root requests go to, such as
    /// CLIProxyAPI's; without one, each agent's go where they would without
    /// the proxy.
    #[serde(default)]
    pub(crate) upstream: Option<String>,
    /// The key the upstream gets instead of the agent's own credentials;
    /// without one, the agent's pass through. Only an `upstream` takes one,
    /// so an agent's own API never gets a gateway's key.
    #[serde(default)]
    pub key: Option<Value>,
}

/// How an agent's API requests reach their upstream, which says what the
/// upstream limits they meet belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// No proxy of Shoal's carries them.
    Direct,
    /// A proxy forwards them with the agent's own login.
    OwnLogin,
    /// A proxy sends them with its own key to `upstream`.
    Keyed { upstream: String },
}

impl Proxy {
    /// How the requests it carries reach their upstream.
    pub fn route(&self) -> Route {
        match (&self.upstream, &self.key) {
            (Some(upstream), Some(_)) => Route::Keyed {
                upstream: upstream.clone(),
            },
            _ => Route::OwnLogin,
        }
    }

    /// The proxy `name` reaches an upstream it can parse, with a key it can
    /// send.
    pub(crate) fn validate(&self, name: &str) -> Result<()> {
        if let Some(upstream) = &self.upstream {
            shoal_proxy::Upstream::parse(upstream)
                .with_context(|| format!("machine.proxies.{name}.upstream"))?;
        }
        ensure!(
            self.key.is_none() || self.upstream.is_some(),
            "machine.proxies.{name}.key needs an upstream"
        );
        if let Some(key) = &self.key {
            crate::value::validate(key, &format!("machine.proxies.{name}.key"))?;
        }
        if let Some(Value::Written(key)) = &self.key {
            ensure!(
                !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_graphic()),
                "machine.proxies.{name}.key must be visible ASCII text"
            );
        }
        Ok(())
    }
}

/// The header an agent names its proxy's key in, which the proxy checks.
pub const KEY_HEADER: &str = "x-shoal-proxy-key";

/// The variable of a proxied agent's environment that holds its proxy's
/// key, for an agent that names a variable rather than a value: the
/// environment is the agent's alone, while any local user can read its
/// command line.
pub(crate) const KEY_VARIABLE: &str = "SHOAL_PROXY_KEY";

#[cfg(test)]
mod tests;
