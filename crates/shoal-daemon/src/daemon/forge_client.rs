//! The HTTP client every forge request of the daemon goes through, built
//! once at startup with the proxies the environment names, as curl reads
//! them.
use anyhow::Result;
use shoal_http::{Client, Proxies};

use super::log;

/// The client for the daemon's forge requests. Proxy settings it cannot
/// read are logged and left out, so the daemon still starts.
pub(super) fn from_environment() -> Result<Client> {
    let proxies = Proxies::from_variables(|name| std::env::var(name).ok());
    Client::new(&proxies).or_else(|error| {
        log!("forge requests go without a proxy: {error:#}");
        Client::new(&Proxies::default())
    })
}
