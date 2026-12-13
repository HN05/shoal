use shoal_store::agent_queue::EntryState;
use shoal_store::test_support::seeds;

use super::*;
use crate::queue::store::seeds::{QueueEntry, queue_entry};
use crate::state::{ExecutionState, QueueKind};

/// Record the space `id` with its agent asleep: a restore Shoal queued on
/// its own for its stopped execution.
fn asleep(db: &shoal_store::Write<'_>, id: &SpaceId) {
    let execution = format!("{id}-stopped");
    seeds::bare_space(db, id).unwrap();
    seeds::bare_execution(db, &execution, id, ExecutionState::Unknown).unwrap();
    let restore = QueueEntry {
        space: Some(id.clone()),
        execution: Some(execution.as_str().into()),
        automatic: true,
        ..QueueEntry::new(
            &format!("{id}-restore"),
            QueueKind::Restore,
            EntryState::Queued,
        )
    };
    queue_entry(db, &restore).unwrap();
}

#[test]
fn the_asleep_agents_of_the_spaces_among_covers_are_read() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = ["first", "second", "third"].map(SpaceId::from);
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    for space in &spaces {
        asleep(&tx, space);
    }
    let state = tx.state();
    let one = among(
        &state,
        &Among::new(&spaces[..1]),
        false,
        crate::time::UnixTime::now(),
    );
    let all = among(
        &state,
        &Among::new(&spaces),
        false,
        crate::time::UnixTime::now(),
    );
    assert_eq!(one.keys().collect::<Vec<_>>(), [&spaces[0]]);
    assert_eq!(all.len(), 3);
}

#[test]
fn a_first_kill_the_store_did_not_count_waits_for_no_backoff() {
    let now = crate::time::UnixTime::from_seconds(1_000_000);
    let mut entry = StoredEntry::new("worker".parse().unwrap(), "claude".into(), now);
    entry.cause = Some(EndCause::OomKill);
    let asleep = described(entry, None, None, now, false);
    assert_eq!(asleep.reason(), "OOM-killed once");
    assert_eq!(
        asleep.oom_kills,
        Some(crate::model::OomBackoff {
            kills: 1,
            until: None
        })
    );
}
