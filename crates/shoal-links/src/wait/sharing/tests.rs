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
    let (taken, read_at) = taken_snapshot(shared).unwrap();
    assert_eq!(taken.state(), Some(SnapshotState::Merged));
    assert_eq!(read_at, at(0));
}

#[test]
fn a_read_that_missed_part_of_the_item_shares_its_failure() {
    let unread = Snapshot::unread_item(LinkKind::Pr, &anyhow::anyhow!("HTTP 502"));
    assert_eq!(shared_outcome(&unread), ReadOutcome::Failed);
    let mut partial = serde_json::to_value(Snapshot::default()).unwrap();
    partial["errors"] = serde_json::json!({"checks": "HTTP 502"});
    let partial: Snapshot = serde_json::from_value(partial).unwrap();
    assert_eq!(shared_outcome(&partial), ReadOutcome::Failed);
}

#[test]
fn a_taken_read_began_no_later_than_it_arrived() {
    let read = Snapshot::default();
    // The reader's clock runs ahead of this machine's.
    let shared = latest(shared_outcome(&read), at(10), at(4));
    let (_, read_at) = taken_snapshot(shared).unwrap();
    assert_eq!(read_at, at(4));
}
