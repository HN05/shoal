use shoal_core::test_support::stalls;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;
use crate::sign_in::SignIns;

/// The address of a gateway that answers no request it needs a daemon or
/// a provider for.
async fn gateway(state: &std::path::Path) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let gateway = Gateway::alone(state, address, SignIns::default());
    tokio::spawn(serve(Arc::new(gateway), listener));
    address
}

/// Whether the gateway closes a connection that sends `sent` and nothing
/// more.
async fn closes_after(sent: &[u8]) -> bool {
    let state = tempfile::tempdir().unwrap();
    let mut stream = TcpStream::connect(gateway(state.path()).await)
        .await
        .unwrap();
    stream.write_all(sent).await.unwrap();
    let mut rest = Vec::new();
    let closed = stalls::within(READ_TIMEOUT * 10, stream.read_to_end(&mut rest)).await;
    closed.is_some_and(|read| read.is_ok())
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_sends_nothing_closes() {
    assert!(closes_after(b"").await);
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_stops_inside_an_http2_preface_closes() {
    assert!(closes_after(b"PRI * HTTP/2.0\r\n").await);
}
