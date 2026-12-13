use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn settlement_preserves_order_and_duplicates() {
    let f = Fixture::new().await;
    let a = SpaceId::generate();
    let b = SpaceId::generate();
    let calls = FollowUps::settle(&a)
        .and(FollowUps::settle(&b))
        .and(FollowUps::settle(&a));
    f.agents.follow_up(&*f.daemon, calls).await;
    assert_eq!(*f.recorded.settled.lock().unwrap(), [a.clone(), b, a]);
}

#[tokio::test]
async fn rollback_skips_settlement() {
    let f = Fixture::new().await;
    let workspace = f.workspace("rollback").await;
    let request = crate::queue::tests::launch_in(&workspace, false);
    let launch = crate::queue::store::Launch {
        id: shoal_ids::queue_entry_ids::QueueEntryId::generate(),
        repository: None,
        request: request.into(),
        state: shoal_store::agent_queue::EntryState::Queued,
        space: Some(workspace.id.clone()),
        scope: None,
        awaits: crate::queue::store::Awaits::FailedSetup,
    };
    let records = f.agents.records.clone();
    let removals = f.agents.removals.clone();
    let result: anyhow::Result<()> = f
        .agents
        .write_saved(&*f.daemon, move |tx| {
            let effects = crate::queue::store::insert_launch(tx, &*records, &*removals, &launch)?;
            assert_eq!(effects, FollowUps::settle(&workspace.id));
            anyhow::bail!("rollback")
        })
        .await;
    assert_eq!(result.unwrap_err().to_string(), "rollback");
    assert_eq!(*f.recorded.settled.lock().unwrap(), Vec::<SpaceId>::new());
}
