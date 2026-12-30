use super::*;
use crate::model::{PreparationWait, ReviewMark};
use crate::space_state::{AgentRecords, PendingStart, SpaceSnapshot, SpaceState, StartKind};
use crate::state::{ExecutionState, WorkspaceState};
use crate::transfer::MovePhase;

fn space(snapshot: &SpaceSnapshot) -> Space {
    let path = std::path::Path::new("/child");
    let mut space = crate::test_support::space(&crate::test_support::workspace(
        "child", "repo", "child", path,
    ));
    space.space_state = SpaceState::of(snapshot);
    space
}

fn ready() -> SpaceSnapshot {
    SpaceSnapshot::workspace(WorkspaceState::Ready)
}

fn running(turn: Option<AgentState>) -> SpaceSnapshot {
    let mut snapshot = ready();
    snapshot.agent.executions = vec![ExecutionState::Running];
    snapshot.agent.turn = turn;
    snapshot
}

fn coordinated() -> SpaceSnapshot {
    let mut snapshot = ready();
    snapshot.claims.above = vec![AgentRecords {
        executions: vec![ExecutionState::Running],
        ..AgentRecords::default()
    }];
    snapshot
}

fn mark() -> ReviewMark {
    ReviewMark {
        kind: None,
        url: None,
        created_at: crate::time::UnixTime::EPOCH,
        warnings: Vec::new(),
    }
}

#[test]
fn a_working_coordinator_replaces_only_inactive() {
    let mut workspace = space(&coordinated());
    workspace.coordinator_state = Some(AgentState::Working);
    assert_eq!(ListStatus::of(&workspace), ListStatus::ParentWorking);
    workspace.review = vec![mark()];
    assert_eq!(ListStatus::of(&workspace), ListStatus::Ready);
    workspace.review.clear();
    let mut commands = coordinated();
    commands.claims.running_commands = true;
    workspace.space_state = SpaceState::of(&commands);
    assert_eq!(ListStatus::of(&workspace), ListStatus::ProcessRunning);
    for idle in [AgentState::Idle, AgentState::Waiting] {
        let mut workspace = space(&coordinated());
        workspace.coordinator_state = Some(idle);
        assert_eq!(ListStatus::of(&workspace), ListStatus::Inactive);
    }
}

#[test]
fn a_stopped_agent_shows_its_work_done_or_blocked() {
    let mut stopped = ready();
    stopped.agent.last_session = true;
    assert_eq!(ListStatus::of(&space(&stopped)), ListStatus::Stopped);
    let mut blocked = stopped.clone();
    blocked.blocked = true;
    assert_eq!(ListStatus::of(&space(&blocked)), ListStatus::Blocked);
    blocked.completion = Some(crate::test_support::completion());
    assert_eq!(ListStatus::of(&space(&blocked)), ListStatus::Finished);
}

#[test]
fn only_an_idle_agent_shows_its_sleep() {
    let status = |state: AgentState, sleep: Option<Sleep>| {
        let mut workspace = space(&running(Some(state)));
        workspace.sleep = sleep;
        ListStatus::of(&workspace)
    };
    assert_eq!(status(AgentState::Idle, None), ListStatus::Waiting);
    assert_eq!(
        status(AgentState::Idle, Some(Sleep::Turn)),
        ListStatus::Asleep
    );
    assert_eq!(
        status(AgentState::Working, Some(Sleep::Permanent)),
        ListStatus::Working
    );
}

#[test]
fn a_blocked_space_ranks_below_needs_input() {
    let mut blocked = running(Some(AgentState::Idle));
    blocked.blocked = true;
    assert_eq!(ListStatus::of(&space(&blocked)), ListStatus::Blocked);
    blocked.agent.turn = Some(AgentState::Waiting);
    assert_eq!(ListStatus::of(&space(&blocked)), ListStatus::NeedsInput);
}

#[test]
fn an_agent_without_a_turn_runs_as_a_process() {
    for stage in [ExecutionState::Running, ExecutionState::Unknown] {
        let mut snapshot = ready();
        snapshot.agent.executions = vec![stage];
        assert_eq!(
            ListStatus::of(&space(&snapshot)),
            ListStatus::ProcessRunning
        );
    }
}

#[test]
fn a_pending_start_shows_where_it_is() {
    for (state, shown) in [
        (QueueState::Queued, ListStatus::Queued),
        (QueueState::Starting, ListStatus::Starting),
        (QueueState::Failed, ListStatus::Failed),
    ] {
        let mut snapshot = ready();
        snapshot.agent.queued = Some(PendingStart {
            kind: StartKind::Launch,
            state,
        });
        assert_eq!(ListStatus::of(&space(&snapshot)), shown);
    }
}

#[test]
fn a_move_shows_over_the_worktree() {
    let mut snapshot = running(Some(AgentState::Working));
    snapshot.moving = Some(MovePhase::Packing);
    assert_eq!(ListStatus::of(&space(&snapshot)), ListStatus::Moving);
}

