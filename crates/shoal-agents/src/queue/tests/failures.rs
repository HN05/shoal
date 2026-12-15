use shoal_daemon_base::callers::Caller;
use shoal_protocol::priority::Priority;
use shoal_protocol::protocol::RetryStart;

use super::*;
use crate::queue::state::AgentQueue;

#[tokio::test]
async fn disk_protection_requeues_workspace_and_chat_launches_with_status_guidance() -> Result<()> {
    for chat in [false, true] {
        let fixture = Fixture::new().await;
        limit_globally(&fixture, 1);
        let space = if chat {
            fixture.stopped_chat("work", "chat", None).await
        } else {
            fixture.workspace("work").await.id
        };
        let request = QueueRequest {
            name: "work".into(),
            start: QueuedStart {
                launch: claude(),
                pr: None,
            },
            env: BTreeMap::new(),
            space: SpaceSelector::id(&space),
            blockers: Vec::new(),
        };
        let admission = fixture.agents.queue_add(&*fixture.daemon, request).await?;
        let entry = admission
            .entry
            .ok_or_else(|| anyhow::anyhow!("no launch"))?;
        assert_eq!(entry.state, QueueState::Starting);
        fixture.agents.agent_queue.stop_for_disk_space();

        let error = fixture
            .agents
            .reserve_queue_entry(&entry.id)
            .await
            .unwrap_err();
        let message = error.to_string();
        for expected in [
            "disk protection",
            "remains queued",
            "shoal status",
            "on this machine",
            "outside a space",
        ] {
            assert!(message.contains(expected), "{message}");
        }
        let waiting = live(&fixture).await;
        let renewed = waiting
            .first()
            .ok_or_else(|| anyhow::anyhow!("launch lost: {waiting:?}"))?;
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        assert_eq!(renewed.state, QueueState::Queued);
        assert_ne!(renewed.id, entry.id);
        assert_eq!(renewed.space_id, entry.space_id);
        assert!(!fixture.agents.queue_entry_present(&entry.id).await?);

        fixture.agents.agent_queue.end_disk_emergency();
        dispatch(&fixture).await;
        let claim = fixture.agents.reserve_queue_entry(&renewed.id).await?;
        drop(claim);
    }
    Ok(())
}

#[tokio::test]
async fn shutdown_sleep_away_and_pause_still_requeue_launches() -> Result<()> {
    let holds: [fn(&AgentQueue, bool); 4] = [
        AgentQueue::set_suspended,
        AgentQueue::sleep,
        AgentQueue::away,
        |queue, held| queue.pause(held.then(crate::time::UnixTime::now)),
    ];
    for hold in holds {
        let fixture = Fixture::new().await;
        limit_globally(&fixture, 1);
        let admission = add(&fixture, "work").await;
        let entry = admission
            .entry
            .ok_or_else(|| anyhow::anyhow!("no launch"))?;
        hold(&fixture.agents.agent_queue, true);
        fixture.agents.agent_queue.stop_for_disk_space();
        fixture.agents.agent_queue.end_disk_emergency();

        let error = fixture
            .agents
            .reserve_queue_entry(&entry.id)
            .await
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("shutting down or sleeping"), "{message}");
        assert!(message.contains("away or paused"), "{message}");
        let waiting = live(&fixture).await;
        let renewed = waiting
            .first()
            .ok_or_else(|| anyhow::anyhow!("launch lost: {waiting:?}"))?;
        assert_eq!(renewed.state, QueueState::Queued);

        hold(&fixture.agents.agent_queue, false);
        dispatch(&fixture).await;
        let claim = fixture.agents.reserve_queue_entry(&renewed.id).await?;
        drop(claim);
    }
    Ok(())
}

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

