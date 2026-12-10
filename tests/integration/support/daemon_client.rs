use serde_json::{Value, json};
use shoal_protocol::protocol;
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
};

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

pub fn receive_line(stream: &UnixStream) -> Value {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or_else(|error| panic!("daemon response {line:?}: {error}"))
}

pub fn read_frame(mut stream: &UnixStream) -> Option<Vec<u8>> {
    let mut length = [0; 4];
    match stream.read_exact(&mut length) {
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => return None,
        read => read.unwrap(),
    }
    let mut payload = vec![0; u32::from_be_bytes(length) as usize];
    stream.read_exact(&mut payload).unwrap();
    Some(payload)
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
