use shoal_protocol::{
    gateway::{Provider, Settings},
    paths::Paths,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;
use crate::{daemon::Credentialed, provider, sign_in::SignIns};

/// The address of a gateway that answers no request it needs a daemon or
/// a provider for.
async fn gateway(state: &std::path::Path) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let settings = Settings {
        listen: address,
        url: format!("http://{address}").parse().unwrap(),
        accounts: Vec::new(),
        provider: Provider {
            issuer: "http://127.0.0.1:9".parse().unwrap(),
            client_id: "shoal".into(),
            client_secret: "secret".to_owned().into(),
        },
    };
    let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None)).unwrap();
    let gateway = Gateway {
        daemon: Credentialed::new(Paths::for_test(state), "credential".to_owned().into()),
        provider: provider::Provider::new(http, settings.provider.clone()),
        settings,
        sign_ins: SignIns::default(),
    };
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
    let closed = tokio::time::timeout(READ_TIMEOUT * 10, stream.read_to_end(&mut rest)).await;
    closed.is_ok_and(|read| read.is_ok())
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_sends_nothing_closes() {
    assert!(closes_after(b"").await);
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_stops_inside_an_http2_preface_closes() {
    assert!(closes_after(b"PRI * HTTP/2.0\r\n").await);
}
