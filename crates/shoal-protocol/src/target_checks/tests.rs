use super::*;
use crate::space_state::SpaceState;

fn workspace(state: WorkspaceState) -> Space {
    let path = std::path::Path::new("/work");
    let mut workspace = crate::test_support::workspace("w1", "r1", "fix", path);
    workspace.repository.worktree.state = state;
    workspace.space_state = SpaceState::of(&crate::space_state::SpaceSnapshot::workspace(state));
    Space::from(workspace)
}

fn chat() -> Space {
    serde_json::from_value(serde_json::json!({
        "id": "c1",
        "number": 2,
        "name": "notes",
        "repository_id": null,
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "root_dir", "path": "/root"},
        "started_at": 0,
    }))
    .unwrap()
}

/// Some only when the verdict refused rather than left the space out.
fn refused(verdict: Verdict) -> Option<Reason> {
    match verdict {
        Verdict::Refused(_, error) => Reason::of(&error),
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn a_chat_lacks_the_worktree_a_workspace_request_acts_on() {
    let verdict = TargetCheck::ReadyWorkspace.judge(&chat());
    let Verdict::Lacking(Some(refusal)) = verdict else {
        panic!("a chat is not left out with a refusal: {verdict:?}");
    };
    assert_eq!(Reason::of(&refusal), Some(Reason::NotFound));
}

#[test]
fn only_a_request_that_reads_a_space_takes_a_task_space() {
    let mut task = chat();
    task.instead.task = Some(crate::model::SpaceTask::SeedBuild);
    let verdict = TargetCheck::Space.judge(&task);
    let Verdict::Lacking(Some(refusal)) = verdict else {
        panic!("a task space is not left out with a refusal: {verdict:?}");
    };
    let refusal = refusal.to_string();
    assert!(refusal.contains("seed build"), "{refusal}");
    let verdict = TargetCheck::AnySpace.judge(&task);
    assert!(matches!(verdict, Verdict::Accepted), "{verdict:?}");
    // A chat, which has no task, passes either.
    let verdict = TargetCheck::Space.judge(&chat());
    assert!(matches!(verdict, Verdict::Accepted), "{verdict:?}");
}

#[test]
fn only_a_runners_start_a_stop_and_a_removal_reach_a_running_job() {
    let reaching = [
        TargetCheck::JobSpace,
        TargetCheck::Lifecycle(LifecycleEvent::Remove),
        TargetCheck::Agent(AgentEvent::Stop),
    ];
    for check in reaching {
        assert!(TargetCheck::reaches_running_job(Some(check)), "{check:?}");
    }
    let others = [
        TargetCheck::AnySpace,
        TargetCheck::Space,
        TargetCheck::AwaitedReadySpace,
        TargetCheck::Lifecycle(LifecycleEvent::Restore),
        TargetCheck::Agent(AgentEvent::Restart),
    ];
    for check in others {
        assert!(!TargetCheck::reaches_running_job(Some(check)), "{check:?}");
    }
    assert!(!TargetCheck::reaches_running_job(None));
}

#[test]
fn a_ready_request_refuses_a_workspace_in_another_state_as_not_ready() {
    let ready = TargetCheck::ReadyWorkspace;
    assert!(matches!(
        ready.judge(&workspace(WorkspaceState::Ready)),
        Verdict::Accepted
    ));
    let preparing = ready.judge(&workspace(WorkspaceState::Preparing));
    assert_eq!(refused(preparing), Some(Reason::NotReady));
    let failed = ready.judge(&workspace(WorkspaceState::Failed));
    assert_eq!(refused(failed), Some(Reason::NotReady));
}

#[test]
fn a_settled_request_takes_a_failed_workspace_but_not_a_stopping_one() {
    let settled = TargetCheck::SettledWorkspace;
    assert!(matches!(
        settled.judge(&workspace(WorkspaceState::Failed)),
        Verdict::Accepted
    ));
    let stopping = settled.judge(&workspace(WorkspaceState::Stopping));
    assert_eq!(refused(stopping), Some(Reason::NotReady));
}

#[test]
fn a_checkpoint_takes_a_stopping_workspace_but_not_a_preparing_one() {
    let checkpointed = TargetCheck::CheckpointedWorkspace;
    assert!(matches!(
        checkpointed.judge(&workspace(WorkspaceState::Stopping)),
        Verdict::Accepted
    ));
    let preparing = checkpointed.judge(&workspace(WorkspaceState::Preparing));
    assert!(matches!(preparing, Verdict::Refused(..)));
}

#[test]
fn a_chat_takes_link_changes_while_a_removing_workspace_refuses_them() {
    assert!(matches!(
        TargetCheck::LinkingSpace.judge(&chat()),
        Verdict::Accepted
    ));
    let removing = workspace(WorkspaceState::Removing);
    assert!(matches!(
        TargetCheck::LinkingSpace.judge(&removing),
        Verdict::Refused(..)
    ));
    assert!(matches!(
        TargetCheck::LinkingSpace.judge(&workspace(WorkspaceState::Preparing)),
        Verdict::Accepted
    ));
}

#[test]
fn a_stop_leaves_a_stopped_space_to_its_handler() {
    let stopped = workspace(WorkspaceState::Ready);
    let verdict = TargetCheck::RunningSpace.judge(&stopped);
    assert!(matches!(verdict, Verdict::Lacking(None)));
    assert!(verdict.require().is_ok());
    let mut running = stopped.clone();
    running.space_state = SpaceState::of(&crate::test_support::states::running(None));
    assert!(matches!(
        TargetCheck::RunningSpace.judge(&running),
        Verdict::Accepted
    ));
    // A stop cancels the restore an asleep agent's wrapper waits for.
    let mut snapshot = crate::test_support::states::stopped();
    snapshot.agent.asleep = Some(crate::model::Asleep::new(
        crate::agent_ends::EndCause::IdleSleep,
        true,
    ));
    let mut asleep = stopped;
    asleep.space_state = SpaceState::of(&snapshot);
    assert!(matches!(
        TargetCheck::RunningSpace.judge(&asleep),
        Verdict::Accepted
    ));
}

#[test]
fn withdrawing_completion_takes_a_done_space_that_is_ready_or_a_chat() {
    let check = TargetCheck::Completion(CompletionEvent::Undo);
    assert!(matches!(
        check.judge(&workspace(WorkspaceState::Ready)),
        Verdict::Lacking(None)
    ));
    let mut done = workspace(WorkspaceState::Failed);
    crate::test_support::finish(&mut done);
    assert_eq!(refused(check.judge(&done)), Some(Reason::NotReady));
    let mut chat = chat();
    crate::test_support::finish(&mut chat);
    assert!(matches!(check.judge(&chat), Verdict::Accepted));
}

#[test]
fn a_failed_workspace_is_refused_with_the_setup_that_retries_it() {
    let mut failed = workspace(WorkspaceState::Failed);
    failed.number = 7.into();
    let Verdict::Refused(StateReason::NotReady(WorkspaceState::Failed), refusal) =
        TargetCheck::ReadyWorkspace.judge(&failed)
    else {
        panic!("a failed workspace is not refused");
    };
    let message = format!("{refusal:#}");
    assert!(message.contains("shoal setup s7"), "{message}");
}

#[test]
fn a_request_that_waits_takes_a_workspace_an_operation_passes_through() {
    let awaited = TargetCheck::AwaitedReadySpace;
    assert!(matches!(
        awaited.judge(&workspace(WorkspaceState::Stopping)),
        Verdict::Wait(WorkspaceState::Stopping)
    ));
    let preparing = awaited.judge(&workspace(WorkspaceState::Preparing));
    assert_eq!(refused(preparing), Some(Reason::NotReady));
    assert!(matches!(awaited.judge(&chat()), Verdict::Accepted));
}

#[test]
fn stopping_processes_takes_a_failed_workspace_or_a_chat_but_not_a_stopping_one() {
    let stop = TargetCheck::SettledSpace;
    let failed = workspace(WorkspaceState::Failed);
    assert!(matches!(stop.judge(&failed), Verdict::Accepted));
    assert!(matches!(stop.judge(&chat()), Verdict::Accepted));
    let stopping = workspace(WorkspaceState::Stopping);
    assert_eq!(refused(stop.judge(&stopping)), Some(Reason::NotReady));
}

#[test]
fn an_idle_report_is_required_for_between_turn_stops() {
    use crate::state::AgentState;
    let mut space = chat();
    for turn in [None, Some(AgentState::Working), Some(AgentState::Idle)] {
        space.space_state = SpaceState::of(&crate::test_support::states::running(turn));
        for event in [AgentEvent::IdleSleep, AgentEvent::ProtectBetweenTurns] {
            let verdict = TargetCheck::Agent(event).judge(&space);
            assert_eq!(
                matches!(verdict, Verdict::Accepted),
                turn == Some(AgentState::Idle),
                "{event:?} {turn:?}"
            );
        }
    }
}

#[test]
fn a_chat_without_a_repository_cannot_become_a_workspace() {
    let verdict = TargetCheck::Convert(Conversion::Workspace).judge(&chat());
    let Verdict::Refused(StateReason::NoRepository, error) = verdict else {
        panic!("{verdict:?}");
    };
    assert!(error.to_string().contains("repository"), "{error}");
}

#[test]
fn a_missing_observation_cannot_authorize_a_request() {
    for check in [TargetCheck::SessionSpace, TargetCheck::DirectorySpace] {
        let verdict = check.judge(&chat());
        assert!(matches!(verdict, Verdict::Needs(_)), "{verdict:?}");
        assert!(verdict.require().is_err());
    }
}

#[test]
fn force_allows_absorption_of_unfinished_work() {
    let space = workspace(WorkspaceState::Ready);
    let absorb = |force| TargetCheck::Lifecycle(LifecycleEvent::Absorb { force }).judge(&space);
    assert!(matches!(
        absorb(false),
        Verdict::Refused(StateReason::Unfinished, _)
    ));
    assert!(matches!(absorb(true), Verdict::Accepted));
}
