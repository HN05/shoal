use super::*;
use crate::conversions::steps::Step;
use crate::merges::record::MergeState;
use crate::preparations::record::PreparationState;
use crate::time::UnixTime;
use crate::transfer::MovePhase;
use crate::unmerges::record::UnmergeState;

fn records() -> Vec<SpaceOperation> {
    let conversions = crate::conversions::pending::tests::samples().into_iter();
    let moves = crate::spaces::export::records::tests::samples().into_iter();
    let waiting = crate::spaces::export::records::tests::waiting().into_iter();
    let preparations = crate::preparations::tests::samples().into_iter();
    let unmerges = crate::unmerges::tests::samples().into_iter();
    let merges = crate::merges::tests::samples().into_iter();
    (conversions.map(SpaceOperation::Conversion))
        .chain(moves.map(|moved| SpaceOperation::Move(Box::new(moved))))
        .chain(waiting.map(|waits| SpaceOperation::Waiting(Box::new(waits))))
        .chain(preparations.map(|preparing| SpaceOperation::Preparation(Box::new(preparing))))
        .chain(unmerges.map(|unmerging| SpaceOperation::Unmerge(Box::new(unmerging))))
        .chain(merges.map(|merging| SpaceOperation::Merge(Box::new(merging))))
        .chain(
            ranked_preparations().map(|preparing| SpaceOperation::Preparation(Box::new(preparing))),
        )
        .chain([resuming(), changing_mode(), leaving_in_full()].map(SpaceOperation::Conversion))
        .chain(directory_changes().map(SpaceOperation::Conversion))
        .chain([SpaceOperation::Conversion(leaving_before_its_handoff())])
        .collect()
}

/// Shoal's own switch to a profile of the same harness, which resumes the
/// agent's session, and needed no migration.
fn resuming() -> crate::conversions::pending::Pending {
    let mut switch = crate::conversions::pending::tests::to_agent();
    switch.execution = "e10".into();
    switch.taking.agent = "claude-personal".into();
    switch.taking.note = None;
    switch.taking.continues = Some(crate::conversions::handoff::Continues::Resumes("s1".into()));
    crate::conversions::pending::Pending::Agent(switch)
}

/// A change of the space's mode, which the agent takes in a fork of its
/// session, and which needed no migration.
fn changing_mode() -> crate::conversions::pending::Pending {
    let mut switch = crate::conversions::pending::tests::to_agent();
    switch.execution = "e13".into();
    switch.taking.agent = "claude".into();
    switch.taking.mode = crate::config::modes::ModeName::DEFAULT;
    let left = crate::model::chat_mode();
    switch.taking.continues = Some(crate::conversions::handoff::Continues::Leaves(left));
    let denied = &["merge=deny".to_owned()];
    let from = crate::config::permissions::PermissionsConfig::assigned(denied).unwrap();
    switch.taking.narrowed_from = Some(from);
    crate::conversions::pending::Pending::Agent(switch)
}

/// A workspace that becomes a chat, whose agent keeps its model there and is
/// still to be told of an earlier change, which needed no migration.
fn leaving_in_full() -> crate::conversions::pending::Pending {
    let record = serde_json::json!({
        "chat": {"agent": "claude", "execution": "e14", "origin": null, "mode": "chat",
            "narrowing": {}},
        "leaving": {"agent": "claude", "session": "s1", "execution": "e14",
            "model": "opus", "effort": "high",
            "untold": {"brief": {"told": "Now a worker.", "note": "carry on"}, "forks": true,
                "mode": "worker"},
            "restart": {"prompt": "Check disk usage"}},
    });
    serde_json::from_value(record).unwrap()
}

/// A workspace that becomes a chat before the tool that took it over started,
/// which needed no migration.
fn leaving_before_its_handoff() -> crate::conversions::pending::Pending {
    let record = serde_json::json!({
        "chat": {"agent": "codex", "execution": "e15", "origin": null, "mode": "chat",
            "narrowing": {}},
        "leaving": {"agent": "codex", "execution": "e15",
            "untold": {"brief": {"told": "Codex takes over."}, "forks": false,
                "mode": "worker"},
            "restart": {"fresh": true}},
    });
    serde_json::from_value(record).unwrap()
}

/// Moves of a space into a worktree, and back to its checkout releasing the
/// worktree it leaves, which came without a migration.
fn directory_changes() -> impl Iterator<Item = crate::conversions::pending::Pending> {
    let changes = [
        serde_json::json!({"execution": "e11", "worktree": "w12", "mode": "review", "held": true}),
        serde_json::json!({"execution": "e12", "releasing": "work", "restart": {"execution": "e12"}}),
    ];
    changes
        .into_iter()
        .map(|change| serde_json::from_value(change).unwrap())
}

/// Preparations of ranked launches with each of the agent settings a start
/// may give, which needed no migration.
fn ranked_preparations() -> impl Iterator<Item = crate::preparations::record::PreparationRecord> {
    let settings = shoal_protocol::test_support::agent_tiers::settings();
    settings.into_iter().map(|settings| {
        let steps = serde_json::json!({"setup": true, "post_setup": true, "agent": {"agent": "claude",
            "prompt": null, "agent_settings": settings, "ranked": true}});
        serde_json::from_value(serde_json::json!({"steps": steps})).unwrap()
    })
}

pub(super) fn operations() -> Vec<SpaceOperationRecord> {
    let mut operations: Vec<SpaceOperationRecord> = (records().into_iter().enumerate())
        .map(|(index, record)| {
            let (kind, state) = match &record {
                SpaceOperation::Conversion(pending) => {
                    (pending.kind(), Step::first(pending).to_string())
                }
                SpaceOperation::Move(_) => {
                    (SpaceOperationKind::Move, MovePhase::Packing.to_string())
                }
                SpaceOperation::Waiting(_) => {
                    (SpaceOperationKind::Move, MovePhase::Waiting.to_string())
                }
                SpaceOperation::Preparation(_) => (
                    SpaceOperationKind::Preparation,
                    PreparationState::Starting.to_string(),
                ),
                SpaceOperation::Merge(_) => {
                    (SpaceOperationKind::Merge, MergeState::Merging.to_string())
                }
                SpaceOperation::Unmerge(_) => (
                    SpaceOperationKind::Unmerge,
                    UnmergeState::Moving.to_string(),
                ),
            };
            let space = SpaceId::from(format!("space-{index}"));
            let id = i64::try_from(index).unwrap() + 1;
            StoredOperation::new(id, space, kind, state, record, UnixTime::from_seconds(1))
        })
        .collect();
    let last = operations.pop().unwrap();
    operations.push(last.claimed_by(7));
    operations
}

shoal_store::stored_record! {
    /// No code reads this column since the operations moved into records: core
    /// keeps the table, which the spaces' migration reads, until the floor
    /// passes that migration.
    OperationColumn(SpaceOperation) in space_operations.record;
    samples = records();
}
