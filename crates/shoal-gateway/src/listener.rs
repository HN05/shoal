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
    sync::{OwnedSemaphorePermit, Semaphore},
};

use crate::Gateway;

/// How long a client may take to send a request's headers.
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
    let service = service_fn(move |request| {
        let (gateway, permit) = (gateway.clone(), permit.clone());
        async move { Ok::<_, Infallible>(crate::routes::respond(gateway, request, permit).await) }
    });
    let mut builder = auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(READ_TIMEOUT);
    let connection = builder.serve_connection_with_upgrades(TokioIo::new(stream), service);
    let _ = connection.await;
}
