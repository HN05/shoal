use std::{collections::BTreeMap, path::PathBuf};

use agent_sessions::{Event, EventKind};
use shoal_protocol::transcripts::events::{EventsRead, FileIdentity, SessionEvents};

use super::{Cursor, RESUME_BYTES};

fn identity(inode: u64) -> FileIdentity {
    FileIdentity {
        device: 1,
        inode,
        created: None,
        head: 7,
    }
}

/// Where a follow read `count` subagent files to, the file at index `i` to
/// `i` bytes.
fn subagents(count: u64) -> BTreeMap<PathBuf, EventsRead> {
    let file = |index| {
        let file = format!("p/s1/subagents/agent-{index:032}.jsonl").into();
        let read = EventsRead {
            identity: identity(index),
            to: index,
        };
        (file, read)
    };
    (0..count).map(file).collect()
}

/// The events of records of `file` at `offsets`, from `from` to `to`.
fn events(file: &str, identity: FileIdentity, from: u64, offsets: &[u64]) -> SessionEvents {
    let event = |&offset| Event {
        file: file.into(),
        offset,
        timestamp: None,
        kind: EventKind::UserMessage {
            text: offset.to_string(),
        },
    };
    SessionEvents {
        file: file.into(),
        identity,
        from,
        to: offsets.last().map_or(from, |last| last + 10),
        reset: false,
        events: offsets.iter().map(event).collect(),
    }
}

#[test]
fn a_request_carries_the_files_read_furthest_within_its_share_of_a_frame() {
    let mut cursor = Cursor::holding(subagents(2000));

    let from = cursor.resume();

    let spent = serde_json::to_string(&from).unwrap().len();
    assert!(spent <= RESUME_BYTES, "{spent} bytes");
    assert!(
        from.len() < 2000 && !from.is_empty(),
        "{} files",
        from.len()
    );
    let furthest = from.values().map(|read| read.to).min().unwrap();
    let left_out = cursor.replaying.values().map(|read| read.to).max().unwrap();
    assert!(
        left_out < furthest,
        "{left_out} is left out before {furthest}"
    );
}

#[test]
fn a_file_sent_again_passes_on_only_what_the_follow_had_not_read() {
    let file = "p/s1/subagents/agent-a.jsonl";
    let read = EventsRead {
        identity: identity(1),
        to: 200,
    };
    let mut cursor = Cursor::holding(BTreeMap::from([(file.into(), read)]));
    cursor.replaying = cursor.read.clone().into_iter().collect();

    let again = cursor.take(events(file, identity(1), 100, &[100, 150, 200, 250]));
    let next = cursor.take(events(file, identity(1), 260, &[260]));

    let again = again.unwrap();
    let offsets: Vec<_> = again.events.iter().map(|event| event.offset).collect();
    assert_eq!((again.from, offsets), (200, vec![200, 250]));
    assert!(next.is_some(), "the file is replayed once");
}

#[test]
fn a_file_sent_again_as_another_file_comes_as_a_reset() {
    let file = "p/s1.jsonl";
    let read = EventsRead {
        identity: identity(1),
        to: 200,
    };
    let mut cursor = Cursor::holding(BTreeMap::from([(file.into(), read)]));
    cursor.replaying = cursor.read.clone().into_iter().collect();

    let again = cursor.take(events(file, identity(2), 0, &[0, 50])).unwrap();

    assert!(again.reset && again.events.len() == 2, "{again:?}");
}

#[test]
fn a_file_sent_again_ending_before_where_the_follow_read_it_comes_as_a_reset() {
    let file = "p/s1/subagents/agent-a.jsonl";
    let read = EventsRead {
        identity: identity(1),
        to: 200,
    };
    let mut cursor = Cursor::holding(BTreeMap::from([(file.into(), read)]));
    cursor.replaying = cursor.read.clone().into_iter().collect();

    // Written again in place, shorter, with its first record kept.
    let again = cursor.take(events(file, identity(1), 0, &[0, 50])).unwrap();

    assert!(again.reset && again.events.len() == 2, "{again:?}");
}
