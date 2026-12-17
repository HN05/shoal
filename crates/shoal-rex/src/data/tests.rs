use std::num::NonZeroU64;

use super::{
    End,
    decoder::{Decoder, Metadata, Piece, Resize},
    handshake::{self, Answer, RejectReason, Ticket},
    recovery::{Failure, Stage, Step, next_step},
};
use crate::{ClientId, Error};

const NONCE: NonZeroU64 = NonZeroU64::new(77).unwrap();

fn record(tag: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = tag.to_le_bytes().to_vec();
    bytes.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(body);
    bytes
}

fn snapshot() -> Vec<u8> {
    let mut bytes = b"GHOSTSNP\x01\x00".to_vec();
    bytes.extend(record(1, b"grid"));
    bytes.extend(record(6, b""));
    bytes
}

fn metadata(nonce: u64, json: &str) -> Vec<u8> {
    format!("\x1b_rex1;{nonce};{json}\x1b\\").into_bytes()
}

/// A snapshot, then output around this channel's metadata, a look-alike from a program and
/// a message type the client does not know.
fn stream() -> Vec<u8> {
    let mut bytes = snapshot();
    bytes.extend(b"\x1b[1mhello ");
    bytes.extend(metadata(
        77,
        r#"{"type":"resize","cols":80,"rows":24,"owner":"client:1"}"#,
    ));
    bytes.extend(b"world");
    bytes.extend(metadata(78, r#"{"type":"resize","cols":1,"rows":1}"#));
    bytes.extend(metadata(77, r#"{"type":"future","value":1}"#));
    bytes.extend(metadata(77, r#"{"type":"child_exited","exit_code":3}"#));
    bytes.extend(b"\x1b");
    bytes
}

fn expected() -> Vec<Piece> {
    let mut lookalike = b"world".to_vec();
    lookalike.extend(metadata(78, r#"{"type":"resize","cols":1,"rows":1}"#));
    vec![
        Piece::Snapshot(snapshot()),
        Piece::Output(b"\x1b[1mhello ".to_vec()),
        Piece::Metadata(Metadata::Resize(Resize {
            columns: 80,
            rows: 24,
            cell_width_px: 0,
            cell_height_px: 0,
            owner: Some(ClientId::new("client:1")),
        })),
        Piece::Output(lookalike),
        Piece::Metadata(Metadata::ChildExited { exit_code: Some(3) }),
    ]
}

/// Joins adjacent output, whose boundaries carry no meaning.
fn decode(chunks: &[&[u8]]) -> (Vec<Piece>, Decoder) {
    let mut decoder = Decoder::new(NONCE);
    let mut pieces = Vec::new();
    for chunk in chunks {
        decoder.feed(chunk, &mut pieces).unwrap();
    }
    let mut joined: Vec<Piece> = Vec::new();
    for piece in pieces {
        match (joined.last_mut(), piece) {
            (Some(Piece::Output(previous)), Piece::Output(output)) => previous.extend(output),
            (_, piece) => joined.push(piece),
        }
    }
    (joined, decoder)
}

#[test]
fn a_stream_decodes_the_same_when_split_at_any_byte() {
    let bytes = stream();
    let (whole, decoder) = decode(&[&bytes]);
    assert_eq!(whole, expected());
    assert_eq!(decoder.received(), bytes.len() as u64);
    for split in 0..=bytes.len() {
        let (pieces, _) = decode(&[&bytes[..split], &bytes[split..]]);
        assert_eq!(pieces, expected(), "split at byte {split}");
    }
    let bytes_one_at_a_time: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(decode(&bytes_one_at_a_time).0, expected());
}

#[test]
fn a_trailing_escape_waits_for_the_next_bytes() {
    let bytes = stream();
    let (pieces, _) = decode(&[&bytes, b"[0m"]);
    let mut expected = expected();
    expected.push(Piece::Output(b"\x1b[0m".to_vec()));
    assert_eq!(pieces, expected);
}

#[test]
fn a_stream_that_is_not_a_ghostty_snapshot_is_refused() {
    let mut decoder = Decoder::new(NONCE);
    let error = decoder.feed(b"plain output", &mut Vec::new()).unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error}");
}

#[test]
fn unterminated_metadata_over_one_mebibyte_is_refused() {
    let mut decoder = Decoder::new(NONCE);
    let mut pieces = Vec::new();
    decoder.feed(&snapshot(), &mut pieces).unwrap();
    decoder.feed(b"\x1b_rex1;77;{", &mut pieces).unwrap();
    let error = decoder
        .feed(&vec![b' '; 1024 * 1024], &mut pieces)
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error}");
}

#[test]
fn handshake_messages_use_the_documented_layout() {
    let ticket = Ticket::parse("AAECAwQFBgcICQoLDA0ODw").unwrap();
    let hello = handshake::hello(&ticket);
    assert_eq!(hello, [&[1][..], &(0..16).collect::<Vec<u8>>()].concat());

    let mut welcome = vec![0x81];
    welcome.extend([9; 16]);
    welcome.extend([0; 3]);
    welcome.extend(60_000u32.to_le_bytes());
    welcome.extend(77u64.to_le_bytes());
    let Answer::Welcome(accepted) = handshake::answer(&welcome).unwrap() else {
        panic!("a WELCOME is accepted");
    };
    assert_eq!(accepted.retention.as_secs(), 60);
    assert_eq!(accepted.nonce, NONCE);

    let resume = handshake::resume(&accepted.token, 513);
    assert_eq!(resume[0], 2);
    assert_eq!(resume[1..17], [9; 16]);
    assert_eq!(resume[17..], 513u64.to_le_bytes());

    assert_eq!(
        handshake::answer(&[0x82, 0x07]).unwrap(),
        Answer::Reject(RejectReason::WrongSubprotocol)
    );
    welcome.truncate(24);
    welcome.extend(0u64.to_le_bytes());
    assert!(handshake::answer(&welcome).is_err());
    assert!(Ticket::parse("AAEC").is_err());
}

#[test]
fn a_dropped_connection_resumes_and_a_refused_resume_restarts() {
    assert_eq!(next_step(Stage::Streaming, &Failure::Dropped), Step::Resume);
    let keepalive = Failure::Closed {
        code: 1001,
        reason: "keepalive timeout".into(),
    };
    assert_eq!(next_step(Stage::Streaming, &keepalive), Step::Resume);
    let expired = Failure::Rejected(RejectReason::UnknownTicket);
    assert_eq!(next_step(Stage::Resuming, &expired), Step::Restart);
    let short_count = Failure::Rejected(RejectReason::Unavailable);
    assert_eq!(next_step(Stage::Resuming, &short_count), Step::Restart);
    let required = Failure::Closed {
        code: 1013,
        reason: String::new(),
    };
    assert_eq!(next_step(Stage::Streaming, &required), Step::Restart);
}

#[test]
fn an_expired_ticket_gets_a_new_one_but_a_wrong_subprotocol_fails() {
    let expired = Failure::Rejected(RejectReason::UnknownTicket);
    assert_eq!(next_step(Stage::Opening, &expired), Step::Restart);
    let wrong = Failure::Rejected(RejectReason::WrongSubprotocol);
    assert_eq!(next_step(Stage::Opening, &wrong), Step::Fail);
    let busy = Failure::Rejected(RejectReason::AlreadyStreaming);
    assert_eq!(next_step(Stage::Opening, &busy), Step::Fail);
}

#[test]
fn control_loss_and_a_new_server_are_told_apart() {
    let lost = Failure::Control(Error::ControlLost);
    assert_eq!(next_step(Stage::Resuming, &lost), Step::Restart);
    assert_eq!(
        next_step(Stage::Resuming, &Failure::ServerRestarted),
        Step::End(End::ServerRestarted)
    );
    let gone = Failure::Control(Error::Api {
        method: "data.connect".into(),
        code: "not_found".into(),
        status: 404,
        message: "block not found".into(),
    });
    assert_eq!(
        next_step(Stage::Opening, &gone),
        Step::End(End::BlockClosed)
    );
}

#[test]
fn server_closes_end_or_fail_the_stream_by_status() {
    let closed = |code| Failure::Closed {
        code,
        reason: String::new(),
    };
    assert_eq!(
        next_step(Stage::Streaming, &closed(4000)),
        Step::End(End::BlockClosed)
    );
    assert_eq!(
        next_step(Stage::Streaming, &closed(1000)),
        Step::End(End::Finished)
    );
    assert_eq!(next_step(Stage::Streaming, &closed(1008)), Step::Fail);
}
