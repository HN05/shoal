use std::{
    io::{self, BufRead, Write},
    net::{IpAddr, Ipv4Addr},
    sync::Mutex,
};

use futures_util::future::BoxFuture;

use super::*;
use crate::Lookup;

struct Recorded {
    hosts: Mutex<Vec<String>>,
    answers: bool,
}

impl Recorded {
    fn hosts(&self) -> Vec<String> {
        self.hosts.lock().unwrap().clone()
    }
}

impl Lookup for Arc<Recorded> {
    fn lookup(&self, host: String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>> {
        self.hosts.lock().unwrap().push(host);
        let answer = if self.answers {
            Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
        } else {
            Err(io::Error::other("REFUSED"))
        };
        Box::pin(async move { answer })
    }
}

fn client_through(proxies: &Proxies, answers: bool) -> (Arc<Recorded>, Client) {
    let recorded = Arc::new(Recorded {
        hosts: Mutex::default(),
        answers,
    });
    let client = Client::resolving(proxies, Arc::new(recorded.clone())).unwrap();
    (recorded, client)
}

fn client(answers: bool) -> (Arc<Recorded>, Client) {
    client_through(&Proxies::default(), answers)
}

/// A bound socket that does not listen: connections to its port are refused
/// while it lives, and no other socket can take the port.
fn refusing() -> tokio::net::TcpSocket {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
    socket
}

fn port(socket: &tokio::net::TcpSocket) -> u16 {
    socket.local_addr().unwrap().port()
}

fn proxy() -> (u16, std::thread::JoinHandle<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = io::BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut header = String::new();
        while reader.read_line(&mut header).unwrap() > 2 {
            header.clear();
        }
        let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
        stream.write_all(answer).unwrap();
        line.trim_end().to_owned()
    });
    (port, received)
}

async fn get(client: &Client, url: &str) -> Result<Response, Failure> {
    let request = client.request(Method::GET, url).build().unwrap();
    client.send(request).await
}

#[tokio::test]
async fn a_refused_connection_holds_the_host_without_looking_it_up_again() {
    let (recorded, client) = client(true);
    let refusing = refusing();
    let url = format!("http://forge.test:{}/", port(&refusing));
    let first = get(&client, &url).await.unwrap_err();
    assert!(matches!(first, Failure::Unsent(_)), "{first:?}");
    let second = get(&client, &url).await.unwrap_err();
    assert!(matches!(second, Failure::Unreachable(_)), "{second:?}");
    assert_eq!(recorded.hosts(), ["forge.test"]);
}

#[tokio::test]
async fn a_failed_lookup_holds_the_host() {
    let (recorded, client) = client(false);
    let first = get(&client, "http://forge.test/").await.unwrap_err();
    assert!(
        matches!(&first, Failure::Unsent(message) if message.contains("REFUSED")),
        "{first:?}"
    );
    let second = get(&client, "http://forge.test/").await.unwrap_err();
    assert!(matches!(second, Failure::Unreachable(_)), "{second:?}");
    assert_eq!(recorded.hosts(), ["forge.test"]);
}

#[tokio::test]
async fn a_proxy_carries_the_request() {
    let (port, received) = proxy();
    let proxies = Proxies {
        http: Some(format!("http://proxy.test:{port}")),
        ..Proxies::default()
    };
    let (recorded, client) = client_through(&proxies, true);
    let response = get(&client, "http://forge.test/api/v1/version")
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        received.join().unwrap(),
        "GET http://forge.test/api/v1/version HTTP/1.1"
    );
    assert_eq!(recorded.hosts(), ["proxy.test"]);
}

#[tokio::test]
async fn a_refused_proxy_is_looked_up_again() {
    let refusing = refusing();
    let proxies = Proxies {
        http: Some(format!("http://proxy.test:{}", port(&refusing))),
        ..Proxies::default()
    };
    let (recorded, client) = client_through(&proxies, true);
    for host in ["one.test", "two.test"] {
        let failed = get(&client, &format!("http://{host}/")).await.unwrap_err();
        assert!(matches!(failed, Failure::Unsent(_)), "{failed:?}");
    }
    assert_eq!(recorded.hosts(), ["proxy.test", "proxy.test"]);
}

#[tokio::test]
async fn a_request_an_unreadable_proxy_would_carry_fails_without_sending() {
    for unreadable in ["http://[bad", "ftp://proxy.test:3128"] {
        let proxies = Proxies {
            https: Some(unreadable.into()),
            ..Proxies::default()
        };
        let (recorded, client) = client_through(&proxies, true);
        let failed = get(&client, "https://forge.test/").await.unwrap_err();
        assert!(
            matches!(&failed, Failure::Other(message) if message.contains("https_proxy")),
            "{unreadable}: {failed:?}"
        );
        assert!(recorded.hosts().is_empty(), "{unreadable}");
    }
}
