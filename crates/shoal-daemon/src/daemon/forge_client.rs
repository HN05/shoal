//! The HTTP client every forge request of the daemon goes through, built
//! once at startup with the proxies the environment names, as curl reads
//! them.
use anyhow::{Context, Result};
use shoal_http::{Client, Proxies};
use shoal_protocol::env::TEST_FORGE;

/// The client for the daemon's forge requests. A debug build sends them,
/// without a proxy, to the scripted forge [`TEST_FORGE`] names, when it
/// names one.
pub(super) fn from_environment() -> Result<Client> {
    if let Some(server) = test_forge() {
        let server = server
            .parse()
            .with_context(|| format!("{TEST_FORGE} is not a URL"))?;
        return Ok(Client::new(&Proxies::default())?.diverting(server));
    }
    Client::new(&Proxies::from_variables(|name| std::env::var(name).ok()))
}

/// The scripted forge a debug build sends its forge requests to.
fn test_forge() -> Option<String> {
    (cfg!(debug_assertions))
        .then(|| std::env::var(TEST_FORGE).ok())
        .flatten()
}
