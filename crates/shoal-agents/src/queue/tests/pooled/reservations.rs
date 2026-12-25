use shoal_daemon_base::blockers::{Lookup, Lookups};
use shoal_protocol::time::UnixTime;

use super::*;
use crate::capacity::STAGGER;
use crate::{
    queue::{
        blockers::records,
        store::record,
        tests::{setup_waits::*, stopped},
    },
    state::BlockerKind,
};

async fn reserved(fixture: &Fixture) -> (Workspace, QueueEntry) {
    granted(fixture, false).await
}

/// A launch in a new workspace that the hub granted this machine, for its bid
/// or because the user `asked`.
async fn granted(fixture: &Fixture, asked: bool) -> (Workspace, QueueEntry) {
    let workspace = preparing(fixture).await;
    let claim = (fixture.recorded.pool_claims.lock().unwrap()).len();
    (fixture.recorded.pool_claims.lock().unwrap()).push(PoolClaim {
        space: workspace.id.clone(),
        repository: Some(workspace.repository_id().clone()),
        step: ClaimStep::Claimed,
        work: ClaimedWork::Start,
        asked_at_once: asked,
    });
    let launch = awaiting_preparation(fixture, &workspace, true).await;
    fixture.recorded.pool_claims.lock().unwrap()[claim].step = ClaimStep::Recorded;
    (workspace, launch)
}

async fn block(fixture: &Fixture, id: QueueEntryId) {
    fixture
        .agents
        .store
        .write(move |tx| {
            records::add(tx, &id, BlockerKind::Issue, ISSUE);
            Ok(())
        })
        .await
        .unwrap();
}

fn starts(id: &QueueEntryId) -> usize {
    STARTED
        .lock()
        .unwrap()
        .iter()
        .filter(|(started, _)| started == id)
        .count()
}

async fn admit_at(fixture: &Fixture, now: UnixTime) {
    let _gate = fixture.agents.claim_admission().await.unwrap();
    fixture
        .agents
        .admit_with_clock(&*fixture.daemon, None, || now)
        .await
        .unwrap();
}

async fn blocked_launch(reload: bool) {
    let fixture = Fixture::with_config(
        "[machine]\nmax_heavy_agents = 1\n[machine.overload.disk]\nenabled = false",
    )
    .await;
    let before = fixture.agents.queue_room(&*fixture.daemon).await.unwrap();
    let (workspace, launch) = reserved(&fixture).await;
    let reserved = fixture.agents.queue_room(&*fixture.daemon).await.unwrap();
    assert_eq!(reserved.heavy_free, 0, "{reserved:?}");
    block(&fixture, launch.id.clone()).await;
    let fixture = if reload {
        let fixture = fixture.restart().await;
        fixture.agents.release_blocked_reservations().await.unwrap();
        fixture
    } else {
        fixture
    };
    let agents = &fixture.agents;
    let room = agents.queue_room(&*fixture.daemon).await.unwrap();
    assert_eq!(room.heavy_free, 1, "{room:?}");
    assert_eq!(room.memory_free, before.memory_free);
    let (other, restore) = stopped::queued_restore(&fixture).await;
    let now = UnixTime::now();
    for elapsed in [STAGGER + Duration::from_secs(1), STAGGER * 2, STAGGER * 3] {
        admit_at(&fixture, now + elapsed).await;
    }
    assert_eq!(starts(&restore.id), 1);
    assert_eq!(starts(&launch.id), 0);
    let waiting = listed(&fixture, &launch.id).await;
    assert_eq!(waiting.state, QueueState::Queued);
    assert!(
        waiting.blockers.iter().any(|name| name.contains(ISSUE)),
        "{waiting:?}"
    );
    assert_eq!(bids(&fixture), [workspace.id.to_string()]);
    let state = agents.store.state();
    let entry = record::get(&state, &launch.id).unwrap().entry();
    assert!(!entry.starts_at_once, "{waiting:?}");

    let cleared = Lookups::from([(
        (BlockerKind::Issue, ISSUE.into()),
        Lookup::Cleared("closed".into()),
    )]);
    agents
        .forget_cleared_launch_blockers(&cleared)
        .await
        .unwrap();
    release(&fixture, &workspace).await;
    admit_at(&fixture, now + STAGGER * 4).await;
    assert_eq!(listed(&fixture, &launch.id).await.state, QueueState::Queued);

    agents.consume_queue_entry(&restore.id, &other.id).await;
    stopped::restored(&fixture, "other-agent").await;
    admit_at(&fixture, now + STAGGER * 5).await;
    admit_at(&fixture, now + STAGGER * 6).await;
    assert_eq!(starts(&launch.id), 1);
    assert_eq!(
        listed(&fixture, &launch.id).await.state,
        QueueState::Starting
    );
}

#[tokio::test]
async fn a_blocked_grant_yields_to_a_restore_and_waits_for_its_slot() {
    blocked_launch(false).await;
}