#[test]
fn a_queued_agent_gives_its_status_to_a_space_where_nothing_runs() {
    let entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "entry", "kind": "restore", "repository_id": "repo", "name": "child",
        "agent": "claude", "state": "queued", "position": 2, "created_at": 0,
        "space_id": "child",
    }))
    .expect("a queue entry");
    let status = |snapshot: &SpaceSnapshot| ListStatus::of_listed(&space(snapshot), Some(&entry));
    assert_eq!(status(&ready()), ListStatus::Queued);
    assert_eq!(status(&running(None)), ListStatus::ProcessRunning);
    let mut commands = ready();
    commands.claims.running_commands = true;
    assert_eq!(status(&commands), ListStatus::ProcessRunning);
    assert_eq!(
        status(&SpaceSnapshot::workspace(WorkspaceState::Removing)),
        ListStatus::Removing
    );
}

#[test]
fn an_asleep_agent_s_restore_stays_out_of_its_queued_agents() {
    let entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "entry", "kind": "restore", "repository_id": "repo", "name": "child",
        "agent": "claude", "state": "queued", "position": 2, "created_at": 0,
        "space_id": "child",
    }))
    .expect("a queue entry");
    let queued = [entry];
    let mut asleep = ready();
    asleep.agent.asleep = Some(crate::model::Asleep::new(
        crate::agent_ends::EndCause::IdleSleep,
        true,
    ));
    assert!(queued_in(&space(&asleep), &queued).is_empty());
    assert_eq!(queued_in(&space(&ready()), &queued).len(), 1);
    // A restore that waits for an update gives no status, whatever the
    // space's own state says yet.
    let mut waiting = queued;
    waiting[0].wait = Some(crate::model::EntryWait::WaitsForUpdate);
    assert!(queued_in(&space(&ready()), &waiting).is_empty());
}

#[test]
fn a_working_agent_outranks_its_ready_mark_in_every_space() {
    for (state, shown) in [
        (AgentState::Working, ListStatus::Working),
        (AgentState::Idle, ListStatus::Ready),
    ] {
        let mut workspace = space(&running(Some(state)));
        workspace.review = vec![mark()];
        let mut chat = crate::test_support::chat("c", None, "chat", "/root".as_ref());
        let mut snapshot = SpaceSnapshot::chat();
        snapshot.agent.executions = vec![ExecutionState::Running];
        snapshot.agent.turn = Some(state);
        chat.space_state = SpaceState::of(&snapshot);
        chat.review = vec![mark()];
        assert_eq!(ListStatus::of(&workspace), shown);
        assert_eq!(ListStatus::of(&chat), shown);
    }
}

#[test]
fn value_names_spell_the_labels() {
    for status in ListStatus::ALL {
        assert_eq!(status.as_str(), status.label().replace(' ', "-"));
    }
}

#[test]
fn a_preparation_waiting_for_blockers_shows_blocked() {
    let preparing = |waits: Option<PreparationWait>| {
        let path = std::path::Path::new("/child");
        let mut workspace = crate::test_support::workspace("child", "repo", "child", path);
        workspace.preparation_waits = waits;
        workspace.space_state =
            SpaceState::of(&SpaceSnapshot::workspace(WorkspaceState::Preparing));
        ListStatus::of(&workspace)
    };
    let blockers = PreparationWait::Blockers {
        blocked_by: vec!["api".into()],
    };
    assert_eq!(preparing(Some(blockers)), ListStatus::PreparationBlocked);
    assert_eq!(
        preparing(Some(PreparationWait::Disk)),
        ListStatus::Preparing
    );
    assert_eq!(preparing(None), ListStatus::Preparing);
}

#[test]
fn a_task_space_shows_its_queued_entry_until_its_build_runs() {
    let path = std::path::Path::new("/checkout");
    let mut task = crate::test_support::chat("seed", Some("repo"), "chat", path);
    task.instead.task = Some(crate::model::SpaceTask::SeedBuild);
    let queued: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "entry", "kind": "seed_build", "repository_id": "repo", "name": "seed",
        "agent": "", "state": "queued", "created_at": 0, "space_id": "seed",
    }))
    .expect("a queue entry");
    let running = RunningBuild {
        kind: crate::state::QueueKind::SeedBuild,
        repository_id: "repo".into(),
        space_id: "seed".into(),
        name: "seed".parse().unwrap(),
        runs: None,
        has_process: true,
        reservation: crate::model::Reservation {
            holds: crate::byte_counts::ByteCount(0),
            reserves: crate::byte_counts::ByteCount(0),
            predicted_from: None,
        },
        elsewhere: false,
        repository: None,
    };
    let (queued, running) = (
        std::slice::from_ref(&queued),
        std::slice::from_ref(&running),
    );
    let status = |space: &Space, running: &[RunningBuild]| {
        ListStatus::of_queued_or_running(space, queued, running)
    };
    assert_eq!(status(&task, &[]), ListStatus::Queued);
    assert_eq!(status(&task, running), ListStatus::ProcessRunning);
    task.instead.task = None;
    assert_eq!(status(&task, running), ListStatus::Queued);
}

#[test]
fn a_space_a_move_carries_takes_no_children() {
    assert!(ListStatus::Ready.takes_children());
    assert!(!ListStatus::Moving.takes_children());
}

#[test]
fn a_preparation_waiting_for_blockers_takes_no_children() {
    assert!(ListStatus::Blocked.takes_children());
    assert!(!ListStatus::PreparationBlocked.takes_children());
}
