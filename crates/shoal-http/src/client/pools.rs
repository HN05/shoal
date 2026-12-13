use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result};
use reqwest::{Request, header::UPGRADE, redirect::Policy};
use rustls_platform_verifier::BuilderVerifierExt as _;

use super::{Client, Failure};
use crate::{
    Proxies,
    holds::Holds,
    resolver::{Lookup, Resolver, Shared, SystemLookup},
};

/// Bounds connecting and the TLS handshake, so a host that drops
/// connections goes on hold well before a request's own timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

impl Client {
    pub fn new(proxies: &Proxies) -> Result<Self> {
        Self::resolving(proxies, Arc::new(SystemLookup))
    }

    pub fn resolving(proxies: &Proxies, lookup: Arc<dyn Lookup>) -> Result<Self> {
        let resolver = Arc::new(Resolver::new(lookup));
        let routes = proxies.apply(builder(resolver.clone(), tls()?));
        let http = (routes.builder.build()).context("build the HTTP client")?;
        Ok(Self {
            http,
            upgrades: Arc::default(),
            proxy_settings: Arc::new(proxies.clone()),
            resolver,
            holds: Holds::default(),
            proxy_hosts: routes.hosts.into(),
            broken: routes.broken,
            diversion: None,
        })
    }

    pub(super) fn pool_for(&self, request: &Request) -> Result<&reqwest::Client, Failure> {
        if request.headers().contains_key(UPGRADE) {
            self.upgrade_client()
                .map_err(|error| Failure::Other(format!("{error:#}")))
        } else {
            Ok(&self.http)
        }
    }

    fn upgrade_client(&self) -> Result<&reqwest::Client> {
        if let Some(client) = self.upgrades.get() {
            return Ok(client);
        }
        let mut config = tls()?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let builder = builder(self.resolver.clone(), config).http1_only();
        let client = self.proxy_settings.apply(builder).builder.build()?;
        Ok(self.upgrades.get_or_init(|| client))
    }
}

fn builder(resolver: Arc<Resolver>, tls: rustls::ClientConfig) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .dns_resolver(Arc::new(Shared(resolver)))
        // Callers follow redirects themselves, deciding per request.
        .redirect(Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(concat!("shoal/", env!("CARGO_PKG_VERSION")))
}

fn tls() -> Result<rustls::ClientConfig> {
    #[expect(
        deprecated,
        reason = "ring lacks post-quantum key exchange; aws-lc-rs, which has it, builds C on every target"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = (rustls::ClientConfig::builder_with_provider(provider))
        .with_safe_default_protocol_versions()
        .context("choose the TLS versions")?
        .with_platform_verifier()
        .context("load the system's trust store")?
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(tls)
}
