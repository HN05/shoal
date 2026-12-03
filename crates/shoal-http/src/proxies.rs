//! The proxies requests go through, as curl takes them from the
//! environment.
use anyhow::{Context, Result};
use reqwest::{ClientBuilder, NoProxy, Proxy};

/// Builds the proxy for one kind of request from its URL.
type ProxyFor = fn(&str) -> reqwest::Result<Proxy>;

/// Proxy URLs by the requests they carry, and the hosts none carries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proxies {
    pub https: Option<String>,
    pub http: Option<String>,
    /// For requests the scheme's own proxy does not carry.
    pub all: Option<String>,
    /// A comma-separated list of hosts and domains reached directly.
    pub exempt: Option<String>,
}

impl Proxies {
    /// The proxies the environment variables curl honors name, given each
    /// variable's value by `variable`. A lowercase name wins over its
    /// uppercase one.
    pub fn from_variables(variable: impl Fn(&str) -> Option<String>) -> Self {
        let read = |name: &str| {
            (variable(name).or_else(|| variable(&name.to_ascii_uppercase())))
                .filter(|value| !value.trim().is_empty())
        };
        Self {
            https: read("https_proxy"),
            http: read("http_proxy"),
            all: read("all_proxy"),
            exempt: read("no_proxy"),
        }
    }

    /// `builder`, sending through these proxies and no others.
    pub(crate) fn apply(&self, builder: ClientBuilder) -> Result<ClientBuilder> {
        let mut builder = builder.no_proxy();
        let exempt = self.exempt.as_deref().and_then(NoProxy::from_string);
        let proxies: [(&str, &Option<String>, ProxyFor); 3] = [
            ("https_proxy", &self.https, |url| Proxy::https(url)),
            ("http_proxy", &self.http, |url| Proxy::http(url)),
            ("all_proxy", &self.all, |url| Proxy::all(url)),
        ];
        // reqwest takes the first proxy that carries a request.
        for (variable, url, proxy) in proxies {
            if let Some(url) = url {
                // Named by its variable: the URL may hold a password.
                let proxy = proxy(url).with_context(|| format!("invalid {variable}"))?;
                builder = builder.proxy(proxy.no_proxy(exempt.clone()));
            }
        }
        Ok(builder)
    }
}

#[cfg(test)]
mod tests;