/// The launch a space's removal record kept waits, once its resume queues
/// it, at its priority for the PRs and CI runs it waited for.
#[tokio::test]
async fn a_kept_launch_resumes_at_its_priority_waiting_for_its_blockers() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("work").await;
    let pr = "https://forge.example/team/repo/pulls/4";
    let run = "https://forge.example/team/repo/actions/runs/6";
    let kept = crate::model::KeptLaunch {
        blockers: [pr, run]
            .map(|url| crate::model::LaunchBlocker::Item(url.parse().unwrap()))
            .into(),
        priority: Some(Priority::URGENT),
        ..crate::model::KeptLaunch::waiting(QueuedStart {
            launch: claude(),
            pr: None,
        })
    };
    (fixture.agents.keep_carried_launch(&workspace.id, kept))
        .await
        .unwrap();
    let failed = fixture.agents.failed_launch_of(&workspace.id).await;
    let failed = failed
        .unwrap()
        .expect("the kept launch waits for its resume");

    let retried = (fixture.agents)
        .retry_failed_launch(daemon, &failed.id, RetryStart::Queued)
        .await
        .unwrap();

    assert_eq!(retried.state, QueueState::Queued);
    let blockers: HashSet<&str> = retried.blockers.iter().map(String::as_str).collect();
    assert_eq!(blockers, HashSet::from([pr, run]));
    let rank = retried.rank.expect("a waiting entry is ranked");
    assert_eq!(rank.priority, Priority::URGENT);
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

/// The state and hold of the queue entry `id`, none once it left.
async fn entry_now(fixture: &Fixture, id: &QueueEntryId) -> Option<(QueueState, Option<HeldBy>)> {
    let entries = (fixture.agents.queue_entries(&*fixture.daemon)).await;
    (entries.unwrap().into_iter())
        .find(|entry| entry.id == *id)
        .map(|entry| (entry.state, entry.held_by().cloned()))
}

/// Queue a restore of the chat `name`'s agent and fail its start because
/// the hub is out of reach, which this machine then stays out of.
async fn restore_out_of_reach(fixture: &Fixture, name: &str) -> QueueEntry {
    let chat = fixture.chat(name).await;
    let entry = queue_saved_restore(fixture, &chat, "chat").await;
    dispatch(fixture).await;
    assert!(started(&entry.id));
    (fixture.recorded.hub_out_of_reach).store(true, std::sync::atomic::Ordering::SeqCst);
    let unreachable = Some(&shoal_protocol::protocol::ErrorCode::MachineUnreachable);
    (fixture.agents)
        .end_failed_start(
            &*fixture.daemon,
            &entry.id,
            "not connected to the hub",
            unreachable,
        )
        .await
        .unwrap();
    entry
}

/// A restore whose start failed because the hub was out of reach waits in
/// the queue until the machine reaches it, then starts again.
#[tokio::test]
async fn a_restore_that_found_the_hub_out_of_reach_starts_once_it_is_reached() {
    let fixture = Fixture::new().await;
    let entry = restore_out_of_reach(&fixture, "below-elsewhere").await;
    dispatch(&fixture).await;
    let held = (QueueState::Queued, Some(HeldBy::Hub));
    assert_eq!(entry_now(&fixture, &entry.id).await, Some(held));

    (fixture.recorded.hub_out_of_reach).store(false, std::sync::atomic::Ordering::SeqCst);
    dispatch(&fixture).await;
    let starting = entry_now(&fixture, &entry.id).await;
    assert_eq!(starting.map(|(state, _)| state), Some(QueueState::Starting));
}

/// The agent of a restore that waits for the hub has stopped, so it holds
/// no slot that a launch elsewhere could take.
#[tokio::test]
async fn a_restore_waiting_for_the_hub_leaves_its_slot_to_a_launch() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    restore_out_of_reach(&fixture, "below-elsewhere").await;

    let launch = add(&fixture, "local").await.entry.unwrap();
    dispatch(&fixture).await;
    let starting = entry_now(&fixture, &launch.id).await;
    assert_eq!(starting.map(|(state, _)| state), Some(QueueState::Starting));
}

/// A restore whose start failed for any other reason leaves the queue.
#[tokio::test]
async fn a_restore_that_failed_otherwise_leaves_the_queue() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let chat = fixture.chat("refused").await;
    let entry = queue_saved_restore(&fixture, &chat, "chat").await;
    dispatch(&fixture).await;
    let failed = Some(&shoal_protocol::protocol::ErrorCode::OperationFailed);
    (fixture.agents)
        .end_failed_start(daemon, &entry.id, "refused", failed)
        .await
        .unwrap();
    assert_eq!(entry_now(&fixture, &entry.id).await, None);
}
