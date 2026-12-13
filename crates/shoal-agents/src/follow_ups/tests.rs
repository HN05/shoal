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
    let result: anyhow::Result<()> = f
        .agents
        .write_saved(&*f.daemon, |_| {
            let _pending = FollowUps::settle(&SpaceId::generate());
            anyhow::bail!("rollback")
        })
        .await;
    assert_eq!(result.unwrap_err().to_string(), "rollback");
    assert_eq!(*f.recorded.settled.lock().unwrap(), Vec::<SpaceId>::new());
}
