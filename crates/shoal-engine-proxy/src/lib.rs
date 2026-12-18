//! A container runtime's Engine API on a Unix socket of its own. The proxy
//! forwards every request to the runtime, hijacked attach and exec streams
//! included, and has its owner record what each create makes before the
//! runtime makes it.
pub mod creates;
mod forward;

use std::{future::Future, path::PathBuf, sync::Arc};

use tokio::net::UnixListener;

/// What keeps the record of the proxy's creates.
pub trait Recorder: Send + Sync + 'static {
    /// Record `created`, which the runtime is about to make. An error
    /// refuses the create, which then never reaches the runtime.
    fn record(&self, created: creates::Created) -> impl Future<Output = anyhow::Result<()>> + Send;
}

/// Serve the API on `listener`, forwarding each request to the runtime's
/// socket at `upstream`, until accepting a connection fails.
pub async fn serve<R: Recorder>(
    listener: UnixListener,
    upstream: PathBuf,
    recorder: R,
) -> std::io::Result<()> {
    let proxy = Arc::new(forward::Proxy { upstream, recorder });
    loop {
        let (stream, _) = listener.accept().await?;
        tokio::spawn(forward::serve_connection(proxy.clone(), stream));
    }
}

#[cfg(test)]
mod tests;
