use std::{fs, path::Path};

use agent_sessions::{Codex, Session};
use shoal_protocol::transcripts::events::{EventsRead, FileIdentity};

use super::caught_up;
use crate::spaces::following::{feeds::FileEnd, rollouts};

/// A rollout of 600 messages of 1,000 bytes each at `path`.
fn rollout(path: &Path) -> FileEnd {
    let whole_to = rollouts::write(path, 600);
    FileEnd {
        file: "r.jsonl".into(),
        path: path.to_owned(),
        identity: rollouts::identity(path),
        whole_to,
    }
}

fn read(end: &FileEnd, to: u64) -> Option<EventsRead> {
    Some(EventsRead {
        identity: end.identity.clone(),
        to,
    })
}

/// Where the events start and end, whether they reset, and the first
/// message's number.
fn caught(end: &FileEnd, read: Option<EventsRead>) -> Option<(u64, u64, bool, String)> {
    let events = caught_up(end, (read, false), Session::new(Codex::default())).unwrap()?;
    let (_, first) = rollouts::message(&events.events[0]);
    Some((events.from, events.to, events.reset, first))
}

#[test]
fn a_new_client_catches_up_from_the_last_page_s_first_record() {
    let dir = tempfile::tempdir().unwrap();
    let end = rollout(&dir.path().join("r.jsonl"));

    let caught = caught(&end, None);

    // The last page starts at 524,288, the record at 525,000 the first in
    // it.
    assert_eq!(caught, Some((525_000, 600_000, false, "000525".into())));
}

#[test]
fn a_client_in_the_last_page_catches_up_from_where_it_read_to() {
    let dir = tempfile::tempdir().unwrap();
    let end = rollout(&dir.path().join("r.jsonl"));

    let caught = caught(&end, read(&end, 590_000));
    let current = caught_up(
        &end,
        (read(&end, 600_000), false),
        Session::new(Codex::default()),
    );

    assert_eq!(caught, Some((590_000, 600_000, false, "000590".into())));
    assert!(
        current.unwrap().is_none(),
        "a client that read all needs none"
    );
}

#[test]
fn a_client_behind_the_last_page_skips_to_it_and_one_of_another_file_resets() {
    let dir = tempfile::tempdir().unwrap();
    let end = rollout(&dir.path().join("r.jsonl"));
    let other = Some(EventsRead {
        identity: FileIdentity {
            inode: end.identity.inode + 1,
            ..end.identity.clone()
        },
        to: 100_000,
    });

    let behind = caught(&end, read(&end, 100_000));
    let rewritten = caught(&end, other);

    assert_eq!(behind, Some((525_000, 600_000, false, "000525".into())));
    assert_eq!(rewritten, Some((525_000, 600_000, true, "000525".into())));
}

#[test]
fn a_client_whose_file_was_started_over_catches_up_as_a_reset() {
    let dir = tempfile::tempdir().unwrap();
    let end = rollout(&dir.path().join("r.jsonl"));

    let caught = caught_up(&end, (None, true), Session::new(Codex::default()));

    let caught = caught.unwrap().unwrap();
    assert_eq!((caught.from, caught.reset), (525_000, true));
}

#[test]
fn a_client_that_read_past_a_file_now_shorter_catches_up_as_a_reset() {
    let dir = tempfile::tempdir().unwrap();
    let end = rollout(&dir.path().join("r.jsonl"));

    // Read to 700,000 bytes of the file it had, now 600,000 long.
    let caught = caught(&end, read(&end, 700_000));

    assert_eq!(caught, Some((525_000, 600_000, true, "000525".into())));
}

#[test]
fn a_client_resuming_between_two_reports_of_one_total_gets_no_usage_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    let count = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":5},"last_token_usage":{"input_tokens":5}}}}"#;
    // As Codex reports usage again when only its rate limits changed.
    fs::write(&path, format!("{FILLER}{count}\n{count}\n")).unwrap();
    let whole_to = 2 * (count.len() as u64 + 1);
    let end = FileEnd {
        file: "r.jsonl".into(),
        path: path.clone(),
        identity: rollouts::identity(&path),
        whole_to,
    };

    let caught = caught_up(
        &end,
        (read(&end, count.len() as u64 + 1), false),
        Session::new(Codex::default()),
    );

    let caught = caught.unwrap().unwrap();
    assert!(caught.events.is_empty(), "{:?}", caught.events);
    assert_eq!((caught.from, caught.to), (count.len() as u64 + 1, whole_to));
}

#[test]
fn a_total_reported_again_across_the_last_page_s_start_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    let count = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":5},"last_token_usage":{"input_tokens":5}}}}"#;
    // Messages up to 262,000 bytes, a quiet record, then the report starting
    // in page 0 and its copy starting in page 1, the last.
    let before = rollouts::write(&path, 262);
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, format!("{FILLER}{count}\n{count}\n").as_bytes()).unwrap();
    let end = FileEnd {
        file: "r.jsonl".into(),
        path: path.clone(),
        identity: rollouts::identity(&path),
        whole_to: before + FILLER.len() as u64 + 2 * (count.len() as u64 + 1),
    };

    let caught = caught_up(&end, (None, false), Session::new(Codex::default()));

    let caught = caught.unwrap().unwrap();
    let copy = before + FILLER.len() as u64 + count.len() as u64 + 1;
    assert_eq!(caught.from, copy, "the copy starts the last page");
    assert!(caught.events.is_empty(), "{:?}", caught.events);
}

/// A record that makes no event, which moves the next records along.
const FILLER: &str = "{\"type\":\"turn_context\"}\n";
