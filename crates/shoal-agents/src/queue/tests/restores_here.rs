use shoal_core::test_support::stalls::guard;
use shoal_protocol::queue::restore_here::RestoreHere;
use shoal_protocol::sessions::{HostName, Origin};

use super::*;

const STOPPED_IN_BLOCK: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped","origin":{"host":"rex","place":"block:1"}}"#;

/// A restore the daemon would start, of an agent saved with its block.
async fn restore_of_block(fixture: &Fixture) -> (ExecutionId, QueueEntry) {
    let workspace = fixture.workspace("work").await;
    let execution = ExecutionId::from("agent");
    (fixture.agents)
        .seed_saved_json(
            &*fixture.daemon,
            &workspace.id,
            &execution,
            STOPPED_IN_BLOCK,
        )
        .await
        .unwrap();
    let env = BTreeMap::from([("HERDR_ENV".into(), "1".into())]);
    let entry = (fixture.agents)
        .queue_stopped_restore(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            &execution,
            env,
        )
        .await
        .unwrap();
    (execution, entry)
}

/// The block's request, once it holds its link.
async fn carry_in_block(
    fixture: &Fixture,
    execution: &ExecutionId,
) -> tokio::task::JoinHandle<Result<RestoreHere>> {
    let (agents, daemon, owned) = (
        fixture.agents.clone(),
        fixture.daemon.clone(),
        execution.clone(),
    );
    let block = Origin::created(HostName::Rex, "block:1".into());
    let carried = tokio::spawn(async move { agents.restore_here(&*daemon, &owned, &block).await });
    guard("the place link", async {
        while !fixture
            .agents
            .agent_queue()
            .place_links()
            .contains(execution)
        {
            tokio::task::yield_now().await;
        }
    })
    .await;
    carried
}

#[tokio::test]
async fn a_restored_block_carries_out_the_restore_the_daemon_would_start() {
    let fixture = Fixture::new().await;
    let (execution, entry) = restore_of_block(&fixture).await;
    let carried = carry_in_block(&fixture, &execution).await;
    dispatch(&fixture).await;
    let answer = guard("the carried restore", carried)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(&answer, RestoreHere::Admitted { entry: admitted, .. } if *admitted == entry.id),
        "{answer:?}"
    );
    assert!(!started(&entry.id));
}

#[tokio::test]
async fn a_start_that_restores_the_block_waits_for_it_to_link() {
    let fixture = Fixture::new().await;
    let (execution, entry) = restore_of_block(&fixture).await;
    dispatch(&fixture).await;
    assert!(started(&entry.id));
    fixture
        .agents
        .await_restored_place(&entry.id)
        .await
        .unwrap();
    dispatch(&fixture).await;
    assert_eq!(
        queue(&fixture).await,
        [("work".into(), QueueKind::Restore, QueueState::Queued)]
    );

    let carried = carry_in_block(&fixture, &execution).await;
    dispatch(&fixture).await;
    let answer = guard("the carried restore", carried)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(answer, RestoreHere::Admitted { .. }), "{answer:?}");
}
