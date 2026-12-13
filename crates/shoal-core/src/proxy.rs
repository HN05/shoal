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

/// The proxy a tool's agents go through, as `[agents.profiles.<name>] proxy` names
/// it: none, the built-in one that only adds Shoal's retries, or a
/// `[machine.proxies]` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Choice {
    Off,
    Retry,
    Named(String),
}

impl Choice {
    const OFF: &str = "none";
    const RETRY: &str = "retry";

    /// The names a `[machine.proxies]` entry may not take.
    pub(crate) const BUILT_IN: [&str; 2] = [Self::OFF, Self::RETRY];

    fn name(&self) -> &str {
        match self {
            Self::Off => Self::OFF,
            Self::Retry => Self::RETRY,
            Self::Named(name) => name,
        }
    }

    /// The `[machine.proxies]` entry this choice names, if it names one.
    pub(crate) fn entry(&self) -> Option<&str> {
        match self {
            Self::Off | Self::Retry => None,
            Self::Named(name) => Some(name),
        }
    }

    /// The proxy this choice names among `defined`; none when it is off or
    /// names no entry there.
    pub(crate) fn proxy(
        &self,
        defined: &std::collections::BTreeMap<String, Proxy>,
    ) -> Option<Proxy> {
        match self {
            Self::Off => None,
            Self::Retry => Some(Proxy {
                upstream: None,
                key: None,
            }),
            Self::Named(name) => defined.get(name).cloned(),
        }
    }
}

impl Serialize for Choice {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Choice {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            Self::OFF => Self::Off,
            Self::RETRY => Self::Retry,
            name => Self::Named(name.to_owned()),
        })
    }
}

pub const KEY_HEADER: &str = "x-shoal-proxy-key";

/// The environment is the agent's alone, while any local user can read its
/// command line.
pub(crate) const KEY_VARIABLE: &str = "SHOAL_PROXY_KEY";

#[cfg(test)]
mod tests;
