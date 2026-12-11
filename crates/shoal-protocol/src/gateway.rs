//! What the daemon gives the gateway it starts, as
//! `docs/design/gateway.md` describes.
use std::{fmt, net::SocketAddr, str::FromStr};

use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::text_key;

use crate::devices::{GatewayCredential, secret};

/// An `http` or `https` URL without a query or fragment, such as the
/// gateway's public address or its provider's issuer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WebUrl(String);

impl WebUrl {
    pub fn of_listener(address: SocketAddr) -> Self {
        Self(format!("http://{address}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// This URL with `path`, which starts with `/`, after its own path.
    pub fn join(&self, path: &str) -> String {
        format!("{}{path}", self.0)
    }

    /// The origin, its scheme and authority, without the path.
    pub fn origin(&self) -> &str {
        let (scheme, rest) = self.0.split_once("://").expect("a parsed URL has a scheme");
        let authority = rest.split('/').next().unwrap_or(rest);
        &self.0[..scheme.len() + "://".len() + authority.len()]
    }
}

impl FromStr for WebUrl {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let Some((scheme, rest)) = text.split_once("://") else {
            bail!("a URL starts with http:// or https://, not {text}");
        };
        ensure!(
            scheme == "http" || scheme == "https",
            "a URL starts with http:// or https://, not {scheme}://"
        );
        let authority = rest.split('/').next().unwrap_or(rest);
        ensure!(!authority.is_empty(), "the URL {text} names no host");
        ensure!(
            !rest.contains(['?', '#']) && !rest.contains(char::is_whitespace),
            "the URL {text} has a query, fragment or space"
        );
        Ok(Self(format!("{scheme}://{}", rest.trim_end_matches('/'))))
    }
}

impl fmt::Display for WebUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

text_key!(WebUrl);

secret!(
    /// The secret the gateway signs in to its provider with.
    ClientSecret
);

/// What the gateway runs with, which the daemon reads from config and
/// writes to the gateway's standard input when it starts it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Startup {
    pub credential: GatewayCredential,
    pub settings: Settings,
}

/// What `[machine.gateway]` sets, with its values read. A change restarts
/// the gateway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Settings {
    pub listen: SocketAddr,
    /// The gateway's public address, which apps and the provider reach.
    pub url: WebUrl,
    /// The provider's usernames that may sign in.
    pub accounts: Vec<String>,
    pub provider: Provider,
}

/// The OpenID Connect provider the gateway signs people in with, as a
/// confidential client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Provider {
    pub issuer: WebUrl,
    pub client_id: String,
    pub client_secret: ClientSecret,
}

#[cfg(test)]
mod tests;
