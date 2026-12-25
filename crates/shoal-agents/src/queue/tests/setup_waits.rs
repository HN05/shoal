use super::*;

/// The request of a start of an agent told to fix the login in `workspace`.
fn opening(workspace: &Workspace) -> QueueRequest {
    let launch = QueuedLaunch {
        prompt: Some("Fix the login".into()),
        ..claude()
    };
    queued_in(workspace, launch)
}

/// A start of the plan `opening` gives a new `child` workspace, admitted
/// to the only slot, which took its entry and then failed its setup.
async fn failed_start(fixture: &Fixture) -> (Workspace, QueueEntry) {
    limit_globally(fixture, 1);
    let daemon = &*fixture.daemon;
    let child = fixture.workspace("child").await;
    let starting = fixture.agents.queue_add(daemon, opening(&child)).await;
    let starting = starting.unwrap().entry.unwrap();
    assert_eq!(starting.state, QueueState::Starting);
    (fixture.agents)
        .queue_attach(daemon, &starting.id, &SpaceSelector::id(&child.id))
        .await
        .unwrap();
    let failed = WorkspaceState::Failed;
    (fixture.set_state(&child.id, failed, Some("setup failed"))).await;
    (child, starting)
}

async fn plan(fixture: &Fixture, entry: &QueueEntry) -> QueuedStart {
    let id = entry.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            crate::queue::store::seeds::entry(&db.state(), id.as_str(), |entry| {
                crate::queue::store::queued_start(entry.queued)
            })?
        })
        .await
        .unwrap()
}

/// Queue the agent of the new `workspace`, starting `now` or not, to
/// wait for its preparation.
pub(super) async fn awaiting_preparation(
    fixture: &Fixture,
    workspace: &Workspace,
    now: bool,
) -> QueueEntry {
    let launch = QueuedLaunch {
        now,
        ..QueuedLaunch::new("claude".parse().unwrap())
    };
    let space = fixture.space(&workspace.id);
    (fixture.agents)
        .queue_start_agent(
            &*fixture.daemon,
            (&space, true),
            launch,
            (None, Default::default()),
        )
        .await
        .unwrap()
        .entry
        .unwrap()
}

/// A new workspace `child` whose preparation has yet to set it up.
pub(super) async fn preparing(fixture: &Fixture) -> Workspace {
    let workspace = fixture.workspace("child").await;
    let preparing = WorkspaceState::Preparing;
    fixture.set_state(&workspace.id, preparing, None).await;
    workspace
}

/// Let the launches waiting for the setup of `workspace` go.
pub(super) async fn release(fixture: &Fixture, workspace: &Workspace) {
    (fixture
        .agents
        .release_setup_waits(&*fixture.daemon, &workspace.id))
    .await
    .unwrap();
}

/// The entry `id` as the queue lists it.
pub(super) async fn listed(fixture: &Fixture, id: &QueueEntryId) -> QueueEntry {
    let entries = live(fixture).await;
    entries.into_iter().find(|queued| queued.id == *id).unwrap()
}

#[tokio::test]
async fn a_start_whose_setup_failed_waits_for_a_retried_setup_without_its_slot() {
    let fixture = Fixture::new().await;
    let (child, starting) = failed_start(&fixture).await;
    // The CLI that started it still holds the old entry.
    fixture.agents.hold_queue_entry(&starting.id).await.unwrap();
    dispatch(&fixture).await;

    let entries = fixture
        .agents
        .queue_entries(&*fixture.daemon)
        .await
        .unwrap();
    let [waiting] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    assert_ne!(waiting.id, starting.id);
    assert_eq!(waiting.state, QueueState::Queued);
    assert_eq!(waiting.space_id.as_ref(), Some(&child.id));
    assert_eq!(waiting.blockers, ["its setup"]);
    let plan = plan(&fixture, waiting).await;
    assert_eq!(plan.launch.prompt.as_deref(), Some("Fix the login"));
    assert!(admitted(&add(&fixture, "other").await));
}

#[tokio::test]
async fn a_start_now_waits_for_its_preparation_then_starts_past_the_limits() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    add(&fixture, "first").await;
    let workspace = preparing(&fixture).await;
    let entry = awaiting_preparation(&fixture, &workspace, true).await;
    assert_eq!(entry.state, QueueState::Queued);
    assert_eq!(entry.blockers, vec!["its setup".to_owned()]);
    assert!(fixture.agents.asked_at_once(&workspace.id));
    release(&fixture, &workspace).await;
    assert_eq!(
        listed(&fixture, &entry.id).await.state,
        QueueState::Starting
    );
}

