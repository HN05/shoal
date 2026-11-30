use std::fs;

use shoal_protocol::transcripts::ReadTo;

use super::{BLOCK, CHUNK, read_from, read_on, read_range, tail_start};

/// Where a read of `path` from `offset`, where it was read to then, starts
/// and the bytes it gains.
fn read(path: &std::path::Path, offset: u64) -> (u64, Vec<u8>) {
    let gained = read_from(
        path,
        ReadTo {
            offset,
            size: offset,
        },
    )
    .unwrap();
    (gained.offset, gained.bytes)
}

#[test]
fn a_file_is_read_on_from_where_the_last_read_ended() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, "first\n").unwrap();
    assert_eq!(read(&path, 0), (0, b"first\n".to_vec()));
    fs::write(&path, "first\nsecond\n").unwrap();
    assert_eq!(read(&path, 6), (6, b"second\n".to_vec()));
    assert_eq!(read(&path, 13), (13, Vec::new()));
}

#[test]
fn a_file_that_shrank_is_read_again_from_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, "new\n").unwrap();
    let seen = ReadTo {
        offset: 13,
        size: 13,
    };
    let gained = read_from(&path, seen).unwrap();
    assert_eq!((gained.offset, gained.size, gained.rewritten), (0, 4, true));
}

#[test]
fn a_file_shorter_than_it_was_though_not_than_its_offset_is_read_again_from_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, "rewritten\n").unwrap();
    // Read to 4 when it was 20 bytes long.
    let seen = ReadTo {
        offset: 4,
        size: 20,
    };
    let gained = read_from(&path, seen).unwrap();
    assert_eq!((gained.offset, gained.rewritten), (0, true));
    assert_eq!(gained.bytes, b"rewritten\n");
}

#[test]
fn a_large_file_comes_a_chunk_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, vec![b'x'; CHUNK + 1]).unwrap();
    let (_, first) = read(&path, 0);
    assert_eq!(first.len(), CHUNK);
    let (offset, rest) = read(&path, first.len() as u64);
    assert_eq!((offset, rest.len()), (CHUNK as u64, 1));
}

#[test]
fn a_whole_chunk_of_a_file_with_the_longest_path_fits_in_a_frame() {
    use shoal_protocol::{
        protocol::{Body, MAX_FRAME, Response},
        transcripts::SessionBytes,
    };
    let path = "p".repeat(4096);
    let bytes = SessionBytes::new(path.into(), u64::MAX, u64::MAX, &[0xff; CHUNK]);
    let frame = Response::new(u64::MAX, Body::SessionBytes(bytes));
    assert!(serde_json::to_vec(&frame).unwrap().len() < MAX_FRAME);
}

/// Where a follow with `tail` starts a file holding `contents`.
fn tail_of(contents: &[u8], tail: u64) -> u64 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, contents).unwrap();
    tail_start(&path, tail).unwrap()
}

#[test]
fn a_tail_starts_at_the_first_line_start_in_the_file_s_last_bytes() {
    let contents = b"first\nsecond\nthird\n";
    assert_eq!(tail_of(contents, 7), 13);
    assert_eq!(tail_of(contents, 10), 13);
    assert_eq!(tail_of(contents, 13), 6);
}

#[test]
fn a_tail_as_long_as_the_file_starts_at_its_start() {
    assert_eq!(tail_of(b"first\nsecond\n", 13), 0);
    assert_eq!(tail_of(b"first\nsecond\n", 100), 0);
}

#[test]
fn a_tail_inside_one_line_starts_at_that_line_s_start() {
    let long = [b"first\n".as_slice(), &[b'x'; 3 * BLOCK as usize], b"\n"].concat();
    assert_eq!(tail_of(&long, 10), 6);
    assert_eq!(tail_of(&[b'x'; 100], 10), 0);
}

#[test]
fn an_empty_tail_starts_after_the_last_complete_line() {
    assert_eq!(tail_of(b"first\nsecond\n", 0), 13);
    assert_eq!(tail_of(b"first\npartial", 0), 6);
}

#[test]
fn a_tail_starts_only_a_file_the_follow_has_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, "first\nsecond\n").unwrap();
    let tailed = read_on(&path, None, Some(7)).unwrap();
    assert_eq!((tailed.offset, tailed.bytes), (6, b"second\n".to_vec()));
    let seen = ReadTo {
        offset: 2,
        size: 13,
    };
    let read = read_on(&path, Some(seen), Some(7)).unwrap();
    assert_eq!(read.offset, 2);
    let whole = read_on(&path, None, None).unwrap();
    assert_eq!(whole.offset, 0);
}

#[test]
fn a_range_read_returns_the_bytes_asked_for_up_to_the_file_s_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, "first\nsecond\n").unwrap();
    assert_eq!(read_range(&path, 6..12).unwrap(), (13, b"second".to_vec()));
    assert_eq!(read_range(&path, 10..40).unwrap(), (13, b"nd\n".to_vec()));
    assert_eq!(read_range(&path, 40..50).unwrap(), (13, Vec::new()));
}

#[test]
fn a_range_read_returns_at_most_a_chunk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    fs::write(&path, vec![b'x'; CHUNK + 10]).unwrap();
    let (_, bytes) = read_range(&path, 0..u64::MAX).unwrap();
    assert_eq!(bytes.len(), CHUNK);
}
