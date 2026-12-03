//! The HTTP client every forge request of the daemon goes through, built
//! once at startup with the proxies the environment names, as curl reads
//! them.
use anyhow::Result;
use shoal_http::{Client, Proxies};

/// The client for the daemon's forge requests.
pub(super) fn from_environment() -> Result<Client> {
    Client::new(&Proxies::from_variables(|name| std::env::var(name).ok()))
}
