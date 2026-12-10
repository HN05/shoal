use std::path::Path;

use crate::{ClaudeCode, Codex, Session, test_support::summary};

const TRANSCRIPT: &[u8] = include_bytes!("../../fixtures/claude/session.jsonl");

/// The events of `bytes`, given to the session in pieces of `size` bytes.
fn read_in_pieces(session: &mut Session, file: &str, bytes: &[u8], size: usize) -> Vec<String> {
    bytes
        .chunks(size)
        .enumerate()
        .flat_map(|(index, piece)| session.read(Path::new(file), (index * size) as u64, piece))
        .map(|event| summary(&event))
        .collect()
}

#[test]
fn a_file_read_in_pieces_makes_the_events_it_makes_whole() {
    let whole = read_in_pieces(
        &mut Session::new(ClaudeCode::default()),
        "s.jsonl",
        TRANSCRIPT,
        TRANSCRIPT.len(),
    );

    for size in [3, 17, 256, 4096] {
        let pieces = read_in_pieces(
            &mut Session::new(ClaudeCode::default()),
            "s.jsonl",
            TRANSCRIPT,
            size,
        );
        assert_eq!(pieces, whole, "in pieces of {size} bytes");
    }
}

#[test]
fn bytes_from_offset_0_start_the_file_over() {
    let mut session = Session::new(ClaudeCode::default());
    let first = read_in_pieces(&mut session, "s.jsonl", TRANSCRIPT, TRANSCRIPT.len());
    session.read(Path::new("s.jsonl"), TRANSCRIPT.len() as u64, b"{\"type\":");

    let again = read_in_pieces(&mut session, "s.jsonl", TRANSCRIPT, TRANSCRIPT.len());

    assert_eq!(
        again, first,
        "the usage and subagents the file told are told again, and the partial line is gone"
    );
}

#[test]
fn a_file_started_over_past_offset_0_tells_its_events_again() {
    let mut session = Session::new(ClaudeCode::default());
    let first = read_in_pieces(&mut session, "s.jsonl", TRANSCRIPT, TRANSCRIPT.len());
    let file = Path::new("s.jsonl");
    session.read(file, TRANSCRIPT.len() as u64, b"{\"type\":");

    session.start_over(file);
    let again: Vec<_> = session.read(file, 1_000_000, TRANSCRIPT);

    assert_eq!(
        again.iter().map(summary).collect::<Vec<_>>(),
        first,
        "a reset from a file's tail reads its first bytes as whole records"
    );
}

#[test]
fn each_file_keeps_its_own_partial_line() {
    let mut session = Session::new(Codex::default());
    let message = |text: &str| {
        format!(r#"{{"type":"event_msg","payload":{{"type":"user_message","message":"{text}"}}}}"#)
    };
    let (a, b) = (message("from a"), message("from b"));
    let (a_start, a_end) = a.split_at(10);

    let mut events = session.read(Path::new("a.jsonl"), 0, a_start.as_bytes());
    events.extend(session.read(Path::new("b.jsonl"), 0, format!("{b}\n").as_bytes()));
    events.extend(session.read(Path::new("a.jsonl"), 10, format!("{a_end}\n").as_bytes()));

    let events: Vec<_> = events.iter().map(summary).collect();
    assert_eq!(events, ["b.jsonl: user: from b", "a.jsonl: user: from a"]);
}

#[test]
fn a_line_without_json_is_unreadable_and_the_session_goes_on() {
    let mut session = Session::new(Codex::default());

    let events = read_in_pieces(&mut session, "r.jsonl", b"{\"type\":\n", 100);

    assert_eq!(events, ["r.jsonl: unreadable: {\"type\":"]);
}

#[test]
fn each_event_names_where_its_record_starts_and_whole_records_end() {
    let mut session = Session::new(Codex::default());
    let message = |text: &str| {
        format!(r#"{{"type":"event_msg","payload":{{"type":"user_message","message":"{text}"}}}}"#)
    };
    let (first, second) = (message("first"), message("second"));
    let file = Path::new("r.jsonl");
    let bytes = format!("{first}\n{second}\n{{\"type\"");

    let offsets: Vec<_> = session
        .read(file, 40, bytes.as_bytes())
        .iter()
        .map(|event| event.offset)
        .collect();

    let second_at = 40 + first.len() as u64 + 1;
    assert_eq!(offsets, [40, second_at]);
    assert_eq!(
        session.whole_to(file),
        Some(second_at + second.len() as u64 + 1)
    );
}

#[test]
fn a_page_s_events_come_newest_first_with_each_response_s_latest_usage() {
    let usage = |output: u64| {
        format!(
            r#"{{"type":"assistant","message":{{"id":"m","content":[],"usage":{{"output_tokens":{output}}}}}}}"#
        )
    };
    let user = r#"{"type":"user","message":{"content":"hi"}}"#;
    let file = format!("{user}\n{}\n{}\n", usage(1), usage(2));

    let records = crate::Page(0).records(0, file.as_bytes(), true).unwrap();
    let events: Vec<_> = Session::new(ClaudeCode::default())
        .page(Path::new("t.jsonl"), records)
        .iter()
        .map(summary)
        .collect();

    assert_eq!(
        events,
        [
            "t.jsonl: usage Some(\"m\") by None at None: in 0 read 0 written 0 for 1h 0 out 2 reasoning 0",
            "t.jsonl: user: hi",
        ]
    );
}

#[test]
fn a_document_is_page_0_whole_and_a_file_of_lines_keeps_whole_lines() {
    let session = Session::new(ClaudeCode::default());
    // A subagent's description, pretty-printed, without a final newline.
    let description = b"{\n  \"toolUseId\": \"t\"\n}";
    let file = Path::new("p/s/subagents/agent-a.meta.json");

    let whole = session.page_records(file, crate::Page(0), (0, description), true);
    let partial = session.page_records(file, crate::Page(0), (0, &description[..5]), false);
    let lines = session.page_records(Path::new("s.jsonl"), crate::Page(0), (0, description), true);

    assert_eq!(whole.map(|records| records.bytes), Some(&description[..]));
    assert_eq!(partial, None, "a document waits for its end");
    assert_eq!(
        lines.map(|records| records.bytes.len()),
        Some(description.len() - 1),
        "a file of lines ends at its last newline"
    );
}
