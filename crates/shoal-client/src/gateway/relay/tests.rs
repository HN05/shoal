use std::time::Duration;

use tokio::sync::mpsc;

use super::*;

/// The gateway's side of a stand-in WebSocket: what the app sent, and a
/// sender of the bytes the gateway sends the app.
struct Gateway {
    sent: mpsc::UnboundedReceiver<Sent>,
    bytes: Option<mpsc::UnboundedSender<Result<Vec<u8>>>>,
}

fn socket() -> (impl Socket + Send + 'static, Gateway) {
    let (to_gateway, sent) = mpsc::unbounded_channel();
    let (bytes, mut from_gateway) = mpsc::unbounded_channel();
    let sink = futures_util::sink::unfold(to_gateway, async |to_gateway, sent| {
        to_gateway.send(sent)?;
        anyhow::Ok(to_gateway)
    });
    let stream = futures_util::stream::poll_fn(move |cx| from_gateway.poll_recv(cx));
    let socket = Joined {
        sink: Box::pin(sink),
        stream,
    };
    let gateway = Gateway {
        sent,
        bytes: Some(bytes),
    };
    (socket, gateway)
}

/// A sink and a stream as one socket.
struct Joined<Si, St> {
    sink: Si,
    stream: St,
}

impl<Si: Sink<Sent> + Unpin, St: Unpin> Sink<Sent> for Joined<Si, St> {
    type Error = Si::Error;

    fn poll_ready(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Pin::new(&mut self.sink).poll_ready(cx)
    }

    fn start_send(mut self: Pin<&mut Self>, item: Sent) -> Result<(), Self::Error> {
        Pin::new(&mut self.sink).start_send(item)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Pin::new(&mut self.sink).poll_flush(cx)
    }

    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Pin::new(&mut self.sink).poll_close(cx)
    }
}

impl<Si: Unpin, St: Stream + Unpin> Stream for Joined<Si, St> {
    type Item = St::Item;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<St::Item>> {
        Pin::new(&mut self.stream).poll_next(cx)
    }
}

fn token(text: &str) -> AccessToken {
    AccessToken::from(text.to_owned())
}

/// The connection's app side, carried to `socket` by a task whose renewals
/// `next` gives.
fn carried<Next>(
    socket: impl Socket + Send + 'static,
    next: impl Fn(UnixTime) -> Next + Send + 'static,
) -> Relayed
where
    Next: Future<Output = Option<(AccessToken, UnixTime)>> + Send + 'static,
{
    let (app, ours) = tokio::io::duplex(MAX_FRAME);
    let (dropped, gone) = oneshot::channel();
    tokio::spawn(carry(socket, ours, gone, next, UnixTime::from_seconds(900)));
    Relayed {
        app,
        _dropped: dropped,
    }
}

async fn never(_: UnixTime) -> Option<(AccessToken, UnixTime)> {
    pending().await
}

#[tokio::test]
async fn the_apps_bytes_reach_the_gateway_and_the_gateways_the_app() {
    let (socket, mut gateway) = socket();
    let mut relayed = carried(socket, never);

    relayed.write_all(b"request").await.unwrap();
    gateway
        .bytes
        .as_ref()
        .unwrap()
        .send(Ok(b"answer".to_vec()))
        .unwrap();

    assert_eq!(
        gateway.sent.recv().await,
        Some(Sent::Bytes(b"request".to_vec()))
    );
    let mut answer = [0u8; 6];
    relayed.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"answer");
}

#[tokio::test]
async fn the_gateways_close_ends_the_apps_reading() {
    let (socket, mut gateway) = socket();
    let mut relayed = carried(socket, never);

    gateway.bytes.take();

    let mut rest = Vec::new();
    relayed.read_to_end(&mut rest).await.unwrap();
    assert!(rest.is_empty());
}

#[tokio::test]
async fn each_renewed_token_goes_to_the_gateway_after_the_one_before() {
    let (socket, mut gateway) = socket();
    let renewals = |expires_at: UnixTime| async move {
        let seconds = expires_at.seconds();
        Some((
            token(&format!("after-{seconds}")),
            expires_at + Duration::from_secs(900),
        ))
    };
    let _relayed = carried(socket, renewals);

    assert_eq!(
        gateway.sent.recv().await,
        Some(Sent::Token(token("after-900")))
    );
    assert_eq!(
        gateway.sent.recv().await,
        Some(Sent::Token(token("after-1800")))
    );
}

#[tokio::test]
async fn a_device_that_signed_out_sends_no_more_tokens_and_keeps_its_connection() {
    let (socket, gateway) = socket();
    let mut relayed = carried(socket, |_| async { None });

    gateway
        .bytes
        .as_ref()
        .unwrap()
        .send(Ok(b"late".to_vec()))
        .unwrap();

    let mut late = [0u8; 4];
    relayed.read_exact(&mut late).await.unwrap();
    assert_eq!(&late, b"late");
    tokio::task::yield_now().await;
    assert!(gateway.sent.is_empty(), "the relay sent a message");
}

#[tokio::test]
async fn dropping_the_connection_closes_the_websocket() {
    let (socket, mut gateway) = socket();
    let relayed = carried(socket, never);

    drop(relayed);

    assert_eq!(gateway.sent.recv().await, None);
}

#[test]
fn the_relay_is_a_websocket_at_the_gateways_address() {
    let secure: WebUrl = "https://shoal.example.com/gateway".parse().unwrap();
    let plain: WebUrl = "http://127.0.0.1:8080".parse().unwrap();

    assert_eq!(relay_url(&secure), "wss://shoal.example.com/gateway/relay");
    assert_eq!(relay_url(&plain), "ws://127.0.0.1:8080/relay");
}

/// A keeper that holds nothing, for a device the test builds itself.
struct Nowhere;

impl super::super::Keeper for Nowhere {
    fn load(&self) -> crate::platform::Boxed<'_, Result<Option<super::super::Kept>>> {
        Box::pin(async { Ok(None) })
    }

    fn keep<'a>(&'a self, _: &'a super::super::Kept) -> crate::platform::Boxed<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn forget<'a>(
        &'a self,
        _: &'a shoal_ids::device_ids::DeviceId,
    ) -> crate::platform::Boxed<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn exclusively<'a>(
        &'a self,
        work: crate::platform::Boxed<'a, ()>,
    ) -> crate::platform::Boxed<'a, ()> {
        work
    }
}

#[tokio::test(start_paused = true)]
async fn a_relay_that_takes_the_connection_and_never_answers_is_unreachable() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway: WebUrl = format!("http://{}", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    let held = tokio::spawn(async move {
        let (connection, _) = listener.accept().await.unwrap();
        pending::<()>().await;
        drop(connection);
    });
    let kept = super::super::Kept {
        gateway,
        device: "0190a5b1-7c1e-7000-8000-000000000001".parse().unwrap(),
        access: token("access"),
        access_expires_at: crate::clock::now() + Duration::from_secs(900),
        renewal: shoal_protocol::devices::RenewalToken::from("renewal".to_owned()),
    };
    let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None)).unwrap();
    let device = super::super::Device::new(super::super::Web::new(http), kept, Arc::new(Nowhere));

    let error = device.connect().await.unwrap_err();

    assert!(crate::connection::is_unreachable(&error), "{error:#}");
    assert!(format!("{error:#}").contains("did not open"), "{error:#}");
    held.abort();
}
