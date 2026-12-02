use shoal_protocol::hub::link::Frame;

use super::{decode, encode};

/// A frame large enough to compress.
fn large() -> Frame {
    Frame::End {
        stream: 7,
        error: Some("the session's machine left. ".repeat(20)),
        up: false,
    }
}

#[test]
fn a_compressed_frame_says_so_and_reads_back() {
    let frame = large();
    let bytes = encode(&frame, true).unwrap();
    assert_eq!(bytes[0], 1);
    let plain = encode(&frame, false).unwrap();
    assert!(
        bytes.len() < plain.len(),
        "{} >= {}",
        bytes.len(),
        plain.len()
    );
    let read: Frame = decode(&bytes).unwrap();
    assert!(matches!(read, Frame::End { stream: 7, error: Some(error), .. } if error.len() > 500));
}

#[test]
fn a_frame_left_plain_says_so_and_reads_back() {
    for (frame, compress) in [(large(), false), (Frame::Ping, true)] {
        let bytes = encode(&frame, compress).unwrap();
        assert_eq!(bytes[0], 0, "{frame:?}");
        let read: Frame = decode(&bytes).unwrap();
        assert_eq!(format!("{read:?}"), format!("{frame:?}"));
    }
}

#[test]
fn a_frame_of_an_unknown_body_is_refused() {
    let mut bytes = encode(&Frame::Ping, false).unwrap();
    bytes[0] = 2;
    let error = decode::<Frame>(&bytes).unwrap_err();
    assert!(format!("{error:#}").contains("unknown kind 2"), "{error:#}");
}
