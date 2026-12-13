use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn tracking_settles_the_chat_but_changing_permissions_does_not() {
    let fixture = Fixture::new().await;
    let space = fixture.chat("tracked").await;
    let records = fixture.agents.records.clone();
    fixture
        .agents
        .store
        .write(move |tx| {
            let id = ExecutionId::from("tracked");
            let agent = TrackedAgent::named("claude");
            let started = record(tx, &*records, &id, &agent, Change::Tracking(space.clone()))?;
            assert_eq!(started, FollowUps::settle(&space));
            let updated = record(tx, &*records, &id, &agent, Change::Narrowing)?;
            assert_eq!(updated, FollowUps::default());
            Ok(())
        })
        .await
        .unwrap();
}
