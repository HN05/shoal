use std::{net::SocketAddr, sync::Arc};

use std::convert::Infallible;

use futures_util::stream;
use http_body_util::{Empty, Full, StreamBody};
use hyper::body::{Bytes, Frame};
use hyper::{Request, StatusCode, Version, header};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{MemberKind, app_servers};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

use super::{TakenNonce, as_http1};
use crate::{
    Hub,
    config::Config,
    identity::{Identity, KeyPair, nonce},
    listener, members,
    stand_in::{self, HANG, StandIn},
    time::UnixTime,
};

/// A server that answers each request with `hi`, sending the head of each
/// it got.
async fn server() -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (heads, received) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).await.unwrap();
                head.push(byte[0]);
            }
            let _ = heads.send(String::from_utf8(head).unwrap());
            let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nhi";
            stream.write_all(answer).await.unwrap();
        }
    });
    (address, received)
}

/// The hub forwarding `/quay/` to `server`, with a paired device.
async fn hub(server: SocketAddr) -> (tempfile::TempDir, Arc<Hub>, MemberId, Identity) {
    let root = tempfile::tempdir().unwrap();
    let hub = forwarding(&root, server).await;
    let device = Identity::new(&KeyPair::generate().unwrap()).unwrap();
    let key = device.public.clone();
    let member = (hub.store)
        .write(move |tx| members::join(tx, MemberKind::Device, "phone", &key))
        .await
        .unwrap();
    (root, hub, member, device)
}

/// The hub over the store in `root`, forwarding `/quay/` to `server`.
async fn forwarding(root: &tempfile::TempDir, server: SocketAddr) -> Arc<Hub> {
    let config = format!(
        "[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n[machine.hub.forward]\n\"/quay/\" = \"{server}\"\n"
    );
    stand_in::hub(root, Config::from_toml(&config).unwrap()).await
}

/// The response the hub's listener gives `request`, its head and body.
async fn respond(hub: &Arc<Hub>, request: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let hub = hub.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let permit = Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap());
        listener::serve(hub, Arc::new(StandIn::default()), stream, permit).await;
    });
    let mut client = TcpStream::connect(address).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    let read = client.read_to_string(&mut response);
    tokio::time::timeout(HANG, read).await.unwrap().unwrap();
    response
}

/// The headers that say `member` signed a request for `target` with
/// `key` now, with `nonce`.
fn signature(
    member: &MemberId,
    key: &Identity,
    target: &str,
    nonce: &str,
) -> [(String, String); 4] {
    let time = UnixTime::now().seconds() as u64;
    let nonce = nonce.parse().unwrap();
    let signed = app_servers::signed(member, time, &nonce, "GET", target);
    [
        (app_servers::MEMBER.into(), member.to_string()),
        (app_servers::TIME.into(), time.to_string()),
        (app_servers::NONCE.into(), nonce.to_string()),
        (app_servers::SIGNATURE.into(), key.sign(&signed).to_string()),
    ]
}

/// A request for `target` that `member` signed with `key` now, with
/// `nonce`.
fn signed(member: &MemberId, key: &Identity, target: &str, nonce: &str) -> String {
    let headers = signature(member, key, target, nonce)
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .concat();
    format!("GET {target} HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n{headers}\r\n")
}

#[tokio::test]
async fn a_paired_device_s_signed_request_reaches_the_server_once() {
    let (address, mut heads) = server().await;
    let (root, hub, member, device) = hub(address).await;
    let fresh = nonce().to_string();
    let request = signed(&member, &device, "/quay/board?view=all", &fresh);
    let response = respond(&hub, request.clone()).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("hi"), "{response}");
    let head = heads.recv().await.unwrap().to_lowercase();
    assert!(head.starts_with("get /quay/board?view=all "), "{head}");
    assert!(head.contains(&format!("shoal-member: {member}")), "{head}");
    assert!(!head.contains(app_servers::SIGNATURE), "{head}");
    // The same request again, as whatever saw it might send it, and
    // again once the hub restarted over the same store.
    let replayed = respond(&hub, request.clone()).await;
    assert!(replayed.starts_with("HTTP/1.1 401"), "{replayed}");
    let restarted = forwarding(&root, address).await;
    let replayed = respond(&restarted, request).await;
    assert!(replayed.starts_with("HTTP/1.1 401"), "{replayed}");
    assert!(heads.try_recv().is_err());
}

