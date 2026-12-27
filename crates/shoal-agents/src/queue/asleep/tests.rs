use shoal_store::agent_queue::EntryState;
use shoal_store::test_support::seeds;

use super::*;
use crate::queue::store::seeds::{QueueEntry, queue_entry};
use crate::state::{AgentState, ExecutionState, QueueKind};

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
    let asleep = described((EndCause::OomKill, false), None, now, false);
    assert_eq!(asleep.reason(), "OOM-killed once");
    assert_eq!(
        asleep.oom_kills,
        Some(crate::model::OomBackoff {
            kills: 1,
            until: None
        })
    );
}

/// Record the space `id` asleep as [`asleep`] does, with the agent its
/// stopped execution saved for `cause` in `turn`, and no stop recorded, as
/// once the execution ended.
pub(crate) fn saved_asleep(
    db: &shoal_store::Write<'_>,
    id: &SpaceId,
    cause: EndCause,
    turn: AgentState,
) {
    use crate::execution::recovery::{Record, RecordExt as _, Stage};
    asleep(db, id);
    let execution = ExecutionId::from(format!("{id}-stopped"));
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    let record = Record {
        turn: Some(turn),
        ..Record::new(&agent, Some(&cause), Stage::Stopped, None)
    };
    let now = crate::time::UnixTime::now();
    let _ = crate::saved_agents::rows::save_agent(db, (id, &execution), record, None, now).unwrap();
}

#[test]
fn an_agent_asleep_between_turns_reads_its_stop_from_what_it_saved() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let cases = [
        ("idle", EndCause::IdleSleep, AgentState::Idle, true),
        ("mid-turn", EndCause::Shutdown, AgentState::Working, false),
        ("blocked", EndCause::Blocked, AgentState::Idle, false),
    ];
    for (name, cause, turn, between) in cases {
        let id = SpaceId::from(name);
        saved_asleep(&tx, &id, cause.clone(), turn);
        assert_eq!(between_turns(&tx.state(), &id), between, "{name}");
        let now = crate::time::UnixTime::now();
        let asleep = current(&tx.state(), &id, false, now).unwrap();
        assert_eq!(asleep.cause, cause, "{name}");
    }
    let unsaved = SpaceId::from("unsaved");
    asleep(&tx, &unsaved);
    assert!(!between_turns(&tx.state(), &unsaved));
}
