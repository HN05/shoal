use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn verified_chat_completion_passes_approvals_and_releases_leases_before_disconnect() {
    let f = Fixture::new().await;
    let space = f.chat("attended").await;
    let id = ExecutionId::from("attended");
    let completed = f
        .agents
        .record_execution_completion(&id, ExecutionKind::Command, Some(0), None)
        .await
        .unwrap();
    let released = Released {
        above: SpaceId::root(),
        requests: Vec::new(),
    };
    assert_eq!(
        completed,
        Completed {
            before_disconnect: FollowUps::call(Call::PassOn(released))
                .and(FollowUps::settle(&space))
                .and(FollowUps::call(Call::ReleaseEnded(space))),
            wakes: FollowUps::wake(Wake::Agents),
            after_disconnect: FollowUps::call(Call::WakeRunner(id)),
        }
    );
    assert!(f.recorded.completion_calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_chat_s_setup_of_a_worktree_leaves_its_agent_s_approvals() {
    let f = Fixture::new().await;
    let space = f.chat("attended").await;
    let running = crate::state::ExecutionState::Running;
    (f.agents.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_execution(tx, "setup", &space, running)
        })
        .await
        .unwrap();

    let completed = (f.agents)
        .record_execution_completion(&"setup".into(), ExecutionKind::Setup, Some(0), None)
        .await
        .unwrap();

    assert_eq!(completed.before_disconnect, FollowUps::default());
}

#[tokio::test]
async fn unverified_chat_exit_keeps_approvals_and_leases() {
    let f = Fixture::new().await;
    f.chat("lost").await;
    let id = ExecutionId::from("lost");
    let completed = f
        .agents
        .record_execution_completion(&id, ExecutionKind::Command, None, Some("unknown".into()))
        .await
        .unwrap();
    assert_eq!(
        completed,
        Completed {
            before_disconnect: FollowUps::default(),
            wakes: FollowUps::wake(Wake::Agents).and(FollowUps::wake(Wake::ExecutionUnknown)),
            after_disconnect: FollowUps::call(Call::WakeRunner(id)),
        }
    );
}

#[tokio::test]
async fn lease_failure_still_disconnects_and_wakes_the_runner() {
    let f = Fixture::new().await;
    f.chat("ending").await;
    f.recorded
        .fail_release
        .store(true, std::sync::atomic::Ordering::Relaxed);
    f.agents
        .end_test_execution(&*f.daemon, "ending".into())
        .await;
    assert_eq!(
        *f.recorded.completion_calls.lock().unwrap(),
        [
            ("pass on", true),
            ("settle", true),
            ("release", true),
            ("wake", false)
        ]
    );
}

#[tokio::test]
async fn deletion_ends_the_viewer_before_reporting_usage() {
    let f = Fixture::new().await;
    let space = f.chat("gone").await;
    let records = f.agents.records.clone();
    let failures = f.agents.restarts.failures.clone();
    let effects = f
        .agents
        .store
        .write(move |tx| delete_execution(tx, (&*records, &failures), &"gone".into(), &[]))
        .await
        .unwrap();
    assert_eq!(
        effects,
        FollowUps::wake(Wake::Agents)
            .and(FollowUps::settle(&space))
            .and(FollowUps::call(Call::EndViewer("gone".into())))
            .and(FollowUps::call(Call::RecordExit(space)))
    );
}
