use shoal_daemon_base::blockers::{Lookup, Lookups};

use super::*;
use crate::{
    queue::{
        blockers::records,
        store::record,
        tests::{setup_waits::*, stopped},
    },
    state::BlockerKind,
};

async fn reserved(fixture: &Fixture) -> (Workspace, QueueEntry) {
    let workspace = preparing(fixture).await;
    let launch = awaiting_preparation(fixture, &workspace, true).await;
    fixture
        .recorded
        .pool_claims
        .lock()
        .unwrap()
        .push(PoolClaim {
            space: workspace.id.clone(),
            repository: Some(workspace.repository_id().clone()),
            step: ClaimStep::Recorded,
            work: ClaimedWork::Start,
        });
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
    for _ in 0..3 {
        dispatch(&fixture).await;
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
    dispatch(&fixture).await;
    assert_eq!(listed(&fixture, &launch.id).await.state, QueueState::Queued);

    agents.consume_queue_entry(&restore.id, &other.id).await;
    stopped::restored(&fixture, "other-agent").await;
    dispatch(&fixture).await;
    dispatch(&fixture).await;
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