/// A pass that runs once its setup blocker goes, before its start at once
/// takes it, leaves a start now to that start, even on a machine that
/// admits no heavy agent.
#[tokio::test]
async fn a_released_start_now_is_left_to_its_start_on_a_machine_without_heavy_agents() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 0);
    let workspace = preparing(&fixture).await;
    let entry = awaiting_preparation(&fixture, &workspace, true).await;
    (fixture.agents.store)
        .write(|db| {
            let state = db.state();
            for blocker in crate::queue::blockers::records::all(&state) {
                crate::queue::blockers::records::forget(db, blocker.kind, &blocker.target);
            }
            Ok(())
        })
        .await
        .unwrap();

    dispatch(&fixture).await;
    assert_eq!(listed(&fixture, &entry.id).await.state, QueueState::Queued);
    release(&fixture, &workspace).await;

    assert_eq!(
        listed(&fixture, &entry.id).await.state,
        QueueState::Starting
    );
}

#[tokio::test]
async fn a_queued_start_waits_for_its_preparation_then_for_the_limits() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    add(&fixture, "first").await;
    let workspace = preparing(&fixture).await;
    let entry = awaiting_preparation(&fixture, &workspace, false).await;
    assert!(!fixture.agents.asked_at_once(&workspace.id));
    release(&fixture, &workspace).await;
    let waiting = listed(&fixture, &entry.id).await;
    assert_eq!(waiting.state, QueueState::Queued);
    assert!(waiting.blockers.is_empty(), "{waiting:?}");
}

#[tokio::test]
async fn a_new_workspace_ready_at_once_holds_its_agent_until_its_preparation_lets_it() {
    let fixture = Fixture::new().await;
    // Created ready, as a copy with nothing to set up is.
    let workspace = fixture.workspace("child").await;
    assert_eq!(workspace.state, WorkspaceState::Ready);
    let entry = awaiting_preparation(&fixture, &workspace, false).await;
    assert_eq!(entry.state, QueueState::Queued);
    assert_eq!(entry.blockers, vec!["its setup".to_owned()]);
}

#[tokio::test]
async fn a_held_start_now_is_left_to_its_holder_when_its_setup_releases_it() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    add(&fixture, "first").await;
    let workspace = preparing(&fixture).await;
    let entry = awaiting_preparation(&fixture, &workspace, true).await;
    fixture.agents.agent_queue().hold(&entry.id);
    release(&fixture, &workspace).await;
    assert_eq!(listed(&fixture, &entry.id).await.state, QueueState::Queued);
}

#[tokio::test]
async fn a_paused_machine_lets_an_at_once_start_lapse_rather_than_hold_its_slot() {
    let fixture = Fixture::new().await;
    let child = preparing(&fixture).await;
    let entry = awaiting_preparation(&fixture, &child, true).await;
    fixture
        .agents
        .agent_queue
        .pause(Some(shoal_protocol::time::UnixTime::now()));
    release(&fixture, &child).await;
    let id = entry.id.clone();
    let state = fixture.agents.store.state();
    let record = crate::queue::store::record::get(&state, &id);
    let at_once = record.is_some_and(|record| record.entry().starts_at_once);
    assert!(!at_once, "the pause let its at-once admission lapse");
    assert_eq!(listed(&fixture, &entry.id).await.state, QueueState::Queued);
}

#[tokio::test]
async fn a_blocker_added_during_setup_returns_an_immediate_start_to_normal_admission() {
    use shoal_protocol::progress::{Progress, RecordedBlocker};
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    add(&fixture, "first").await;
    let workspace = preparing(&fixture).await;
    let api = fixture.workspace("api").await;
    let entry = awaiting_preparation(&fixture, &workspace, true).await;
    fixture.update_space(&workspace.id, |space| {
        space.progress = Some(Progress {
            status: None,
            steps: Vec::new(),
            current: None,
            blockers: vec![RecordedBlocker {
                kind: shoal_protocol::state::BlockerKind::Space,
                name: "API".into(),
                target: api.id.to_string(),
                reason: "Wait for the API".into(),
                lookup_failed: None,
            }],
            updated_at: shoal_protocol::time::UnixTime::EPOCH,
        });
    });
    dispatch(&fixture).await;
    let state = fixture.agents.store.state();
    let stored = crate::queue::store::record::get(&state, &entry.id).unwrap();
    assert!(!stored.entry().starts_at_once, "{entry:?}");
    release(&fixture, &workspace).await;
    let waiting = listed(&fixture, &entry.id).await;
    assert_eq!(waiting.state, QueueState::Queued);
    assert_eq!(waiting.blockers, [api.id.to_string()]);
    fixture.update_space(&workspace.id, |space| space.progress = None);
    dispatch(&fixture).await;
    assert_eq!(listed(&fixture, &entry.id).await.state, QueueState::Queued);
    limit_globally(&fixture, 2);
    dispatch(&fixture).await;
    assert_eq!(
        listed(&fixture, &entry.id).await.state,
        QueueState::Starting
    );
}
