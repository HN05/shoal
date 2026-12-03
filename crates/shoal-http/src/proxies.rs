//! The proxies requests go through, as curl takes them from the
//! environment.
use reqwest::{ClientBuilder, NoProxy, Proxy, Url};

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

/// What a client builder sends through once [`Proxies::apply`] set it up.
pub(crate) struct Routes {
    pub builder: ClientBuilder,
    /// The hosts of the proxies, whose addresses a client resolves too.
    pub hosts: Vec<String>,
    pub broken: Broken,
}

/// The variable that names an unreadable proxy for each kind of request it
/// would carry. Such a request fails rather than go around the proxy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Broken {
    pub https: Option<&'static str>,
    pub http: Option<&'static str>,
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

    /// `builder`, sending through the proxies that can be read and no
    /// others, with what they leave out.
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
            match proxy(url) {
                Ok(proxy) => {
                    builder = builder.proxy(proxy.no_proxy(exempt.clone()));
                    hosts.extend(proxy_host(url));
                }
                Err(_) => unreadable.push(variable),
            }
        }
        let broken = |scheme| {
            self.carrier(scheme)
                .filter(|carrier| unreadable.contains(carrier))
        };
        Routes {
            builder,
            hosts,
            broken: Broken {
                https: broken("https"),
                http: broken("http"),
            },
        }
    }

    /// The variable whose proxy carries requests of `scheme`, if any. A
    /// host the exemptions name goes direct whatever this says, which
    /// reqwest decides and does not tell.
    fn carrier(&self, scheme: &str) -> Option<&'static str> {
        let own = match scheme {
            "https" => (self.https.is_some()).then_some("https_proxy"),
            _ => (self.http.is_some()).then_some("http_proxy"),
        };
        own.or((self.all.is_some()).then_some("all_proxy"))
    }
}

impl Broken {
    /// The unreadable variable that names the proxy for a request of
    /// `scheme`, if any.
    pub(crate) fn of(&self, scheme: &str) -> Option<&'static str> {
        match scheme {
            "https" => self.https,
            _ => self.http,
        }
    }
}

/// The host of the proxy at `url`, which may leave out its scheme.
fn proxy_host(url: &str) -> Option<String> {
    let parsed = Url::parse(url)
        .ok()
        .filter(|url| url.has_host())
        .or_else(|| Url::parse(&format!("http://{url}")).ok())?;
    parsed.host_str().map(str::to_ascii_lowercase)
}

#[cfg(test)]
mod tests;
