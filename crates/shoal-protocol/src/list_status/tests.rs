use super::*;
use crate::model::ReviewMark;

/// A ready workspace whose coordinator's agent does its work and reports
/// `coordinator`.
fn coordinated(coordinator: AgentState) -> Workspace {
    let mut workspace = Workspace::new_record(
        "repo".into(),
        "child".into(),
        "/child".into(),
        crate::model::Head::Branch("child".into()),
        WorkspaceState::Ready,
    );
    workspace.coordinator_state = Some(coordinator);
    workspace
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
    let status = |workspace: &Workspace| ListStatus::of_workspace(workspace, false);
    let mut workspace = coordinated(AgentState::Working);
    assert_eq!(status(&workspace), ListStatus::ParentWorking);
    workspace.review = vec![mark()];
    assert_eq!(status(&workspace), ListStatus::Ready);
    workspace.review.clear();
    workspace.running = true;
    assert_eq!(status(&workspace), ListStatus::ProcessRunning);
    assert_eq!(
        ListStatus::of_workspace(&workspace, true),
        ListStatus::Stopped
    );
    for idle in [AgentState::Idle, AgentState::Waiting] {
        assert_eq!(status(&coordinated(idle)), ListStatus::Inactive);
    }
}

#[test]
fn a_done_workspace_with_stopped_work_is_finished() {
    let mut workspace = coordinated(AgentState::Idle);
    assert_eq!(
        ListStatus::of_workspace(&workspace, true),
        ListStatus::Stopped
    );
    workspace.completion = Some(crate::test_support::completion());
    assert_eq!(
        ListStatus::of_workspace(&workspace, true),
        ListStatus::Finished
    );
}

#[test]
fn a_done_chat_that_is_stopped_is_finished() {
    let chat = |completion: serde_json::Value| -> Space {
        serde_json::from_value(serde_json::json!({
            "id": "c", "name": "talk", "agent": "claude",
            "started_at": 0, "completion": completion,
            "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
            "workdir": {"kind": "root_dir", "path": "/root"}, "kind": "chat",
        }))
        .expect("a chat record")
    };
    assert_eq!(
        ListStatus::of_chat(&chat(serde_json::Value::Null)),
        ListStatus::Stopped
    );
    let done = serde_json::json!({"head": "abc", "cleanup": true, "error": null});
    assert_eq!(ListStatus::of_chat(&chat(done)), ListStatus::Finished);
}

#[test]
fn only_an_idle_agent_shows_its_sleep() {
    let status = |state: AgentState, sleep: Option<Sleep>| {
        let mut workspace = coordinated(AgentState::Idle);
        workspace.agent_state = Some(crate::model::AgentStatus {
            state,
            since: crate::time::UnixTime::EPOCH,
            prompt_cache_expires_at: None,
        });
        workspace.sleep = sleep;
        ListStatus::of_workspace(&workspace, false)
    };
    assert_eq!(status(AgentState::Idle, None), ListStatus::Waiting);
    assert_eq!(
        status(AgentState::Idle, Some(Sleep::Turn)),
        ListStatus::Asleep
    );
    // A permanent sleep outlasts the turns the agent works.
    assert_eq!(
        status(AgentState::Working, Some(Sleep::Permanent)),
        ListStatus::Working
    );
}

#[test]
fn a_blocked_workspace_ranks_below_needs_input_and_above_stopped_work() {
    let mut workspace = coordinated(AgentState::Idle);
    workspace.progress = Some(crate::progress::Progress {
        status: None,
        steps: Vec::new(),
        current: None,
        blockers: vec![crate::progress::RecordedBlocker {
            kind: crate::state::BlockerKind::Issue,
            target: "https://forge.example/o/r/issues/1".into(),
            name: "https://forge.example/o/r/issues/1".into(),
            reason: "Needs it".into(),
            lookup_failed: None,
            recorded: None,
        }],
        updated_at: crate::time::UnixTime::EPOCH,
    });
    assert_eq!(
        ListStatus::of_workspace(&workspace, false),
        ListStatus::Blocked
    );
    // Shoal stops a blocked agent, which stays blocked.
    assert_eq!(
        ListStatus::of_workspace(&workspace, true),
        ListStatus::Blocked
    );
    workspace.agent_state = Some(crate::model::AgentStatus {
        state: AgentState::Waiting,
        since: crate::time::UnixTime::EPOCH,
        prompt_cache_expires_at: None,
    });
    assert_eq!(
        ListStatus::of_workspace(&workspace, false),
        ListStatus::NeedsInput
    );
}

#[test]
fn a_queued_agent_gives_its_status_to_a_workspace_where_nothing_runs() {
    let entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "entry", "kind": "restore", "repository_id": "repo", "name": "child",
        "agent": "claude", "state": "queued", "position": 2, "created_at": 0,
        "workspace_id": "child",
    }))
    .expect("a queue entry");
    let mut workspace = coordinated(AgentState::Idle);
    let status = |workspace: &Workspace, stopped| {
        ListStatus::of_listed_workspace(workspace, stopped, Some(&entry))
    };
    assert_eq!(status(&workspace, true), ListStatus::Queued);
    workspace.running = true;
    assert_eq!(status(&workspace, false), ListStatus::ProcessRunning);
    workspace.running = false;
    workspace.state = WorkspaceState::Removing;
    assert_eq!(status(&workspace, true), ListStatus::Removing);
}

#[test]
fn a_working_agent_outranks_its_ready_mark_in_every_space() {
    let status = |state| crate::model::AgentStatus {
        state,
        since: crate::time::UnixTime::EPOCH,
        prompt_cache_expires_at: None,
    };
    let mut workspace = coordinated(AgentState::Idle);
    workspace.review = vec![mark()];
    let mut chat: Space = serde_json::from_value(serde_json::json!({
        "id": "c", "name": "talk", "agent": "claude", "running": true, "started_at": 0,
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "root_dir", "path": "/root"}, "kind": "chat",
    }))
    .expect("a chat record");
    chat.review = vec![mark()];
    for (state, shown) in [
        (AgentState::Working, ListStatus::Working),
        (AgentState::Idle, ListStatus::Ready),
    ] {
        workspace.agent_state = Some(status(state));
        chat.agent_state = Some(status(state));
        assert_eq!(ListStatus::of_workspace(&workspace, false), shown);
        assert_eq!(ListStatus::of_chat(&chat), shown);
    }
}

#[test]
fn value_names_spell_the_labels() {
    for status in ListStatus::ALL {
        assert_eq!(status.as_str(), status.label().replace(' ', "-"));
    }
}
