use shoal_protocol::hub::{
    Signature,
    link::{Frame, Refusal, RefusalReason},
};

use super::{decode, encode};

/// A frame large enough to compress.
fn large() -> Frame {
    Frame::Refused(Refusal {
        reason: RefusalReason::Version,
        message: "the hub runs another version. ".repeat(20),
        version: None,
        challenge: None,
    })
}

/// A frame too small to compress.
fn small() -> Frame {
    Frame::Proof {
        signature: Signature::try_from([7u8; 64].as_slice()).unwrap(),
        code: None,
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
    assert!(matches!(read, Frame::Refused(refusal) if refusal.message.len() > 500));
}

#[test]
fn a_frame_left_plain_says_so_and_reads_back() {
    for (frame, compress) in [(large(), false), (small(), true)] {
        let bytes = encode(&frame, compress).unwrap();
        assert_eq!(bytes[0], 0, "{frame:?}");
        let read: Frame = decode(&bytes).unwrap();
        assert_eq!(format!("{read:?}"), format!("{frame:?}"));
    }
}

#[test]
fn a_frame_of_an_unknown_body_is_refused() {
    let mut bytes = encode(&small(), false).unwrap();
    bytes[0] = 2;
    let error = decode::<Frame>(&bytes).unwrap_err();
    assert!(format!("{error:#}").contains("unknown kind 2"), "{error:#}");
}
