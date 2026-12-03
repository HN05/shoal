use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    sync::atomic::{AtomicUsize, Ordering},
};

use futures_util::future::BoxFuture;

use super::*;

/// A lookup that counts its calls and answers with loopback, or fails.
struct Counted {
    calls: AtomicUsize,
    answers: bool,
}

impl Lookup for Arc<Counted> {
    fn lookup(&self, _host: String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let answer = if self.answers {
            Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
        } else {
            Err(io::Error::other("REFUSED"))
        };
        Box::pin(async move { answer })
    }
}

fn client(answers: bool) -> (Arc<Counted>, Client) {
    let counted = Arc::new(Counted {
        calls: AtomicUsize::new(0),
        answers,
    });
    let client = Client::resolving(&Proxies::default(), Arc::new(counted.clone())).unwrap();
    (counted, client)
}

/// A loopback port nothing listens on.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

async fn get(client: &Client, url: &str) -> Result<Response, Failure> {
    let request = client.request(Method::GET, url).build().unwrap();
    client.send(request).await
}

#[tokio::test]
async fn a_refused_connection_holds_the_host_without_looking_it_up_again() {
    let (counted, client) = client(true);
    let url = format!("http://forge.test:{}/", closed_port());
    let first = get(&client, &url).await.unwrap_err();
    assert!(matches!(first, Failure::Unsent(_)), "{first:?}");
    let second = get(&client, &url).await.unwrap_err();
    assert!(matches!(second, Failure::Unreachable(_)), "{second:?}");
    assert_eq!(counted.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_failed_lookup_holds_the_host() {
    let (counted, client) = client(false);
    let first = get(&client, "http://forge.test/").await.unwrap_err();
    assert!(
        matches!(&first, Failure::Unsent(message) if message.contains("REFUSED")),
        "{first:?}"
    );
    let second = get(&client, "http://forge.test/").await.unwrap_err();
    assert!(matches!(second, Failure::Unreachable(_)), "{second:?}");
    assert_eq!(counted.calls.load(Ordering::SeqCst), 1);
}
