use http_body_util::Full;
use hyper::body::Bytes;

use super::*;

fn body(text: Vec<u8>) -> Full<Bytes> {
    Full::new(Bytes::from(text))
}

#[tokio::test]
async fn a_reservation_reads_its_key_and_version() {
    let text = br#"{"key": "Cargo-abc", "version": "v1", "cacheSize": 3}"#.to_vec();
    let reservation = read_reservation(body(text)).await.ok().unwrap();
    assert_eq!(
        (reservation.key.as_str(), reservation.version.as_str()),
        ("Cargo-abc", "v1")
    );
}

#[tokio::test]
async fn an_oversized_reservation_is_refused_unread() {
    let mut text = br#"{"key": ""#.to_vec();
    text.resize(MAX_RESERVATION_BYTES + 1, b'a');
    let Err(Refusal(status, _)) = read_reservation(body(text)).await else {
        panic!("an oversized reservation was read");
    };
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}
