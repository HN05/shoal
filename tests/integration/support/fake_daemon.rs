use serde_json::Value;
use shoal_core::test_support::stalls;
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

pub fn accept(listener: &UnixListener) -> UnixStream {
    super::wait::wait_for("client connection", || try_accept(listener))
}

pub fn try_accept(listener: &UnixListener) -> Option<UnixStream> {
    listener.set_nonblocking(true).unwrap();
    match listener.accept() {
        Ok((stream, _)) => Some(stream),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(error) => panic!("accept: {error}"),
    }
}

pub const STOP: [u8; 4] = [0; 4];

pub fn read_request(stream: &UnixStream) -> Option<Value> {
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(HANG_GUARD)).unwrap();
    let payload = read_frame(stream).filter(|payload| !payload.is_empty())?;
    Some(protocol::decode(&payload).unwrap())
}

pub fn frame(request: &Value, reply: Value) -> Vec<u8> {
    frame_with_protocol(request, request["protocol"].clone(), reply)
}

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

pub fn answer(stream: UnixStream, f: impl FnOnce(&Value) -> Value) -> Value {
    let request = read_request(&stream).expect("missing fake daemon request");
    write_reply(&stream, &request, f(&request));
    request
}

pub async fn read_request_async(stream: &mut tokio::net::UnixStream) -> Value {
    stalls::within(HANG_GUARD, protocol::read(stream))
        .await
        .expect("missing fake daemon request")
        .unwrap()
}

pub async fn write_reply_async(stream: &mut tokio::net::UnixStream, request: &Value, reply: Value) {
    stalls::within(HANG_GUARD, stream.write_all(&frame(request, reply)))
        .await
        .expect("fake daemon reply stalled")
        .unwrap();
}
