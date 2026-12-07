use super::{FileRead, Line};
use crate::Framing;

/// Each line's offset and text.
fn lines(lines: Vec<Line>) -> Vec<(u64, String)> {
    lines
        .into_iter()
        .map(|line| (line.at, String::from_utf8(line.bytes).unwrap()))
        .collect()
}

fn at(at: u64, line: &str) -> (u64, String) {
    (at, line.to_owned())
}

#[test]
fn a_partial_line_waits_for_the_rest() {
    let mut file = FileRead::new(Framing::Lines);
    let first = b"{\"a\":1}\n{\"b\"";

    assert_eq!(lines(file.take(0, first)), [at(0, "{\"a\":1}\n")]);
    assert_eq!(file.whole_to(), 8, "the partial line starts where it waits");
    assert_eq!(
        lines(file.take(first.len() as u64, b":2}\n")),
        [at(8, "{\"b\":2}\n")]
    );
    assert_eq!(file.whole_to(), 16);
}

#[test]
fn blank_lines_make_no_records_and_keep_the_offsets_of_the_rest() {
    let mut file = FileRead::new(Framing::Lines);

    let read = lines(file.take(0, b"{\"a\":1}\r\n\n  \n{\"b\":2}\n"));

    assert_eq!(read, [at(0, "{\"a\":1}\r\n"), at(13, "{\"b\":2}\n")]);
}

#[test]
fn bytes_after_a_gap_start_at_the_next_line() {
    let mut file = FileRead::new(Framing::Lines);
    assert!(file.take(0, b"{\"a\"").is_empty());

    let read = lines(file.take(20, b"\"cut\"}\n{\"c\":3}\n"));

    assert_eq!(read, [at(27, "{\"c\":3}\n")]);
}

#[test]
fn a_file_s_first_bytes_past_its_start_begin_a_record() {
    let mut file = FileRead::new(Framing::Lines);

    let read = lines(file.take(20, b"{\"c\":3}\n"));

    assert_eq!(read, [at(20, "{\"c\":3}\n")]);
}

#[test]
fn bytes_given_before_are_skipped() {
    let mut file = FileRead::new(Framing::Lines);
    let first = b"{\"a\":1}\n{\"b\"";
    file.take(0, first);

    assert!(file.take(0, first).is_empty());
    assert_eq!(
        lines(file.take(8, b"{\"b\":2}\n")),
        [at(8, "{\"b\":2}\n")],
        "the bytes from where it read to complete the pending line"
    );
}

#[test]
fn a_document_is_read_once_whole() {
    let mut file = FileRead::new(Framing::Document);

    assert!(file.take(0, b"{\"a\":").is_empty());
    assert_eq!(lines(file.take(5, b"1}")), [at(0, "{\"a\":1}")]);
    assert!(file.take(7, b" ").is_empty());
}

#[test]
fn an_ignored_file_makes_no_records() {
    let mut file = FileRead::new(Framing::Ignored);

    assert!(file.take(0, b"{\"a\":1}\n").is_empty());
}
