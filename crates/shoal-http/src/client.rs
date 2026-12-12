use std::{error::Error as _, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use reqwest::{Method, Request, RequestBuilder, Response, Url, redirect::Policy};
use rustls_platform_verifier::BuilderVerifierExt as _;
use tokio::time::Instant;

use crate::{
    diversion::Diversion,
    holds::{Admission, Holds, Unreachable},
    proxies::{Broken, Proxies},
    resolver::{Lookup, LookupFailed, Resolver, Shared, SystemLookup},
    tail::Tail,
};

/// Bounds connecting and the TLS handshake, so a host that drops
/// connections goes on hold well before a request's own timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_BOUND: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    resolver: Arc<Resolver>,
    holds: Holds,
    proxies: Arc<[String]>,
    broken: Broken,
    diversion: Option<Diversion>,
}

#[derive(Debug)]
pub enum Failure {
    Unreachable(Unreachable),
    Unsent(String),
    Interrupted(String),
    TooLarge(usize),
    Other(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(unreachable) => unreachable.fmt(f),
            Self::Unsent(message) | Self::Interrupted(message) | Self::Other(message) => {
                f.write_str(message)
            }
            Self::TooLarge(bound) => write!(f, "the response is longer than {bound} bytes"),
        }
    }
}

impl std::error::Error for Failure {}

impl Client {
    pub fn new(proxies: &Proxies) -> Result<Self> {
        Self::resolving(proxies, Arc::new(SystemLookup))
    }

    pub fn resolving(proxies: &Proxies, lookup: Arc<dyn Lookup>) -> Result<Self> {
        let resolver = Arc::new(Resolver::new(lookup));
        let builder = reqwest::Client::builder()
            .tls_backend_preconfigured(tls()?)
            .dns_resolver(Arc::new(Shared(resolver.clone())))
            // Callers follow redirects themselves, deciding per request.
            .redirect(Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .user_agent(concat!("shoal/", env!("CARGO_PKG_VERSION")));
        let routes = proxies.apply(builder);
        let http = (routes.builder.build()).context("build the HTTP client")?;
        Ok(Self {
            http,
            resolver,
            holds: Holds::default(),
            proxies: routes.hosts.into(),
            broken: routes.broken,
            diversion: None,
        })
    }

    pub fn diverting(self, server: Url) -> Self {
        Self {
            diversion: Some(Diversion::to(server)),
            ..self
        }
    }

    pub fn request(&self, method: Method, url: &str) -> RequestBuilder {
        self.http.request(method, url)
    }

    pub async fn send(&self, mut request: Request) -> Result<Response, Failure> {
        let host = (request.url().host_str())
            .ok_or_else(|| Failure::Other(format!("{} names no host", request.url())))?
            .to_owned();
        if let Some(variable) = self.broken.of(request.url()) {
            return Err(Failure::Other(format!(
                "{variable} is not a valid proxy URL"
            )));
        }
        if let Some(diversion) = &self.diversion {
            diversion.apply(&mut request);
        }
        let bound = request.timeout().copied().unwrap_or(DEFAULT_BOUND);
        let admission =
            (self.holds.admit(&host, Instant::now(), bound)).map_err(Failure::Unreachable)?;
        match self.http.execute(request).await {
            Ok(response) => {
                admission.answered();
                Ok(response)
            }
            Err(error) => Err(self.failed(&host, admission, &error)),
        }
    }

    fn failed(&self, host: &str, admission: Admission, error: &reqwest::Error) -> Failure {
        let message = described(error);
        match Ending::of(error) {
            Ending::LookupFailed => {
                admission.unreached(Instant::now());
                Failure::Unsent(message)
            }
            Ending::ConnectFailed => {
                // The connection may have gone to a proxy instead, which
                // reqwest does not say.
                for host in std::iter::once(host).chain(self.proxies.iter().map(String::as_str)) {
                    self.resolver.expire(host);
                }
                admission.unreached(Instant::now());
                Failure::Unsent(message)
            }
            Ending::Interrupted => Failure::Interrupted(message),
            Ending::Other => Failure::Other(message),
        }
    }
}

enum Ending {
    LookupFailed,
    ConnectFailed,
    Interrupted,
    Other,
}

impl Ending {
    fn of(error: &reqwest::Error) -> Self {
        if looked_up_in_vain(error) {
            Self::LookupFailed
        } else if error.is_connect() {
            Self::ConnectFailed
        } else if error.is_timeout() || error.is_request() || error.is_body() {
            Self::Interrupted
        } else {
            Self::Other
        }
    }
}

pub async fn read_body(mut response: Response, bound: usize) -> Result<Vec<u8>, Failure> {
    if response
        .content_length()
        .is_some_and(|length| length > bound as u64)
    {
        return Err(Failure::TooLarge(bound));
    }
    let mut body = Vec::new();
    // A failure here comes after the request arrived.
    let interrupted = |error: reqwest::Error| Failure::Interrupted(described(&error));
    while let Some(chunk) = response.chunk().await.map_err(interrupted)? {
        if body.len() + chunk.len() > bound {
            return Err(Failure::TooLarge(bound));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub async fn read_body_tail(
    mut response: Response,
    bound: usize,
) -> Result<(Vec<u8>, u64), Failure> {
    let mut tail = Tail::new(bound);
    let interrupted = |error: reqwest::Error| Failure::Interrupted(described(&error));
    while let Some(chunk) = response.chunk().await.map_err(interrupted)? {
        tail.push(&chunk);
    }
    Ok(tail.into_parts())
}

/// The TLS settings of a WebSocket a process opens, such as an app's to a
/// gateway's relay: those of its HTTP requests, over HTTP/1.1 alone, which
/// a WebSocket's upgrade needs.
pub fn websocket_tls() -> Result<Arc<rustls::ClientConfig>> {
    let mut tls = tls()?;
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(tls))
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

fn looked_up_in_vain(error: &reqwest::Error) -> bool {
    let mut source = error.source();
    while let Some(cause) = source {
        if cause.is::<LookupFailed>() {
            return true;
        }
        source = cause.source();
    }
    false
}

/// `error` with each of its causes, which reqwest's message leaves out.
fn described(error: &reqwest::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !message.contains(&cause_text) {
            message = format!("{message}: {cause_text}");
        }
        source = cause.source();
    }
    message
}

#[cfg(test)]
mod tests;
