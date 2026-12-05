use std::collections::BTreeMap;

use shoal_forge_types::{items::link::LinkKind, updates::SnapshotState};
use shoal_ids::member_ids::MemberId;

use super::*;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_800_000_000 + seconds)
}

fn latest(outcome: ReadOutcome, read_at: UnixTime, received_at: UnixTime) -> Latest {
    let ReadOutcome::Read { snapshot, state } = outcome else {
        panic!("a whole read was expected, not {outcome:?}");
    };
    Latest {
        received_at,
        read_at,
        machine: MemberId::from("b".to_owned()),
        snapshot,
        state,
    }
}

#[test]
fn a_whole_read_shares_the_item_with_its_state() {
    let read = Snapshot::default().with_state(Some(SnapshotState::Merged));
    let shared = latest(shared_outcome(&read), at(0), at(1));
    let taken = Taken::whole(shared).unwrap();
    assert_eq!(taken.snapshot.state(), Some(SnapshotState::Merged));
    assert_eq!(taken.began, at(0));
}

#[test]
fn a_space_takes_only_reads_that_began_since_it_last_recorded_the_item() {
    let observed = Observed {
        since: at(0),
        noted: Mutex::default(),
    };
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    let url = "https://forge.example/o/r/pulls/1".to_owned();
    let new = |space: &SpaceId, record, began| observed.began_since(space, &url, record, began);
    assert!(new(&space, Record::Cursor, at(1)), "nothing recorded yet");
    assert!(
        !new(&space, Record::Cursor, at(0)),
        "a read that began before the daemon started may be one it recorded"
    );
    // The space records a whole read that began at 5, then a failure.
    observed.note(&space, Record::Cursor, [&url].into_iter(), at(6));
    observed.note(&space, Record::Cursor, [&url].into_iter(), at(9));
    assert!(
        !new(&space, Record::Cursor, at(5)),
        "the whole read, sent again once a link reopens, is not taken twice"
    );
    assert!(
        new(&space, Record::Baseline, at(5)),
        "the baseline did not record it"
    );
    assert!(new(&other, Record::Cursor, at(5)), "another space takes it");
    assert!(new(&space, Record::Cursor, at(10)), "a later read is taken");

    observed.keep(&space, &[]);
    assert!(
        new(&space, Record::Cursor, at(5)),
        "a space forgets what it no longer follows"
    );
}

#[test]
fn a_read_that_missed_part_of_the_item_shares_its_failure() {
    let unread = Snapshot::unread_item(LinkKind::Pr, &anyhow::anyhow!("HTTP 502"));
    let ReadOutcome::Failed { errors } = shared_outcome(&unread) else {
        panic!("an unread item shares its failure");
    };
    assert_eq!(errors.into_values().collect::<Vec<_>>(), ["HTTP 502"]);
    let mut partial = serde_json::to_value(Snapshot::default()).unwrap();
    partial["errors"] = serde_json::json!({"checks": "HTTP 502"});
    let partial: Snapshot = serde_json::from_value(partial).unwrap();
    let errors = BTreeMap::from([("checks".to_owned(), "HTTP 502".to_owned())]);
    assert_eq!(shared_outcome(&partial), ReadOutcome::Failed { errors });
}

#[test]
fn a_failure_read_elsewhere_keeps_the_previous_observation_beside_its_errors() {
    let errors = BTreeMap::from([("checks".to_owned(), "HTTP 502".to_owned())]);
    let taken = Snapshot::failed_elsewhere(LinkKind::Pr, errors);
    assert!(taken.unread(), "{taken:?}");
    assert_eq!(taken.errors().collect::<Vec<_>>(), [("checks", "HTTP 502")]);
}

#[test]
fn a_space_that_is_still_present_keeps_what_it_recorded() {
    let observed = Observed {
        since: at(0),
        noted: Mutex::default(),
    };
    let url = "https://forge.example/o/r/pulls/1".to_owned();
    let workspace = shoal_protocol::test_support::workspace("busy", "repo", "fix", "/r".as_ref());
    let space = Space::from(workspace);
    observed.note(&space.id, Record::Cursor, [&url].into_iter(), at(6));

    // A space updating for a while is present, though no poll reads it.
    observed.keep_spaces(std::slice::from_ref(&space));
    assert!(!observed.began_since(&space.id, &url, Record::Cursor, at(5)));
    observed.keep_spaces(&[]);
    assert!(observed.began_since(&space.id, &url, Record::Cursor, at(5)));
}
