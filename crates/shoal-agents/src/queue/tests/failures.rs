use shoal_daemon_base::callers::Caller;
use shoal_protocol::protocol::RetryStart;

use super::*;

/// Restoring a failed launch queues it again as it was, under a new entry,
/// and the queue then starts it.
#[tokio::test]
async fn a_restored_failed_launch_queues_again_as_it_was() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("work").await;
    let launch = QueuedLaunch {
        prompt: Some("Fix the login".into()),
        mode: Some("plan".into()),
        ..claude()
    };
    let request = queued_in(&workspace, launch);
    let entry = fixture.agents.queue_add(daemon, request).await;
    let entry = entry.unwrap().entry.unwrap();
    (fixture.agents.fail_queue_entry(daemon, &entry.id, "gone"))
        .await
        .unwrap();

    let retried = (fixture.agents)
        .retry_failed_launch(daemon, &entry.id, RetryStart::Queued)
        .await
        .unwrap();

    assert_ne!(retried.id, entry.id);
    assert_eq!(retried.mode, Some("plan".into()));
    dispatch(&fixture).await;
    let start = fixture.agents.queued_plan(&retried.id).await.unwrap().start;
    assert_eq!(start.launch.prompt.as_deref(), Some("Fix the login"));
    assert_eq!(start.launch.mode, Some("plan".into()));
}

/// A permission change a restore makes reaches a failed launch: the entry
/// the queue lists and the plan its agent starts under once restored.
#[tokio::test]
async fn a_failed_launch_takes_a_permission_change() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("work").await;
    let request = launch_in(&workspace, false);
    let entry = fixture.agents.queue_add(daemon, request).await;
    let entry = entry.unwrap().entry.unwrap();
    (fixture.agents.fail_queue_entry(daemon, &entry.id, "gone"))
        .await
        .unwrap();
    let change = PermissionChange::assigned("merge=direct").unwrap();
    let launches = [SpaceSelector::id(entry.space().unwrap())];
    let targets = PermissionTargets {
        agents: &[],
        launches: &launches,
    };

    (fixture
        .agents
        .change_stopped_permissions(daemon, targets, &change, Caller::root()))
    .await
    .unwrap();

    let failed = fixture
        .agents
        .queue_entries(daemon)
        .await
        .unwrap()
        .remove(0);
    assert_eq!(failed.narrowing, change.set);
    let retried = (fixture.agents)
        .retry_failed_launch(daemon, &entry.id, RetryStart::Queued)
        .await
        .unwrap();
    assert_eq!(retried.narrowing, change.set);
    dispatch(&fixture).await;
    let start = fixture.agents.queued_plan(&retried.id).await.unwrap().start;
    assert_eq!(start.launch.narrowing, change.set);
}

/// A failed launch restored now starts in the same request, past a full
/// machine, so no admission pass takes it between its requeue and start.
#[tokio::test]
async fn a_failed_launch_restored_now_starts_at_once() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let daemon = &*fixture.daemon;
    let entry = add(&fixture, "work").await.entry.unwrap();
    assert_eq!(entry.state, QueueState::Starting);
    let failure = "the place did not open";
    (fixture.agents.fail_queue_entry(daemon, &entry.id, failure))
        .await
        .unwrap();
    add(&fixture, "busy").await;

    let retried = (fixture.agents)
        .retry_failed_launch(daemon, &entry.id, RetryStart::Now)
        .await
        .unwrap();

    assert_eq!(retried.state, QueueState::Starting);
}

/// The worker of a failed start that reports its failure after the launch
/// was restored ends nothing: the restored launch starts under a new entry,
/// which the queue's spec shows the late report ending otherwise.
#[tokio::test]
async fn a_late_failure_of_a_failed_start_leaves_its_restore_starting() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let daemon = &*fixture.daemon;
    let entry = add(&fixture, "work").await.entry.unwrap();
    (fixture
        .agents
        .fail_queue_entry(daemon, &entry.id, "expired"))
    .await
    .unwrap();
    let retried = (fixture.agents)
        .retry_failed_launch(daemon, &entry.id, RetryStart::Now)
        .await
        .unwrap();

    let late = "its launch never ran in the place Shoal opened for it";
    (fixture.agents.fail_queue_entry(daemon, &entry.id, late))
        .await
        .unwrap();

    assert!(
        fixture
            .agents
            .queue_entry_starting(&retried.id)
            .await
            .unwrap()
    );
}

/// An agent that registers while admission is held back returns its
/// launch to its place under a new entry, so the refused worker's failure
/// leaves the next start alone.
#[tokio::test]
async fn a_launch_refused_while_admission_is_held_waits_in_its_place_under_a_new_entry() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let daemon = &*fixture.daemon;
    let entry = add(&fixture, "work").await.entry.unwrap();
    add(&fixture, "later").await;
    fixture
        .agents
        .agent_queue
        .pause(Some(crate::time::UnixTime::now()));

    fixture
        .agents
        .reserve_queue_entry(&entry.id)
        .await
        .unwrap_err();

    let waiting = queue(&fixture).await;
    assert_eq!(
        waiting
            .iter()
            .map(|(name, ..)| name.as_str())
            .collect::<Vec<_>>(),
        ["work", "later"]
    );
    assert!(!fixture.agents.queue_entry_present(&entry.id).await.unwrap());
    fixture.agents.agent_queue.pause(None);
    dispatch(&fixture).await;
    let renewed = live(&fixture).await.remove(0);
    assert_eq!(renewed.state, QueueState::Starting);
    let late = "the agent queue starts this agent later";
    (fixture.agents.fail_queue_entry(daemon, &entry.id, late))
        .await
        .unwrap();
    assert!(
        fixture
            .agents
            .queue_entry_starting(&renewed.id)
            .await
            .unwrap()
    );
}

/// A launch that waits once its machine admits no heavy agent fails with the
/// reason, which its coordinator hears, while the one already starting goes
/// on.
#[tokio::test]
async fn a_launch_fails_once_its_machine_admits_no_heavy_agent() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let first = add(&fixture, "first").await.entry.unwrap();
    let second = add(&fixture, "second").await.entry.unwrap();
    assert_eq!(second.state, QueueState::Queued);

    limit_globally(&fixture, 0);
    dispatch(&fixture).await;

    let entries = fixture.agents.queue_entries(&*fixture.daemon).await;
    let states: Vec<_> = (entries.unwrap().into_iter())
        .map(|entry| (entry.id, entry.state, entry.error.is_some()))
        .collect();
    assert_eq!(
        states,
        [
            (first.id, QueueState::Starting, false),
            (second.id, QueueState::Failed, true),
        ]
    );
    let failures = told(&fixture, AlertKind::StartFailed);
    assert!(
        (failures.iter()).any(|message| message.starts_with("second did not start")
            && message.contains("max_heavy_agents")),
        "{failures:?}"
    );
}
