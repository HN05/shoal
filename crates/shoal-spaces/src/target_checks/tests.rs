use super::*;
use crate::state::WorkspaceState;
fn workspace(state: WorkspaceState) -> Space {
    let path = std::path::Path::new("/work");
    let mut workspace = shoal_protocol::test_support::workspace("w1", "r1", "fix", path);
    workspace.repository.worktree.state = state;
    Space::from(workspace)
}

#[test]
fn setup_is_refused_where_work_other_than_the_callers_runs() {
    let setup = TargetCheck::SetupWorkspace;
    let idle = Facts {
        busy: Some(HashSet::new()),
        ..Facts::default()
    };
    let failed = workspace(WorkspaceState::Failed);
    assert!(matches!(idle.judge(setup, &failed), Verdict::Accepted));
    assert!(Facts::default().judge(setup, &failed).require().is_err());
    let busy = Facts {
        busy: Some([failed.id.clone()].into()),
        ..Facts::default()
    };
    assert!(matches!(busy.judge(setup, &failed), Verdict::Refused(..)));
    let preparing = workspace(WorkspaceState::Preparing);
    assert!(matches!(idle.judge(setup, &preparing), Verdict::Accepted));
    let removing = idle.judge(setup, &workspace(WorkspaceState::Removing));
    assert!(matches!(removing, Verdict::Refused(..)));
}

#[test]
fn attaching_leaves_out_a_space_without_an_agent_session() {
    let space = workspace(WorkspaceState::Ready);
    let attach = TargetCheck::SessionSpace;
    assert!(matches!(
        Facts::default().judge(attach, &space),
        Verdict::Lacking(None)
    ));
    let sessions = Facts {
        sessions: [space.id.clone()].into(),
        ..Facts::default()
    };
    assert!(matches!(sessions.judge(attach, &space), Verdict::Accepted));
}

#[test]
fn entering_leaves_out_a_space_whose_directory_is_missing() {
    let space = workspace(WorkspaceState::Ready);
    let enter = TargetCheck::DirectorySpace;
    assert!(matches!(
        Facts::default().judge(enter, &space),
        Verdict::Lacking(None)
    ));
    let directories = Facts {
        directories: [space.id.clone()].into(),
        ..Facts::default()
    };
    assert!(matches!(
        directories.judge(enter, &space),
        Verdict::Accepted
    ));
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]
    #[test]
    fn completion_defers_repeats_only_when_recorded_work_would_stay_the_same(
        cleanup:bool, previous:bool, blocked:bool, waiting:bool
    ) {
        use shoal_protocol::space_state::Claim;
        let mut space=workspace(WorkspaceState::Ready);
        shoal_protocol::test_support::finish(&mut space);
        let state=&mut space.space_state;
        state.work.done.as_mut().unwrap().cleanup=previous;
        state.work.blocked=blocked;
        if waiting {state.retention.push(Claim::WaitingThread);}
        let event=TargetCheck::Completion(CompletionEvent::Mark{cleanup});
        let deferred=matches!(event.judge(&space),Verdict::CheckEffects);
        proptest::prop_assert_eq!(deferred,previous==cleanup && !blocked && !waiting);
    }
}
