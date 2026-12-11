use shoal_protocol::protocol::{self, DaemonMethod};
use tokio::{io::DuplexStream, net::UnixStream};
use tokio_tungstenite::tungstenite::protocol::Role;

use super::*;

/// The gateway's and the app's ends of one WebSocket.
async fn sockets() -> (WebSocketStream<DuplexStream>, WebSocketStream<DuplexStream>) {
    let (gateway, app) = tokio::io::duplex(1 << 20);
    let gateway = WebSocketStream::from_raw_socket(gateway, Role::Server, None).await;
    let app = WebSocketStream::from_raw_socket(app, Role::Client, None).await;
    (gateway, app)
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
async fn bytes_that_are_no_frames_pass_both_ways_and_text_renews() {
    let (mut gateway, mut app) = sockets().await;
    let (daemon, relayed) = UnixStream::pair().unwrap();
    let (reader, writer) = relayed.into_split();
    let (mut daemon_reader, mut daemon_writer) = daemon.into_split();
    let renewed = std::sync::Mutex::new(Vec::new());
    let renew = |token: String| {
        renewed.lock().unwrap().push(token);
        std::future::ready(Ok(()))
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
        app.close(None).await.unwrap();
    };

    let (passed, ()) = tokio::join!(pass_on(&mut gateway, reader, writer, renew), app_side);

    passed.unwrap();
    assert_eq!(*renewed.lock().unwrap(), ["next-access"]);
}
