//! The gateway's HTTP listener on `[machine.gateway] listen`. It handles no
//! TLS, which a proxy or tunnel in front of it provides.
use std::{convert::Infallible, sync::Arc, time::Duration};

use anyhow::Result;
use hyper::service::service_fn;
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Notify, OwnedSemaphorePermit, Semaphore},
};

use crate::Gateway;

/// How long a client may take to send its first request, and then each
/// request's headers; and how long an HTTP/2 client has to answer a ping.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The most connections the listener serves at once; more wait.
const MAX_CONNECTIONS: usize = 1024;

/// Serve each connection to `listener` until accepting fails.
pub(crate) async fn serve(gateway: Arc<Gateway>, listener: TcpListener) -> Result<()> {
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let permit = (connections.clone().acquire_owned().await).expect("never closed");
        let (stream, _) = listener.accept().await?;
        tokio::spawn(connection(gateway.clone(), stream, permit));
    }
}

/// Answer the requests on `stream`, in HTTP/1.1 or HTTP/2, holding
/// `permit` until it closes, through the relay an upgrade carries.
async fn connection(gateway: Arc<Gateway>, stream: TcpStream, permit: OwnedSemaphorePermit) {
    let permit = Arc::new(permit);
    let requested = Arc::new(Notify::new());
    let service = service_fn({
        let requested = requested.clone();
        move |request| {
            requested.notify_one();
            let (gateway, permit) = (gateway.clone(), permit.clone());
            async move { Ok::<_, Infallible>(crate::routes::respond(gateway, request, permit).await) }
        }
    });
    let builder = builder();
    let connection = builder.serve_connection_with_upgrades(TokioIo::new(stream), service);
    tokio::select! {
        _ = connection => {}
        () = unrequested(&requested) => {}
    }
}

/// The listener's protocols: HTTP/1.1, whose upgrades carry relays, and
/// HTTP/2 without TLS, which a proxy may speak to it.
fn builder() -> auto::Builder<TokioExecutor> {
    let mut builder = auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(READ_TIMEOUT);
    // The pings end a connection whose client went away, which no read
    // timeout of HTTP/2's would.
    builder
        .http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(READ_TIMEOUT)
        .keep_alive_timeout(READ_TIMEOUT);
    builder
}

/// Wait until `READ_TIMEOUT` passes before `requested` names a request, and
/// forever once one does. Neither telling the protocols apart nor HTTP/2
/// times out a client that sends nothing, so this ends its connection.
async fn unrequested(requested: &Notify) {
    if tokio::time::timeout(READ_TIMEOUT, requested.notified())
        .await
        .is_ok()
    {
        std::future::pending().await
    }
}

#[cfg(test)]
mod tests;
