use crate::stand_in::Fixture;

#[tokio::test]
async fn suspending_waits_for_an_admission_pass_in_progress() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let admitting = agents.claim_admission().await.unwrap();

    let suspending = agents.suspend_queue(true);
    tokio::pin!(suspending);
    tokio::select! {
        () = &mut suspending => panic!("suspended during an admission pass"),
        () = agents.claims.refused.notified() => {}
    }
    assert!(!agents.agent_queue.suspended());
    admitting.release().await.unwrap();
    suspending.await;

    assert!(agents.agent_queue.suspended());
}
