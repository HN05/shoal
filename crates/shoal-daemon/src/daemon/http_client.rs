use anyhow::{Context, Result};
use shoal_http::{Client, Proxies};
use shoal_protocol::env::{Environment, TEST_FORGE};

#[derive(Debug, PartialEq, Eq)]
enum Route {
    Proxied(Proxies),
    /// Without a proxy, so none carries the requests off the machine.
    Diverted(String),
}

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

fn route(variable: impl Fn(&str) -> Option<String>, debug: bool) -> Route {
    match variable(TEST_FORGE).filter(|_| debug) {
        Some(server) => Route::Diverted(server),
        None => Route::Proxied(Proxies::from_variables(variable)),
    }
}

#[cfg(test)]
mod tests;
