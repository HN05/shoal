//! The HTTP client every request of the daemon goes through, to the forges
//! and for the releases the daemon and the hub install, built once at
//! startup with the proxies the daemon's environment names, as curl reads
//! them.
use anyhow::{Context, Result};
use shoal_http::{Client, Proxies};
use shoal_protocol::env::{Environment, TEST_FORGE};

/// How the daemon's requests travel.
#[derive(Debug, PartialEq, Eq)]
enum Route {
    /// To each host, through these proxies.
    Proxied(Proxies),
    /// To the scripted forge at this URL, without a proxy, so none carries
    /// them off the machine.
    Diverted(String),
}

/// The client for the requests of a daemon that inherited
/// `inherited`.
pub(super) fn from_environment(inherited: &Environment) -> Result<Client> {
    let variable = |name: &str| inherited.var(name).map(ToOwned::to_owned);
    match route(variable, cfg!(debug_assertions)) {
        Route::Proxied(proxies) => Client::new(&proxies),
        Route::Diverted(server) => {
            let server = server
                .parse()
                .with_context(|| format!("{TEST_FORGE} is not a URL"))?;
            Ok(Client::new(&Proxies::default())?.diverting(server))
        }
    }
}

/// The route the environment `variable` reads gives requests. Only a
/// `debug` build heeds [`TEST_FORGE`].
fn route(variable: impl Fn(&str) -> Option<String>, debug: bool) -> Route {
    match variable(TEST_FORGE).filter(|_| debug) {
        Some(server) => Route::Diverted(server),
        None => Route::Proxied(Proxies::from_variables(variable)),
    }
}

#[cfg(test)]
mod tests;
