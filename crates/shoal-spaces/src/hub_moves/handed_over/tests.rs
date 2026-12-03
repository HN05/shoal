use std::time::Duration;

use shoal_core::test_support::repository;
use shoal_protocol::state::WorkspaceState;

use crate::stand_in::Fixture;

#[tokio::test]
async fn a_chat_waits_until_the_workspace_it_follows_is_prepared() {
    let fixture = Fixture::new().await;
    let path = repository(fixture.root.path(), "repo");
    let repo = (fixture.register_repository(path.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let workspace = (fixture.create_workspace(&repo.id, "plan".into(), None, None, None))
        .await
        .unwrap();
    let spaces = &fixture.spaces;
    // As the import or takeover that brought it still runs its setup.
    let setup = spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Preparing)
        .await
        .unwrap();
    let arrived = spaces.find_space(&workspace.id).await.unwrap().unwrap();
    let waiting = tokio::spawn({
        let spaces = spaces.clone();
        async move { spaces.wait_until_prepared(&arrived).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished(), "the wait ended while setup ran");
    (spaces.finish_lifecycle(setup, WorkspaceState::Ready, None))
        .await
        .unwrap();
    let prepared = tokio::time::timeout(Duration::from_secs(60), waiting).await;
    prepared.unwrap().unwrap().unwrap();
}
