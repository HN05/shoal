use super::*;
use crate::queue::tests::stopped_agents;
use crate::stand_in::Fixture;
use shoal_core::test_support::stalls::guard;
use shoal_store::test_support::watches::poll_pending;

#[tokio::test]
async fn admission_and_removal_wake_only_their_wrappers() -> Result<()> {
    let fixture = Fixture::new().await;
    let a = fixture.workspace("first").await;
    let b = fixture.workspace("second").await;
    let stopped = stopped_agents(&fixture, &[&a, &b]).await;
    let agents = &fixture.agents;
    let first = agents.agent_queue().link_restore(&stopped[0].0);
    let second = agents.agent_queue().link_restore(&stopped[1].0);
    let mut one = std::pin::pin!(agents.await_restore_admission(&first));
    let mut two = std::pin::pin!(agents.await_restore_admission(&second));
    let admitted = poll_pending(one.as_mut());
    let removed = poll_pending(two.as_mut());

    assert!(
        agents
            .wake_waiting_restore(&*fixture.daemon, first.execution())
            .await?
    );
    assert_eq!(admitted.count(), 1);
    assert_eq!(removed.count(), 0);
    assert_eq!(guard("the first restore", one).await?, Grant::Queue);

    agents.remove_restore(second.execution()).await;
    assert_eq!(removed.count(), 1);
    let error = guard("the second restore", two).await.unwrap_err();
    assert!(error.to_string().contains("no longer"), "{error:#}");
    Ok(())
}
