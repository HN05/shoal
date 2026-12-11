use shoal_protocol::protocol::{Body, DaemonMethod, Response};

use super::*;

#[test]
fn a_request_is_one_whole_frame() {
    let request = Request::new(DaemonMethod::Status);
    let frame = protocol::frame(&request).unwrap();
    assert_eq!(request_of(&frame).unwrap().id, request.id);
    assert!(request_of(&frame[..frame.len() - 1]).is_err());
    assert!(request_of(&frame[..2]).is_err());
}

#[test]
fn the_daemon_s_bytes_pass_on_as_whole_frames() {
    let first = protocol::frame(&Response::new(1, Body::Ok)).unwrap();
    let second = protocol::frame(&Response::new(2, Body::Keepalive)).unwrap();
    let mut buffer = FrameBuffer::default();
    let joined = [first.as_slice(), &second].concat();
    let (start, rest) = joined.split_at(first.len() + 3);

    buffer.extend(start);
    assert_eq!(whole_frames(&mut buffer).unwrap(), [first]);
    buffer.extend(rest);
    assert_eq!(whole_frames(&mut buffer).unwrap(), [second]);
}
