use super::{DICTIONARY, Kind, compress, decompress};

/// A message as a link sends it, long enough to compress.
fn message() -> Vec<u8> {
    let text = r#"{"reply":{"spaces":[{"name":"Compress hub link frames","state":"working"}]}}"#;
    text.repeat(8).into_bytes()
}

#[test]
fn the_built_in_dictionary_is_a_zstd_dictionary() {
    // A file that is not one would still compress, as raw content.
    let magic = 0xEC30A437_u32.to_le_bytes();
    assert_eq!(DICTIONARY.get(..4), Some(magic.as_slice()));
    let id = zstd::zstd_safe::get_dict_id_from_dict(DICTIONARY);
    assert!(id.is_some(), "the dictionary has no ID");
}

#[test]
fn a_message_round_trips_through_the_dictionary() {
    let message = message();
    for kind in [Kind::Message, Kind::Chunk] {
        let compressed = compress(&message, kind).unwrap();
        assert!(compressed.len() < message.len(), "{kind:?} did not shrink");
        let id = zstd::zstd_safe::get_dict_id_from_frame(&compressed);
        assert_eq!(id, zstd::zstd_safe::get_dict_id_from_dict(DICTIONARY));
        assert_eq!(decompress(&compressed, message.len()).unwrap(), message);
    }
}

#[test]
fn too_few_bytes_go_as_they_are() {
    assert_eq!(compress(&[b'a'; 255], Kind::Message), None);
    assert!(compress(&[b'a'; 256], Kind::Message).is_some());
}

/// `length` bytes of a xorshift's output, which no compressor shrinks.
pub(crate) fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

#[test]
fn bytes_that_do_not_shrink_go_as_they_are() {
    assert_eq!(compress(&noise(4096), Kind::Chunk), None);
}

#[test]
fn decompressing_refuses_more_than_its_limit() {
    let message = message();
    let compressed = compress(&message, Kind::Message).unwrap();
    let error = decompress(&compressed, message.len() - 1).unwrap_err();
    assert!(error.to_string().contains("past the"), "{error:#}");
}
