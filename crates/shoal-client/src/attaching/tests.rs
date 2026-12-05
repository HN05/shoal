use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_protocol::{
    attaching::AttachFrame,
    test_support::generators::{from_session, to_session},
};
use tokio_util::{
    bytes::BytesMut,
    codec::{Decoder as _, Encoder as _},
};

use super::*;

/// `frames` encoded one after another, then decoded from pieces of `piece`
/// bytes as a connection's reads would bring them.
fn read_back<F: AttachFrame + Clone>(frames: &[F], piece: usize) -> Vec<F> {
    let mut codec = AttachCodec::<F>::default();
    let mut encoded = BytesMut::new();
    for frame in frames {
        codec.encode(frame.clone(), &mut encoded).unwrap();
    }
    let mut buffer = BytesMut::new();
    let mut read = Vec::new();
    for piece in encoded.chunks(piece) {
        buffer.extend_from_slice(piece);
        while let Some(frame) = codec.decode(&mut buffer).unwrap() {
            read.push(frame);
        }
    }
    assert!(codec.decode_eof(&mut buffer).unwrap().is_none());
    read
}

proptest! {
    #![proptest_config(config())]

    /// The viewer's frames reach the session as it sent them, however its
    /// connection splits them.
    #[test]
    fn keys_read_back_as_sent(frames in vec(to_session(), 0..8), piece in 1..32usize) {
        prop_assert_eq!(read_back(&frames, piece), frames);
    }

    /// The session's frames reach the viewer as it sent them, however its
    /// connection splits them.
    #[test]
    fn screens_read_back_as_sent(frames in vec(from_session(), 0..8), piece in 1..32usize) {
        prop_assert_eq!(read_back(&frames, piece), frames);
    }
}