#[tokio::test]
async fn a_request_no_paired_member_signed_never_reaches_the_server() {
    let (address, mut heads) = server().await;
    let (_root, hub, member, device) = hub(address).await;
    let stranger = Identity::new(&KeyPair::generate().unwrap()).unwrap();
    let unsigned = "GET /quay/ HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n".to_owned();
    let unknown = signed(
        &MemberId::generate(),
        &stranger,
        "/quay/",
        &nonce().to_string(),
    );
    let forged = signed(&member, &stranger, "/quay/", &nonce().to_string());
    // Signed for another target than it asks for.
    let moved =
        signed(&member, &device, "/quay/a", &nonce().to_string()).replace("/quay/a", "/quay/b");
    // Another device's ID beside the signed one.
    let doubled = signed(&member, &device, "/quay/", &nonce().to_string()).replace(
        "\r\n\r\n",
        &format!(
            "\r\n{}: {}\r\n\r\n",
            app_servers::MEMBER,
            MemberId::generate()
        ),
    );
    for request in [unsigned, unknown, forged, moved, doubled] {
        let response = respond(&hub, request.clone()).await;
        assert!(
            response.starts_with("HTTP/1.1 401"),
            "{request}\n{response}"
        );
    }
    let id = member.clone();
    (hub.store)
        .write(move |tx| members::revoke(tx, &id))
        .await
        .unwrap();
    let revoked = signed(&member, &device, "/quay/", &nonce().to_string());
    let response = respond(&hub, revoked).await;
    assert!(response.starts_with("HTTP/1.1 401"), "{response}");
    let elsewhere = signed(&member, &device, "/other/", &nonce().to_string());
    let response = respond(&hub, elsewhere).await;
    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    assert!(heads.try_recv().is_err());
}

/// A server that upgrades each connection and then echoes what comes.
async fn echo_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_head(&mut stream).await;
        let answer =
            b"HTTP/1.1 101 Switching Protocols\r\nconnection: upgrade\r\nupgrade: echo\r\n\r\n";
        stream.write_all(answer).await.unwrap();
        let (mut reader, mut writer) = stream.split();
        let _ = tokio::io::copy(&mut reader, &mut writer).await;
    });
    address
}

/// Read up to the end of an HTTP head from `stream`.
async fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).await.unwrap();
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

#[tokio::test]
async fn an_upgrade_carries_bytes_both_ways_and_holds_its_connection_s_permit() {
    let (_root, hub, member, device) = hub(echo_server().await).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let connections = Arc::new(Semaphore::new(1));
    let permit = Arc::new(connections.clone().acquire_owned().await.unwrap());
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        listener::serve(hub, Arc::new(StandIn::default()), stream, permit).await;
    });
    let mut client = TcpStream::connect(address).await.unwrap();
    let request = signed(&member, &device, "/quay/live", &nonce().to_string())
        .replace("connection: close", "connection: upgrade\r\nupgrade: echo");
    client.write_all(request.as_bytes()).await.unwrap();
    let head = tokio::time::timeout(HANG, read_head(&mut client))
        .await
        .unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    client.write_all(b"ping").await.unwrap();
    let mut echoed = [0; 4];
    let read = client.read_exact(&mut echoed);
    tokio::time::timeout(HANG, read).await.unwrap().unwrap();
    assert_eq!(&echoed, b"ping");
    // The connection goes on, so it still counts against the listener's.
    assert_eq!(connections.available_permits(), 0);
    drop(client);
    let released = connections.acquire();
    let _released = tokio::time::timeout(HANG, released).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_signed_request_over_h2c_reaches_the_server_as_http_1_1() {
    let (address, mut heads) = server().await;
    let (_root, hub, member, device) = hub(address).await;
    let target = "/quay/board?view=all";
    let mut request = Request::get(format!("http://hub:8080{target}"));
    for (name, value) in signature(&member, &device, target, &nonce().to_string()) {
        request = request.header(name, value);
    }
    let response = listener::tests::over_h2(&hub, request.body(Empty::new()).unwrap()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let head = heads.recv().await.unwrap().to_lowercase();
    assert!(
        head.starts_with("get /quay/board?view=all http/1.1\r\n"),
        "{head}"
    );
    assert!(head.contains("host: hub:8080\r\n"), "{head}");
}

#[test]
fn an_http_2_request_names_its_host_in_a_header_and_its_target_by_path() {
    let mut request = Request::get("http://hub:8080/quay/a?b=c")
        .version(Version::HTTP_2)
        .body(Empty::<Bytes>::new())
        .unwrap();
    as_http1(&mut request).unwrap();
    assert_eq!(request.version(), Version::HTTP_11);
    assert_eq!(request.uri(), "/quay/a?b=c");
    assert_eq!(request.headers()[header::HOST], "hub:8080");
}

#[test]
fn an_http_2_request_s_authority_replaces_a_host_header_it_sent() {
    let mut request = Request::get("http://hub:8080/quay/")
        .version(Version::HTTP_2)
        .header(header::HOST, "other")
        .body(Empty::<Bytes>::new())
        .unwrap();
    as_http1(&mut request).unwrap();
    let hosts = request.headers().get_all(header::HOST);
    assert_eq!(hosts.iter().collect::<Vec<_>>(), ["hub:8080"]);
}

#[test]
fn an_http_2_request_without_an_authority_keeps_its_host_header() {
    let mut request = Request::get("/quay/")
        .version(Version::HTTP_2)
        .header(header::HOST, "hub")
        .body(Empty::<Bytes>::new())
        .unwrap();
    as_http1(&mut request).unwrap();
    assert_eq!(request.headers()[header::HOST], "hub");
}

#[test]
fn an_http_1_1_request_goes_as_it_came() {
    let mut request = Request::get("http://hub/quay/")
        .body(Empty::<Bytes>::new())
        .unwrap();
    as_http1(&mut request).unwrap();
    assert_eq!(request.uri(), "http://hub/quay/");
    assert!(!request.headers().contains_key(header::HOST));
}

#[test]
fn an_http_2_request_s_cookies_reach_the_server_in_one_field() {
    let mut request = Request::get("http://hub/quay/")
        .version(Version::HTTP_2)
        .header(header::COOKIE, "session=a")
        .header(header::COOKIE, "csrf=b")
        .body(Empty::<Bytes>::new())
        .unwrap();
    as_http1(&mut request).unwrap();
    let cookies = request.headers().get_all(header::COOKIE);
    assert_eq!(cookies.iter().collect::<Vec<_>>(), ["session=a; csrf=b"]);
}

/// A body of `data` whose length nobody tells in advance.
fn streamed(
    data: &'static str,
) -> impl hyper::body::Body<Data = Bytes, Error = Infallible> + Send + Unpin + 'static {
    StreamBody::new(stream::iter([Ok(Frame::data(Bytes::from(data)))]))
}

