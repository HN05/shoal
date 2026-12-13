use futures_util::{SinkExt as _, StreamExt as _};
use shoal_http::Proxies;
use tokio::{
    io::{AsyncBufReadExt as _, BufReader},
    net::TcpListener,
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Callback, ErrorResponse, Request, Response},
    },
};

use super::*;
use crate::gateway::{Web, relay::Sent};

struct RelayRequest;

impl Callback for RelayRequest {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        assert_eq!(request.uri(), "http://gateway.invalid/relay");
        Ok(response)
    }
}

async fn proxy(variable: &str) -> (TcpListener, Web) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxies = Proxies::from_variables(|name| {
        (name == variable).then(|| format!("http://{}", listener.local_addr().unwrap()))
    });
    (listener, Web::new(Client::new(&proxies).unwrap()))
}

#[tokio::test]
async fn the_http_proxy_carries_relay_frames_both_ways() {
    let (listener, web) = proxy("http_proxy").await;
    let proxy = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_hdr_async(stream, RelayRequest).await.unwrap();
        assert_eq!(
            socket.next().await.unwrap().unwrap(),
            Message::binary(vec![1])
        );
        socket.send(Message::binary(vec![2])).await.unwrap();
    });
    let mut socket = web.socket("ws://gateway.invalid/relay").await.unwrap();
    socket.send(Sent::Bytes(vec![1])).await.unwrap();
    assert_eq!(socket.next().await.unwrap().unwrap(), vec![2]);
    proxy.await.unwrap();
}

#[tokio::test]
async fn the_https_proxy_receives_a_tunnel_request_for_the_secure_relay() {
    let (listener, web) = proxy("https_proxy").await;
    let proxy = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).await.unwrap();
        line
    });
    assert!(
        web.socket("wss://gateway.invalid:8443/relay")
            .await
            .is_err()
    );
    let line = tokio::time::timeout(std::time::Duration::from_secs(30), proxy)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(line, "CONNECT gateway.invalid:8443 HTTP/1.1\r\n");
}

#[test]
fn the_relay_must_accept_the_key_and_only_the_requested_protocol() {
    let mut headers = HeaderMap::new();
    headers.insert(CONNECTION, "keep-alive, Upgrade".parse().unwrap());
    headers.insert(UPGRADE, "WebSocket".parse().unwrap());
    headers.insert(
        SEC_WEBSOCKET_ACCEPT,
        derive_accept_key(b"key").parse().unwrap(),
    );
    verify(&headers, "key").unwrap();
    assert!(verify(&headers, "other").is_err());
    for name in [SEC_WEBSOCKET_EXTENSIONS, SEC_WEBSOCKET_PROTOCOL] {
        let mut unsolicited = headers.clone();
        unsolicited.insert(name, "extra".parse().unwrap());
        assert!(verify(&unsolicited, "key").is_err(), "{unsolicited:?}");
    }
    headers.remove(CONNECTION);
    assert!(verify(&headers, "key").is_err());
}
