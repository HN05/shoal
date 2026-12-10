use super::*;

fn tail_of(bound: usize, chunks: &[&[u8]]) -> (Vec<u8>, u64) {
    let mut tail = Tail::new(bound);
    for chunk in chunks {
        tail.push(chunk);
    }
    tail.into_parts()
}

#[test]
fn a_body_within_the_bound_stays_whole() {
    assert_eq!(tail_of(6, &[b"abc", b"def"]), (b"abcdef".to_vec(), 0));
}

#[test]
fn a_longer_body_keeps_its_last_bytes() {
    assert_eq!(tail_of(4, &[b"abc", b"de", b"f"]), (b"cdef".to_vec(), 2));
}

#[test]
fn a_chunk_beyond_the_bound_replaces_what_came_before() {
    assert_eq!(
        tail_of(4, &[b"abc", b"defghij", b"k"]),
        (b"hijk".to_vec(), 7)
    );
}
