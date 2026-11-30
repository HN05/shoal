use serde_json::json;

use super::{FileRead, Piece};
use crate::Framing;

fn records(values: &[serde_json::Value]) -> Vec<Piece> {
    values.iter().cloned().map(Piece::Record).collect()
}

#[test]
fn a_partial_line_waits_for_the_rest() {
    let mut file = FileRead::new(Framing::Lines);
    let first = b"{\"a\":1}\n{\"b\"";

    assert_eq!(file.take(0, first), records(&[json!({"a": 1})]));
    assert_eq!(
        file.take(first.len() as u64, b":2}\n"),
        records(&[json!({"b": 2})])
    );
}

#[test]
fn blank_lines_and_carriage_returns_make_no_records() {
    let mut file = FileRead::new(Framing::Lines);

    let pieces = file.take(0, b"{\"a\":1}\r\n\n  \n{\"b\":2}\n");

    assert_eq!(pieces, records(&[json!({"a": 1}), json!({"b": 2})]));
}

#[test]
fn a_line_without_json_is_unreadable() {
    let mut file = FileRead::new(Framing::Lines);

    let pieces = file.take(0, b"{\"a\":\n{\"b\":2}\n");

    assert_eq!(
        pieces,
        vec![
            Piece::Unreadable("{\"a\":".to_owned()),
            Piece::Record(json!({"b": 2}))
        ]
    );
}

#[test]
fn bytes_after_a_gap_start_at_the_next_line() {
    let mut file = FileRead::new(Framing::Lines);
    assert_eq!(file.take(0, b"{\"a\""), Vec::new());

    let pieces = file.take(20, b"\"cut\"}\n{\"c\":3}\n");

    assert_eq!(pieces, records(&[json!({"c": 3})]));
}

#[test]
fn a_file_s_first_bytes_past_its_start_begin_a_record() {
    let mut file = FileRead::new(Framing::Lines);

    let pieces = file.take(20, b"{\"c\":3}\n");

    assert_eq!(pieces, records(&[json!({"c": 3})]));
}

#[test]
fn bytes_given_before_are_skipped() {
    let mut file = FileRead::new(Framing::Lines);
    let first = b"{\"a\":1}\n{\"b\"";
    file.take(0, first);

    assert_eq!(file.take(0, first), Vec::new());
    assert_eq!(
        file.take(8, b"{\"b\":2}\n"),
        records(&[json!({"b": 2})]),
        "the bytes from where it read to complete the pending line"
    );
}

#[test]
fn a_document_is_read_once_whole() {
    let mut file = FileRead::new(Framing::Document);

    assert_eq!(file.take(0, b"{\"a\":"), Vec::new());
    assert_eq!(file.take(5, b"1}"), records(&[json!({"a": 1})]));
    assert_eq!(file.take(7, b" "), Vec::new());
}

#[test]
fn an_ignored_file_makes_no_records() {
    let mut file = FileRead::new(Framing::Ignored);

    assert_eq!(file.take(0, b"{\"a\":1}\n"), Vec::new());
}
