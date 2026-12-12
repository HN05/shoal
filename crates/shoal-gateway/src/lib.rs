//! Shoal's gateway: the process through which apps without a daemon sign
//! in and reach Shoal, as a client of its own daemon. `docs/design/gateway.md`
//! describes it.
use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_protocol::{gateway::Startup, paths::Paths, protocol};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    net::TcpListener,
};

mod cors;
mod daemon;
mod listener;
mod pages;
mod provider;
mod random;
mod relay;
mod responses;
mod routes;
mod sign_in;
mod tokens;

/// What every request of the gateway reads: the daemon it calls, the
/// provider it signs people in with, what it runs with and the sign-ins
/// under way.
pub(crate) struct Gateway {
    daemon: daemon::Credentialed,
    provider: provider::Provider,
    settings: shoal_protocol::gateway::Settings,
    sign_ins: sign_in::SignIns,
}

/// Read what the daemon writes to the gateway's `input`, listen where it
/// says, and serve until the listener fails or the daemon closes `input`,
/// as its exit does. `http` sends the requests to the provider.
pub async fn run(
    paths: Paths,
    http: shoal_http::Client,
    mut input: impl AsyncRead + Unpin,
) -> Result<()> {
    let startup: Startup = (protocol::read(&mut input).await)
        .context("read the startup the daemon writes to the gateway")?;
    let address = startup.settings.listen;
    let listener = TcpListener::bind(address)
        .await
        .with_context(|| format!("listen on {address}"))?;
    tokio::select! {
        served = serve(paths, http, startup, listener) => served,
        () = closed(input) => Ok(()),
    }
}

/// Serve the gateway `startup` describes on `listener`, calling the daemon
/// of `paths`.
pub async fn serve(
    paths: Paths,
    http: shoal_http::Client,
    startup: Startup,
    listener: TcpListener,
) -> Result<()> {
    let Startup {
        credential,
        settings,
    } = startup;
    let gateway = Gateway {
        daemon: daemon::Credentialed::new(paths, credential),
        provider: provider::Provider::new(http, settings.provider.clone()),
        settings,
        sign_ins: sign_in::SignIns::default(),
    };
    listener::serve(Arc::new(gateway), listener).await
}

/// Wait until the daemon closes `input`, which it holds open while it runs.
async fn closed(mut input: impl AsyncRead + Unpin) {
    let mut rest = [0u8; 64];
    while input.read(&mut rest).await.is_ok_and(|read| read > 0) {}
}

/// Write `message` to standard error, which the daemon that started the
/// gateway keeps in its log.
fn log(message: &str) {
    eprintln!("gateway: {message}");
}

#[cfg(test)]
impl Gateway {
    /// A gateway at `address` whose daemon's state is `state` and whose
    /// provider nobody serves, for what needs neither.
    fn alone(
        state: &std::path::Path,
        address: std::net::SocketAddr,
        sign_ins: sign_in::SignIns,
    ) -> Self {
        let settings = shoal_protocol::gateway::Settings {
            listen: address,
            url: shoal_protocol::gateway::WebUrl::of_listener(address),
            accounts: Vec::new(),
            provider: shoal_protocol::gateway::Provider {
                issuer: "http://127.0.0.1:9".parse().expect("a URL"),
                client_id: "shoal".into(),
                client_secret: "secret".to_owned().into(),
            },
        };
        let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None))
            .expect("an HTTP client");
        Self {
            daemon: daemon::Credentialed::new(
                Paths::for_test(state),
                "credential".to_owned().into(),
            ),
            provider: provider::Provider::new(http, settings.provider.clone()),
            settings,
            sign_ins,
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
shoal_core::prepare_test_process!();
