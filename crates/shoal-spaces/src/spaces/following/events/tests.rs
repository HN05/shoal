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

/// A turn's context, which names its model and makes no event, with a
/// working directory long enough to span a page's start after 262,000 bytes
/// of messages.
fn context() -> String {
    let cwd = "x".repeat(150);
    format!(r#"{{"type":"turn_context","payload":{{"model":"gpt-6-sol","cwd":"{cwd}"}}}}"#)
}

/// A usage record, which leaves the model to the turn's context.
const USAGE: &str =
    r#"{"type":"token_usage_record","payload":{"response_id":"r","usage":{"input_tokens":5}}}"#;

/// The model each event's usage names.
fn models(events: &[agent_sessions::Event]) -> Vec<Option<String>> {
    events
        .iter()
        .map(|event| match &event.kind {
            agent_sessions::EventKind::Usage(usage) => usage.model.clone(),
            kind => panic!("{kind:?}"),
        })
        .collect()
}

#[test]
fn a_client_resuming_past_a_turn_s_context_gets_its_model_with_the_usage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    fs::write(&path, format!("{}\n{USAGE}\n", context())).unwrap();
    let resumed = context().len() as u64 + 1;
    let whole_to = resumed + USAGE.len() as u64 + 1;
    let end = FileEnd {
        file: "r.jsonl".into(),
        path: path.clone(),
        identity: rollouts::identity(&path),
        whole_to,
    };

    let caught = caught_up(
        &end,
        (read(&end, resumed), false),
        Session::new(Codex::default()),
    );

    let caught = caught.unwrap().unwrap();
    assert_eq!(models(&caught.events), [Some("gpt-6-sol".to_owned())]);
    assert_eq!((caught.from, caught.to), (resumed, whole_to));
}

#[test]
fn usage_starting_the_last_page_names_the_model_the_page_before_stated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    // Messages up to 262,000 bytes, a quiet record, then the context
    // starting in page 0 and the usage starting page 1, the last.
    let before = rollouts::write(&path, 262);
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(
        &mut file,
        format!("{FILLER}{}\n{USAGE}\n", context()).as_bytes(),
    )
    .unwrap();
    let usage = before + FILLER.len() as u64 + context().len() as u64 + 1;
    let end = FileEnd {
        file: "r.jsonl".into(),
        path: path.clone(),
        identity: rollouts::identity(&path),
        whole_to: usage + USAGE.len() as u64 + 1,
    };

    let caught = caught_up(&end, (None, false), Session::new(Codex::default()));

    let caught = caught.unwrap().unwrap();
    assert_eq!(caught.from, usage, "the usage starts the last page");
    assert_eq!(models(&caught.events), [Some("gpt-6-sol".to_owned())]);
}

/// A record that makes no event, which moves the next records along.
const FILLER: &str = "{\"type\":\"session_meta\"}\n";