#[tokio::test]
async fn restarting_releases_a_saved_grant_with_an_open_dependency() {
    blocked_launch(true).await;
}

#[tokio::test]
async fn a_grant_keeps_its_slot_and_waits_out_a_restore_started_during_setup() {
    let fixture = Fixture::with_config(
        "[machine]\nmax_heavy_agents = 2\n[machine.overload.disk]\nenabled = false",
    )
    .await;
    fixture.agents.host().lag_behind_starts();
    let (workspace, launch) = reserved(&fixture).await;
    let (_, restore) = stopped::queued_restore(&fixture).await;
    let started = UnixTime::now() + Duration::from_secs(3600);
    admit_at(&fixture, started).await;
    assert_eq!(starts(&restore.id), 1);
    release(&fixture, &workspace).await;
    admit_at(&fixture, started + STAGGER - Duration::from_secs(1)).await;
    assert_eq!(starts(&launch.id), 0);
    assert_eq!(occupied(&fixture).await.len(), 2);
    admit_at(&fixture, started + STAGGER).await;
    assert_eq!(starts(&launch.id), 1);
}

#[tokio::test]
async fn a_grant_the_user_asked_for_starts_right_after_a_restore_started_during_setup() {
    let fixture = Fixture::with_config(
        "[machine]\nmax_heavy_agents = 2\n[machine.overload.disk]\nenabled = false",
    )
    .await;
    fixture.agents.host().lag_behind_starts();
    let (workspace, launch) = granted(&fixture, true).await;
    let (_, restore) = stopped::queued_restore(&fixture).await;
    admit_at(&fixture, UnixTime::now() + Duration::from_secs(3600)).await;
    assert_eq!(starts(&restore.id), 1);
    release(&fixture, &workspace).await;
    assert_eq!(starts(&launch.id), 1);
}

#[tokio::test]
async fn a_claimed_heavy_chat_waits_out_a_restore_started_while_recording() {
    let fixture = Fixture::with_config(
        "[machine]\nmax_heavy_agents = 2\n[machine.overload.disk]\nenabled = false\n\
         [modes.solo]\nworktree = false\nrepository = false\n",
    )
    .await;
    fixture.agents.host().lag_behind_starts();
    let chat = fixture.stopped_chat("solo", "solo", None).await;
    fixture
        .recorded
        .pool_claims
        .lock()
        .unwrap()
        .push(PoolClaim {
            space: chat.clone(),
            repository: None,
            step: ClaimStep::Claimed,
            work: ClaimedWork::Start,
            asked_at_once: false,
        });
    let (_, restore) = stopped::queued_restore(&fixture).await;
    let started = UnixTime::now() + Duration::from_secs(3600);
    admit_at(&fixture, started).await;
    assert_eq!(starts(&restore.id), 1);

    let launch = QueuedLaunch {
        mode: Some("solo".into()),
        now: true,
        ..claude()
    };
    let entry = fixture
        .agents
        .queue_start_agent(
            &*fixture.daemon,
            (&fixture.space(&chat), false),
            launch,
            (None, Default::default()),
        )
        .await
        .unwrap()
        .entry
        .unwrap();
    assert_eq!(entry.state, QueueState::Queued);
    fixture.recorded.pool_claims.lock().unwrap()[0].step = ClaimStep::Recorded;
    admit_at(&fixture, started + STAGGER - Duration::from_secs(1)).await;
    assert_eq!(starts(&entry.id), 0);
    assert_eq!(occupied(&fixture).await.len(), 2);
    admit_at(&fixture, started + STAGGER).await;
    assert_eq!(starts(&entry.id), 1);
}

#[tokio::test]
async fn a_start_the_pool_placed_here_was_asked_for_at_once_only_if_the_user_had_it_granted() {
    for asked in [false, true] {
        let fixture = Fixture::new().await;
        let (workspace, launch) = granted(&fixture, asked).await;
        let state = fixture.agents.store.state();
        let entry = record::get(&state, &launch.id).unwrap().entry();
        assert!(entry.starts_at_once, "{launch:?}");
        assert_eq!(fixture.agents.asked_at_once(&workspace.id), asked);
    }
}

#[tokio::test]
async fn a_start_of_a_launch_the_pool_placed_here_ends_its_seed_wait_and_starts_it() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let (workspace, launch) = reserved(&fixture).await;
    run_setup(&fixture, &workspace);
    let awaiting_seed = &fixture.recorded.awaiting_seed;
    awaiting_seed.lock().unwrap().insert(workspace.id.clone());

    (fixture.agents)
        .queue_start(&*fixture.daemon, launch.id.as_str(), false)
        .await
        .unwrap();

    assert_eq!(listed(&fixture, &launch.id).await.blockers, ["its setup"]);
    limit_globally(&fixture, 0);
    release(&fixture, &workspace).await;
    assert_eq!(
        listed(&fixture, &launch.id).await.state,
        QueueState::Starting
    );
}
