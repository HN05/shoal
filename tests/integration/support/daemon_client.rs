use serde_json::{Value, json};
use shoal_protocol::protocol;
use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

use shoal_core::test_support::stalls::HangGuard;

pub fn connect(root: &Path) -> UnixStream {
    let stream = UnixStream::connect(root.join("state/daemon.sock")).unwrap();
    stream.set_read_timeout(Some(super::HANG_GUARD)).unwrap();
    stream
}

pub fn send(mut stream: &UnixStream, request: &Value) {
    stream
        .write_all(&protocol::frame(request).unwrap())
        .unwrap();
}

pub fn receive(stream: &UnixStream) -> Value {
    let payload = read_frame(stream).expect("daemon closed the connection without a response");
    protocol::decode(&payload)
        .unwrap_or_else(|error| panic!("daemon response {payload:?}: {error:#}"))
}

/// Send `opening` as a member's hub link opens, in JSON, which every release
/// reads.
pub fn send_line(mut stream: &UnixStream, opening: &Value) {
    writeln!(stream, "{opening}").unwrap();
}

/// Reads byte by byte, so the stream keeps what follows the line.
pub fn receive_line(stream: &UnixStream) -> Value {
    let guard = HangGuard::start(super::HANG_GUARD);
    let mut read = Vec::new();
    let mut byte = [0];
    while fill(stream, &mut byte, &guard) && byte[0] != b'\n' {
        read.push(byte[0]);
    }
    let line = String::from_utf8_lossy(&read);
    serde_json::from_str(&line).unwrap_or_else(|error| panic!("daemon response {line:?}: {error}"))
}

pub fn read_frame(stream: &UnixStream) -> Option<Vec<u8>> {
    let guard = HangGuard::start(super::HANG_GUARD);
    let mut length = [0; 4];
    if !fill(stream, &mut length, &guard) {
        return None;
    }
    let mut payload = vec![0; u32::from_be_bytes(length) as usize];
    assert!(
        fill(stream, &mut payload, &guard),
        "the connection closed within a frame"
    );
    Some(payload)
}

/// Fills `buffer` unless the stream ends first, reading again after each read
/// timeout until `guard` expires.
fn fill(mut stream: &UnixStream, buffer: &mut [u8], guard: &HangGuard) -> bool {
    let mut filled = 0;
    while filled < buffer.len() {
        let wait = guard.remaining().max(Duration::from_millis(1));
        // macOS refuses socket options once the peer has shut the connection
        // down, and the read then reports the end.
        let _ = stream.set_read_timeout(Some(wait));
        match stream.read(&mut buffer[filled..]) {
            Ok(0) => return false,
            Ok(count) => filled += count,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) && !guard.expired() => {}
            Err(error) => panic!("read a frame: {error}"),
        }
    }
    true
}

pub fn exchange(root: &Path, request: &Value) -> Value {
    let stream = connect(root);
    send(&stream, request);
    receive(&stream)
}

pub fn protocol(root: &Path) -> u64 {
    exchange(root, &json!({"protocol": 0, "id": 1, "method": "status"}))["protocol"]
        .as_u64()
        .unwrap()
}

/// A name no space has gives itself back, which selects nothing.
pub fn space_id(root: &Path, name: &str) -> String {
    let protocol = protocol(root);
    let listed = |method: Value| {
        let response = exchange(
            root,
            &json!({"protocol": protocol, "id": 1, "method": method}),
        );
        response["data"].as_array().cloned().unwrap_or_default()
    };
    let named = |space: &&Value| space["name"] == name;
    let found = (listed(json!({"list_spaces": {"question": "read"}}))
        .iter()
        .find(named))
    .map(|space| space["id"].clone())
    .or_else(|| {
        (listed(json!("removed_spaces")).iter().find(named))
            .map(|removed| removed["workspace_id"].clone())
    });
    found
        .and_then(|id| id.as_str().map(str::to_owned))
        .unwrap_or_else(|| name.to_owned())
}
