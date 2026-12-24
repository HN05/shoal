use shoal_core::test_support::stalls::guard;
use shoal_protocol::protocol::{self, DaemonMethod};
use tokio::{io::DuplexStream, net::UnixStream};
use tokio_tungstenite::tungstenite::protocol::Role;

use super::*;

/// The gateway's and the app's ends of one WebSocket, which buffers
/// `capacity` bytes each way.
async fn sockets_of(
    capacity: usize,
) -> (WebSocketStream<DuplexStream>, WebSocketStream<DuplexStream>) {
    let (gateway, app) = tokio::io::duplex(capacity);
    let gateway = WebSocketStream::from_raw_socket(gateway, Role::Server, None).await;
    let app = WebSocketStream::from_raw_socket(app, Role::Client, None).await;
    (gateway, app)
}

async fn sockets() -> (WebSocketStream<DuplexStream>, WebSocketStream<DuplexStream>) {
    sockets_of(1 << 20).await
}

#[tokio::test]
async fn a_request_in_pieces_opens_the_connection_and_keeps_what_follows() {
    let (mut gateway, mut app) = sockets().await;
    let request = protocol::frame(&Request::new(DaemonMethod::Status)).unwrap();
    let (start, end) = request.split_at(3);
    app.send(Message::text("access")).await.unwrap();
    app.send(Message::binary(start.to_vec())).await.unwrap();
    let following = [end, b"input"].concat();
    app.send(Message::binary(following)).await.unwrap();

    let opened = opening(&mut gateway).await.unwrap();

    assert_eq!(opened.access.expose(), "access");
    assert!(matches!(
        opened.request.method,
        protocol::Method::Operation(_)
    ));
    assert_eq!(opened.rest, b"input");
}

#[tokio::test]
async fn the_relay_rejects_an_upload_that_ends_inside_the_request() {
    let (mut gateway, mut app) = sockets().await;
    app.send(Message::text("access")).await.unwrap();
    app.send(Message::binary(vec![0])).await.unwrap();
    app.send(Message::binary(vec![])).await.unwrap();
    app.close(None).await.unwrap();

    let Err(error) = opening(&mut gateway).await else {
        panic!("the relay accepted a partial request");
    };
    assert!(error.to_string().contains("before completing"), "{error:#}");
}

#[tokio::test]
async fn ending_the_upload_preserves_renewals_and_the_daemons_reply() {
    let (mut gateway, mut app) = sockets().await;
    let (mut daemon, relayed) = UnixStream::pair().unwrap();
    let (reader, writer) = relayed.into_split();
    let (renewed, mut renewals) = tokio::sync::mpsc::unbounded_channel();
    let renew = |token: String| {
        renewed.send(token).unwrap();
        std::future::ready(Ok(Renewal::Renewed))
    };
    let exchange = async {
        app.send(Message::binary(b"last".to_vec())).await.unwrap();
        app.send(Message::binary(vec![])).await.unwrap();
        let mut uploaded = Vec::new();
        daemon.read_to_end(&mut uploaded).await.unwrap();
        assert_eq!(uploaded, b"firstlast");

        app.send(Message::text("next-access")).await.unwrap();
        assert_eq!(
            guard("the renewal", renewals.recv()).await.unwrap(),
            "next-access"
        );
        daemon.write_all(b"answer").await.unwrap();
        daemon.shutdown().await.unwrap();
        let reply = app.next().await.unwrap().unwrap();
        assert_eq!(reply.into_data().as_ref(), b"answer");
    };
    let relay = pass_on(&mut gateway, reader, writer, b"first".to_vec(), renew);
    let (passed, ()) = guard("the daemon's EOF and the app's reply", async {
        tokio::join!(relay, exchange)
    })
    .await;
    passed.unwrap();
}

#[tokio::test]
async fn the_relay_rejects_binary_messages_after_the_upload() {
    let mut upload = Some(tokio::io::sink());
    forward_upload(&mut upload, &[]).await.unwrap();

    for bytes in [&b"late"[..], &[]] {
        let error = forward_upload(&mut upload, bytes).await.unwrap_err();
        assert!(error.to_string().contains("after ending"), "{error:#}");
    }
}

#[tokio::test]
async fn bytes_that_are_no_frames_pass_both_ways_and_text_renews() {
    let (mut gateway, mut app) = sockets().await;
    let (daemon, relayed) = UnixStream::pair().unwrap();
    let (reader, writer) = relayed.into_split();
    let (mut daemon_reader, mut daemon_writer) = daemon.into_split();
    let (renewed, mut renewals) = tokio::sync::mpsc::unbounded_channel();
    let renew = |token: String| {
        renewed.send(token).unwrap();
        std::future::ready(Ok(Renewal::Renewed))
    };
    let app_side = async {
        daemon_writer
            .write_all(b"\x01raw terminal bytes")
            .await
            .unwrap();
        let answered = app.next().await.unwrap().unwrap();
        assert_eq!(answered.into_data().as_ref(), b"\x01raw terminal bytes");
        app.send(Message::binary(b"\x02keys".to_vec()))
            .await
            .unwrap();
        app.send(Message::text("next-access")).await.unwrap();
        let mut typed = [0u8; 5];
        daemon_reader.read_exact(&mut typed).await.unwrap();
        assert_eq!(&typed, b"\x02keys");
        assert_eq!(
            guard("the renewal", renewals.recv()).await.unwrap(),
            "next-access"
        );
        app.close(None).await.unwrap();
    };

    let (passed, ()) = tokio::join!(
        pass_on(&mut gateway, reader, writer, Vec::new(), renew),
        app_side
    );

    passed.unwrap();
}

