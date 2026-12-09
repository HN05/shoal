use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::value::Value;

pub mod refused;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    #[serde(default)]
    pub(crate) upstream: Option<String>,
    /// Only an `upstream` takes a key, so an agent's own API never gets a
    /// gateway's key.
    #[serde(default)]
    pub key: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Direct,
    OwnLogin,
    Keyed { upstream: String },
}

impl Proxy {
    pub fn route(&self) -> Route {
        match (&self.upstream, &self.key) {
            (Some(upstream), Some(_)) => Route::Keyed {
                upstream: upstream.clone(),
            },
            _ => Route::OwnLogin,
        }
    }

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

pub const KEY_HEADER: &str = "x-shoal-proxy-key";

/// The environment is the agent's alone, while any local user can read its
/// command line.
pub(crate) const KEY_VARIABLE: &str = "SHOAL_PROXY_KEY";

#[cfg(test)]
mod tests;
