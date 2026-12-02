use std::sync::Arc;

use http_body_util::Empty;
use hyper::{Request, Response, StatusCode, Version, body::Bytes, body::Incoming};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::json;
use shoal_protocol::hub::pairing::INSTALL_PATH;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

use super::{READ_TIMEOUT, opening};
use crate::{
    Hub,
    config::Config,
    stand_in::{self, HANG, StandIn},
};

#[test]
fn an_opening_names_its_protocol_and_hello_whatever_else_it_holds() {
    let request =
        json!({"protocol": 7, "id": 1, "method": {"hub_link": {"anything": true}}, "new": 1});
    let (protocol, hello) = opening(request).unwrap();
    assert_eq!(protocol, 7);
    assert_eq!(hello, json!({"anything": true}));
}

#[test]
fn a_request_that_opens_no_link_is_refused() {
    assert!(opening(json!({"protocol": 7, "method": "status"})).is_err());
    assert!(opening(json!({"method": {"hub_link": {}}})).is_err());
}

/// A connection to the listener serving `hub`, from a client that holds it
/// open.
async fn connect(hub: &Arc<Hub>) -> TcpStream {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let hub = hub.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let permit = Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap());
        super::serve(hub, Arc::new(StandIn::default()), stream, permit).await;
    });
    TcpStream::connect(address).await.unwrap()
}

/// The listener's response to `request`, sent over HTTP/2 without TLS.
pub(crate) async fn over_h2<B>(hub: &Arc<Hub>, request: Request<B>) -> Response<Incoming>
where
    B: hyper::body::Body<Data = Bytes, Error: std::error::Error + Send + Sync>
        + Send
        + Unpin
        + 'static,
{
    let stream = connect(hub).await;
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .unwrap();
    tokio::spawn(connection);
    let response = sender.send_request(request);
    tokio::time::timeout(HANG, response).await.unwrap().unwrap()
}

async fn hub() -> (tempfile::TempDir, Arc<Hub>) {
    let root = tempfile::tempdir().unwrap();
    let config = "[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";
    let hub = stand_in::hub(&root, Config::from_toml(config).unwrap()).await;
    (root, hub)
}

#[tokio::test]
async fn an_h2c_client_gets_the_installer() {
    let (_root, hub) = hub().await;
    let request = Request::get(format!("http://hub{INSTALL_PATH}"))
        .body(Empty::new())
        .unwrap();
    let response = over_h2(&hub, request).await;
    assert_eq!(response.version(), Version::HTTP_2);
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_sends_no_request_ends() {
    let (_root, hub) = hub().await;
    let preface = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
    // Nothing; part of HTTP/2's preface, before the listener can tell the
    // protocols apart; and the whole preface, without a request.
    for sent in [&b""[..], &preface[..10], &preface[..]] {
        let mut client = connect(&hub).await;
        client.write_all(sent).await.unwrap();
        let started = tokio::time::Instant::now();
        let mut received = Vec::new();
        let read = client.read_to_end(&mut received);
        tokio::time::timeout(HANG, read).await.unwrap().unwrap();
        assert!(started.elapsed() >= READ_TIMEOUT);
    }
}