#[tokio::test]
async fn an_h2c_get_s_body_of_unknown_length_reaches_the_server_chunked() {
    let (address, mut heads) = server().await;
    let (_root, hub, member, device) = hub(address).await;
    let target = "/quay/search";
    let mut request = Request::get(format!("http://hub{target}"));
    for (name, value) in signature(&member, &device, target, &nonce().to_string()) {
        request = request.header(name, value);
    }
    listener::tests::over_h2(&hub, request.body(streamed("query")).unwrap()).await;
    let head = heads.recv().await.unwrap().to_lowercase();
    assert!(head.contains("transfer-encoding: chunked\r\n"), "{head}");
}

#[test]
fn an_http_2_body_of_unknown_length_goes_chunked() {
    let mut request = Request::get("http://hub/quay/")
        .version(Version::HTTP_2)
        .body(streamed("query"))
        .unwrap();
    as_http1(&mut request).unwrap();
    assert_eq!(request.headers()[header::TRANSFER_ENCODING], "chunked");
}

#[test]
fn an_http_2_body_that_is_empty_or_of_known_length_keeps_its_framing() {
    let mut empty = Request::get("http://hub/quay/")
        .version(Version::HTTP_2)
        .body(Empty::<Bytes>::new())
        .unwrap();
    let mut known = Request::post("http://hub/quay/")
        .version(Version::HTTP_2)
        .body(Full::new(Bytes::from("query")))
        .unwrap();
    as_http1(&mut empty).unwrap();
    as_http1(&mut known).unwrap();
    assert!(!empty.headers().contains_key(header::TRANSFER_ENCODING));
    assert!(!known.headers().contains_key(header::TRANSFER_ENCODING));
}

#[test]
fn an_http_2_body_of_known_length_that_names_trailers_goes_chunked() {
    let mut request = Request::post("http://hub/quay/")
        .version(Version::HTTP_2)
        .header(header::CONTENT_LENGTH, "5")
        .header(header::TRAILER, "content-digest")
        .body(Full::new(Bytes::from("query")))
        .unwrap();
    as_http1(&mut request).unwrap();
    assert_eq!(request.headers()[header::TRANSFER_ENCODING], "chunked");
}

/// The records the pin samples.
pub(super) fn nonces() -> Vec<TakenNonce> {
    vec![TakenNonce {
        nonce: "AAECAwQFBgcICQoLDA0ODw".to_owned(),
        expires_at: UnixTime::from_seconds(1_700_000_300),
    }]
}
