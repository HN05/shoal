//! Sending every request to one server instead of its own host, such as a
//! scripted forge a test runs on a loopback port.
use reqwest::{
    Request, Url,
    header::{HeaderName, HeaderValue},
};

/// The header that names the URL a diverted request was for.
pub const DIVERTED_FROM: HeaderName = HeaderName::from_static("x-diverted-from");

/// Where requests go instead of their own hosts.
#[derive(Debug, Clone)]
pub(crate) struct Diversion(Url);

impl Diversion {
    pub(crate) fn to(server: Url) -> Self {
        Self(server)
    }

    /// Send `request` to the server instead, naming its own URL in
    /// [`DIVERTED_FROM`]. A request to a loopback host stays as it is, since
    /// a server there already stands in for a remote one.
    pub(crate) fn apply(&self, request: &mut Request) {
        if loopback(request.url()) {
            return;
        }
        let original = request.url().clone();
        let url = request.url_mut();
        // Setting the scheme, host and port of a URL that has a host fails
        // only for schemes other than HTTP and HTTPS, which no client sends.
        let _ = url.set_scheme(self.0.scheme());
        let _ = url.set_host(self.0.host_str());
        let _ = url.set_port(self.0.port_or_known_default());
        if let Ok(value) = HeaderValue::from_str(original.as_str()) {
            request.headers_mut().insert(DIVERTED_FROM, value);
        }
    }
}

/// Whether `url` names this machine.
fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

#[cfg(test)]
mod tests;