/// More than a socket's buffers hold, so a side that writes it all before
/// it reads waits on the other.
const PAST_THE_BUFFERS: usize = 4 << 20;

#[tokio::test]
async fn a_daemon_that_writes_before_it_reads_blocks_no_upload() {
    let (mut gateway, app) = sockets_of(4096).await;
    let (daemon, relayed) = UnixStream::pair().unwrap();
    let (reader, writer) = relayed.into_split();
    let (mut daemon_reader, mut daemon_writer) = daemon.into_split();
    let renew = |_: String| std::future::ready(Ok(Renewal::Renewed));
    let daemon_side = async {
        daemon_writer
            .write_all(&vec![1u8; PAST_THE_BUFFERS])
            .await
            .unwrap();
        let mut uploaded = vec![0u8; PAST_THE_BUFFERS];
        daemon_reader.read_exact(&mut uploaded).await.unwrap();
        drop(daemon_writer);
    };
    let (mut app_sink, mut app_stream) = app.split();
    let uploading = async {
        for chunk in vec![2u8; PAST_THE_BUFFERS].chunks(MAX_FRAME / 2) {
            app_sink
                .send(Message::binary(chunk.to_vec()))
                .await
                .unwrap();
        }
    };
    let downloading = async {
        let mut downloaded = 0;
        while downloaded < PAST_THE_BUFFERS {
            let message = app_stream.next().await.unwrap().unwrap();
            downloaded += message.into_data().len();
        }
    };
    let relayed = async {
        tokio::join!(
            pass_on(&mut gateway, reader, writer, Vec::new(), renew),
            daemon_side,
            uploading,
            downloading
        )
    };

    let (passed, (), (), ()) = guard("traffic in both directions", relayed).await;
    passed.unwrap();
}

/// A guard against a hang, far longer than the relay needs.
const HANG_GUARD: Duration = Duration::from_secs(120);

#[tokio::test]
async fn bytes_that_came_with_the_request_block_no_answer() {
    let (mut gateway, app) = sockets_of(4096).await;
    let (daemon, relayed) = UnixStream::pair().unwrap();
    let (reader, writer) = relayed.into_split();
    let (mut daemon_reader, mut daemon_writer) = daemon.into_split();
    let renew = |_: String| std::future::ready(Ok(Renewal::Renewed));
    let daemon_side = async {
        daemon_writer
            .write_all(&vec![1u8; PAST_THE_BUFFERS])
            .await
            .unwrap();
        let mut sent = vec![0u8; PAST_THE_BUFFERS];
        daemon_reader.read_exact(&mut sent).await.unwrap();
        drop(daemon_writer);
    };
    let (_app_sink, mut app_stream) = app.split();
    let downloading = async {
        let mut downloaded = 0;
        while downloaded < PAST_THE_BUFFERS {
            let message = app_stream.next().await.unwrap().unwrap();
            downloaded += message.into_data().len();
        }
    };
    let sent = vec![2u8; PAST_THE_BUFFERS];
    let relayed = async {
        tokio::join!(
            pass_on(&mut gateway, reader, writer, sent, renew),
            daemon_side,
            downloading
        )
    };

    let (passed, (), ()) = guard("traffic in both directions", relayed).await;
    passed.unwrap();
}

#[tokio::test(start_paused = true)]
async fn closing_gives_up_on_an_app_that_reads_nothing() {
    let (mut gateway, _app) = sockets_of(64).await;
    let unread = gateway.send(Message::binary(vec![0u8; 4096]));
    assert!(
        tokio::time::timeout(CLOSE_TIMEOUT, unread).await.is_err(),
        "the app reads nothing, so the message stays unsent"
    );

    let closed = tokio::time::timeout(HANG_GUARD, close(&mut gateway)).await;

    assert!(closed.is_ok(), "the close gave up on the app");
}

#[tokio::test(start_paused = true)]
async fn a_renewal_before_the_daemon_knows_the_connection_is_asked_again() {
    let (mut gateway, mut app) = sockets().await;
    let (_daemon, relayed) = UnixStream::pair().unwrap();
    let (reader, writer) = relayed.into_split();
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let (renewed, mut renewals) = tokio::sync::mpsc::unbounded_channel();
    let renew = |token: String| {
        let answer = match asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
            0 | 1 => Renewal::Unknown,
            _ => {
                renewed.send(token).unwrap();
                Renewal::Renewed
            }
        };
        std::future::ready(Ok(answer))
    };
    let app_side = async {
        app.send(Message::text("next-access")).await.unwrap();
        assert_eq!(renewals.recv().await.unwrap(), "next-access");
        app.close(None).await.unwrap();
    };

    let (passed, ()) = tokio::join!(
        pass_on(&mut gateway, reader, writer, Vec::new(), renew),
        app_side
    );

    passed.unwrap();
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 3);
}
