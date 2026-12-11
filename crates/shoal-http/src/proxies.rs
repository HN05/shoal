use std::sync::Arc;

use hyper_util::client::proxy::matcher::Matcher;
use reqwest::{ClientBuilder, NoProxy, Proxy, Url};

type ProxyFor = fn(&str) -> reqwest::Result<Proxy>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proxies {
    pub https: Option<String>,
    pub http: Option<String>,
    pub all: Option<String>,
    pub exempt: Option<String>,
}

pub(crate) struct Routes {
    pub builder: ClientBuilder,
    pub hosts: Vec<String>,
    pub broken: Broken,
}

/// The unreadable proxies, and the requests they would carry, which fail
/// rather than go around them.
#[derive(Clone)]
pub(crate) struct Broken {
    pub carriers: Carriers,
    proxied: Arc<Matcher>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Carriers {
    pub https: Option<&'static str>,
    pub http: Option<&'static str>,
}

impl Proxies {
    /// A lowercase name wins over its uppercase one.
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

    pub(crate) fn apply(&self, builder: ClientBuilder) -> Routes {
        let mut builder = builder.no_proxy();
        let exempt = self.exempt.as_deref().and_then(NoProxy::from_string);
        let proxies: [(&'static str, &Option<String>, ProxyFor); 3] = [
            ("https_proxy", &self.https, |url| Proxy::https(url)),
            ("http_proxy", &self.http, |url| Proxy::http(url)),
            ("all_proxy", &self.all, |url| Proxy::all(url)),
        ];
        let (mut hosts, mut unreadable) = (Vec::new(), Vec::new());
        // reqwest takes the first proxy that carries a request.
        for (variable, url, proxy) in proxies {
            let Some(url) = url else { continue };
            match proxy(url).ok().filter(|_| usable(url)) {
                Some(proxy) => {
                    builder = builder.proxy(proxy.no_proxy(exempt.clone()));
                    hosts.extend(proxy_host(url));
                }
                None => unreadable.push(variable),
            }
        }
        let broken = |scheme| {
            self.carrier(scheme)
                .filter(|carrier| unreadable.contains(carrier))
        };
        let proxied = Matcher::builder()
            .all("http://proxy.invalid")
            .no(self.exempt.clone().unwrap_or_default())
            .build();
        Routes {
            builder,
            hosts,
            broken: Broken {
                carriers: Carriers {
                    https: broken("https"),
                    http: broken("http"),
                },
                proxied: Arc::new(proxied),
            },
        }
    }

    fn carrier(&self, scheme: &str) -> Option<&'static str> {
        let own = match scheme {
            "https" => (self.https.is_some()).then_some("https_proxy"),
            _ => (self.http.is_some()).then_some("http_proxy"),
        };
        own.or((self.all.is_some()).then_some("all_proxy"))
    }
}

impl Broken {
    pub(crate) fn of(&self, url: &Url) -> Option<&'static str> {
        let carrier = match url.scheme() {
            "https" => self.carriers.https,
            _ => self.carriers.http,
        }?;
        let destination = format!("{}://{}", url.scheme(), url.host_str()?);
        let destination = destination.parse::<http::Uri>().ok()?;
        self.proxied.intercept(&destination).map(|_| carrier)
    }
}

/// Whether reqwest's matcher takes the proxy at `url`; it drops one whose
/// scheme it cannot use, such as `ftp`, which would send requests direct.
fn usable(url: &str) -> bool {
    let matcher = Matcher::builder().all(url).build();
    let anywhere = http::Uri::from_static("https://forge.invalid/");
    matcher.intercept(&anywhere).is_some()
}

fn proxy_host(url: &str) -> Option<String> {
    let parsed = Url::parse(url)
        .ok()
        .filter(|url| url.has_host())
        .or_else(|| Url::parse(&format!("http://{url}")).ok())?;
    parsed.host_str().map(str::to_ascii_lowercase)
}

#[cfg(test)]
mod tests;
