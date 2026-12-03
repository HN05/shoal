use std::time::Duration;

use shoal_core::test_support::repository;
use shoal_protocol::state::WorkspaceState;

use crate::stand_in::Fixture;

#[tokio::test]
async fn a_repeated_ask_answers_once_the_workspace_that_arrived_is_prepared() {
    let fixture = Fixture::new().await;
    let path = repository(fixture.root.path(), "repo");
    let repo = (fixture.register_repository(path.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let workspace = (fixture.create_workspace(&repo.id, "plan".into(), None, None, None))
        .await
        .unwrap();
    let spaces = &fixture.spaces;
    // As the import's setup still runs.
    let setup = spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Preparing)
        .await
        .unwrap();
    let daemon = fixture.daemon.clone();
    let id = workspace.id.clone();
    let asked = tokio::spawn({
        let spaces = spaces.clone();
        async move {
            let departure = shoal_protocol::hub::packages::Departure::HandedOver;
            (spaces.continue_handed_over(&*daemon, &id, "laptop", departure)).await
        }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!asked.is_finished(), "the ask answered while setup ran");
    (spaces.finish_lifecycle(setup, WorkspaceState::Ready, None))
        .await
        .unwrap();
    let answered = tokio::time::timeout(Duration::from_secs(60), asked).await;
    answered.unwrap().unwrap().unwrap();
}
