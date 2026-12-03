use serde_json::Value;
use shoal_protocol::protocol;
use std::{
    io::Write,
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
};
use tokio::io::AsyncWriteExt;

use super::{HANG_GUARD, daemon_client::read_frame};

pub fn bind_fake_daemon(root: &Path) -> UnixListener {
    std::fs::create_dir_all(root.join("state")).unwrap();
    UnixListener::bind(root.join("state/daemon.sock")).unwrap()
}

/// Wait for the next client connection, polling so a client that never
/// connects fails the test instead of hanging it.
pub fn accept(listener: &UnixListener) -> UnixStream {
    super::wait::wait_for("client connection", || try_accept(listener))
}

/// The next client connection, or None while no client waits.
pub fn try_accept(listener: &UnixListener) -> Option<UnixStream> {
    listener.set_nonblocking(true).unwrap();
    match listener.accept() {
        Ok((stream, _)) => Some(stream),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(error) => panic!("accept: {error}"),
    }
}

/// An empty frame, which a fixture sends to stop its server loop.
pub const STOP: [u8; 4] = [0; 4];

/// Return None for a connection that sends [`STOP`] or nothing.
pub fn read_request(stream: &UnixStream) -> Option<Value> {
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(HANG_GUARD)).unwrap();
    let payload = read_frame(stream).filter(|payload| !payload.is_empty())?;
    Some(protocol::decode(&payload).unwrap())
}

/// Keep envelope fields and framing identical for every response,
/// including fixtures that deliberately write several frames together.
pub fn frame(request: &Value, reply: Value) -> Vec<u8> {
    frame_with_protocol(request, request["protocol"].clone(), reply)
}

/// Answer under another protocol version, as a daemon from another release would.
pub fn frame_with_protocol(
    request: &Value,
    protocol: impl Into<Value>,
    mut reply: Value,
) -> Vec<u8> {
    reply["protocol"] = protocol.into();
    reply["id"] = request["id"].clone();
    protocol::frame(&reply).unwrap()
}

pub fn write_reply(mut stream: &UnixStream, request: &Value, reply: Value) {
    stream.set_write_timeout(Some(HANG_GUARD)).unwrap();
    stream.write_all(&frame(request, reply)).unwrap();
}

/// Answer a single connection and return its request for test assertions.
pub fn answer(stream: UnixStream, f: impl FnOnce(&Value) -> Value) -> Value {
    let request = read_request(&stream).expect("missing fake daemon request");
    write_reply(&stream, &request, f(&request));
    request
}

pub async fn read_request_async(stream: &mut tokio::net::UnixStream) -> Value {
    tokio::time::timeout(HANG_GUARD, protocol::read(stream))
        .await
        .expect("missing fake daemon request")
        .unwrap()
}

pub async fn write_reply_async(stream: &mut tokio::net::UnixStream, request: &Value, reply: Value) {
    tokio::time::timeout(HANG_GUARD, stream.write_all(&frame(request, reply)))
        .await
        .expect("fake daemon reply stalled")
        .unwrap();
}
