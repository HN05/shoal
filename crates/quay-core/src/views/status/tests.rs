use shoal_protocol::space_state::{PendingStart, SpaceSnapshot, SpaceState, StartKind};
use shoal_protocol::state::{AgentState, QueueState, WorkspaceState};
use shoal_protocol::subscriptions::records::Record;
use shoal_protocol::test_support::states;

use super::{Status, status};
use crate::fixtures::{approval, model_with, opened_by_user, post, space, thread, workspace};

/// A ready workspace whose agent's start is `state` in the queue.
fn queued(state: QueueState) -> SpaceSnapshot {
    let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
    snapshot.agent.queued = Some(PendingStart {
        kind: StartKind::Launch,
        state,
    });
    snapshot
}

fn status_with(snapshot: Option<SpaceSnapshot>, others: Vec<Record>) -> Status {
    let mut record = workspace("w1", 1, "fix", 0);
    if let Some(snapshot) = snapshot {
        record.space.space_state = SpaceState::of(&snapshot);
    }
    let mut records = vec![space(record.clone())];
    records.extend(others);
    status(&record, &model_with(records).replica)
}

#[test]
fn what_needs_the_user_outranks_what_the_agent_does() {
    let asking = Record::Thread(Box::new(thread(
        "w1",
        1,
        1,
        true,
        vec![post(1, "space", "A?", 0)],
    )));
    let deciding = Record::Approval(Box::new(approval("w1", 1, 2)));
    let working = Some(states::running(Some(AgentState::Working)));
    assert_eq!(
        status_with(working.clone(), vec![asking.clone(), deciding]),
        Status::PendingApproval
    );
    assert_eq!(status_with(working, vec![asking]), Status::AwaitingInput);
    assert_eq!(
        status_with(Some(states::running(Some(AgentState::Waiting))), Vec::new()),
        Status::AwaitingInput
    );
}

#[test]
fn a_thread_waits_for_the_user_only_on_the_users_turn() {
    let thread_record = |thread| Record::Thread(Box::new(thread));
    let answered = thread(
        "w1",
        1,
        1,
        true,
        vec![post(1, "space", "A?", 0), post(2, "user", "B", 1)],
    );
    assert_eq!(
        status_with(None, vec![thread_record(answered)]),
        Status::Idle
    );
    let asked = opened_by_user(
        "w1",
        1,
        1,
        &[("opener", "Tidy it"), ("holder", "Done; keep the logs?")],
    );
    assert_eq!(
        status_with(None, vec![thread_record(asked)]),
        Status::AwaitingInput
    );
    let sent = opened_by_user("w1", 1, 1, &[("opener", "Tidy it")]);
    assert_eq!(status_with(None, vec![thread_record(sent)]), Status::Idle);
}

#[test]
fn the_agents_activity_gives_the_status_otherwise() {
    let cases = [
        (queued(QueueState::Failed), Status::Failed),
        (
            SpaceSnapshot::workspace(WorkspaceState::Failed),
            Status::Failed,
        ),
        (states::running(Some(AgentState::Working)), Status::Working),
        (queued(QueueState::Starting), Status::Working),
        (queued(QueueState::Queued), Status::Queued),
        (states::stopped(), Status::Stopped),
        (states::running(Some(AgentState::Idle)), Status::Idle),
        (states::running(None), Status::Idle),
    ];
    for (snapshot, expected) in cases {
        let shown = format!("{:?}", SpaceState::of(&snapshot).agent);
        assert_eq!(status_with(Some(snapshot), Vec::new()), expected, "{shown}");
    }
}

#[test]
fn finished_work_shows_as_done() {
    let mut record = workspace("w1", 1, "fix", 0);
    let done = states::done(SpaceSnapshot::workspace(WorkspaceState::Ready));
    record.space.space_state = SpaceState::of(&done);
    let model = model_with(vec![space(record.clone())]);
    assert_eq!(status(&record, &model.replica), Status::Done);
}

#[test]
fn a_request_the_gate_handles_waits_for_no_one_yet() {
    for (gate, expected) in [
        (serde_json::json!({"state": "deciding"}), Status::Idle),
        (serde_json::json!({"state": "allowed"}), Status::Idle),
        (
            serde_json::json!({"state": "escalated", "reason": "unsure", "rule": "pushes"}),
            Status::PendingApproval,
        ),
    ] {
        let mut request = serde_json::to_value(approval("w1", 1, 2)).unwrap();
        request["gate"] = gate.clone();
        let request = serde_json::from_value(request).unwrap();
        assert_eq!(
            status_with(None, vec![Record::Approval(Box::new(request))]),
            expected,
            "{gate}"
        );
    }
}
