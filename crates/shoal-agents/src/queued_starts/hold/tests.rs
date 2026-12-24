use super::*;
use crate::queue::tests::{add, limit_globally};
use crate::stand_in::Fixture;
use shoal_core::test_support::stalls::guard;
use shoal_store::test_support::watches::poll_pending;
use tokio::{io::duplex, sync::RwLock};

#[tokio::test]
async fn removal_ends_only_the_matching_hold_and_disconnect_releases_the_other() -> Result<()> {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let agents = &fixture.agents;
    let a = add(&fixture, "first").await.entry.unwrap().id;
    let b = add(&fixture, "second").await.entry.unwrap().id;
    let (left, _client) = duplex(1024);
    let (right, client) = duplex(1024);
    let startup = Arc::new(RwLock::new(()));
    let mut one = std::pin::pin!(hold(
        left,
        1,
        agents.clone(),
        a.clone(),
        startup.clone().read_owned().await
    ));
    let mut two = std::pin::pin!(hold(
        right,
        2,
        agents.clone(),
        b.clone(),
        startup.read_owned().await
    ));
    let removed = poll_pending(one.as_mut());
    let connected = poll_pending(two.as_mut());
    assert_eq!(agents.agent_queue().held(), [a.clone(), b.clone()].into());

    agents
        .fail_queue_entry(&*fixture.daemon, &a, "gone")
        .await?;
    assert_eq!(removed.count(), 1);
    assert_eq!(connected.count(), 0);
    guard("the first restore", one).await?;
    assert_eq!(agents.agent_queue().held(), [b.clone()].into());

    drop(client);
    guard("the second restore", two).await?;
    assert!(agents.agent_queue().held().is_empty());
    assert!(agents.queue_entry_present(&b).await?);
    Ok(())
}

#[tokio::test]
async fn removal_during_the_hold_response_reaches_the_wait() -> Result<()> {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let entry = add(&fixture, "first").await.entry.unwrap().id;
    let agents = &fixture.agents;
    let startup = Arc::new(RwLock::new(()));
    let (server, mut client) = duplex(1);
    let mut held = std::pin::pin!(hold(
        server,
        1,
        agents.clone(),
        entry.clone(),
        startup.clone().read_owned().await
    ));
    poll_pending(held.as_mut());
    assert_eq!(agents.agent_queue().held(), [entry.clone()].into());
    assert!(startup.try_write().is_err());

    agents
        .fail_queue_entry(&*fixture.daemon, &entry, "gone")
        .await?;
    let (response, released) = guard("the response and the hold", async {
        tokio::join!(protocol::read_response(&mut client), held)
    })
    .await;
    assert!(matches!(response?.body, Body::Ok));
    released?;
    assert!(agents.agent_queue().held().is_empty());
    Ok(())
}
