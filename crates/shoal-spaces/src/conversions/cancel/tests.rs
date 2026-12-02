use super::*;
use crate::conversions::pending::tests::{to_chat, to_workspace};
use crate::conversions::steps::{HandoffState, Step, ToWorkspaceState};
use crate::stand_in::Fixture;

/// The step of the conversion `pending` of space `id` after a cancel of
/// the worker operation `operation`, with whether one waited for it.
async fn cancelled(pending: Pending, operation: &str) -> (bool, Option<Step>) {
    let manager = Fixture::new().await;
    let id = SpaceId::from("w");
    let space = id.clone();
    (manager.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &space)?;
            pending::record(tx, &space, &pending).map(drop)
        })
        .await
        .unwrap();
    let waited = (manager.spaces)
        .cancel_conversion_waiting_on(&id, operation)
        .await
        .unwrap();
    let left = (manager.store)
        .read(move |db| pending::conversion(db, &id))
        .await
        .unwrap();
    (waited, left.map(|conversion| conversion.step))
}

#[tokio::test]
async fn a_cancel_of_its_preparation_reaches_the_conversion_which_goes_on() {
    let pending = Pending::Workspace(to_workspace());
    let (waited, step) = cancelled(pending, "operation").await;
    assert!(waited);
    assert_eq!(step, Some(Step::ToWorkspace(ToWorkspaceState::Creating)));
}

#[tokio::test]
async fn a_cancel_of_another_operation_leaves_the_conversion() {
    let pending = Pending::Workspace(to_workspace());
    let (waited, step) = cancelled(pending, "other").await;
    assert!(!waited);
    assert_eq!(step, Some(Step::ToWorkspace(ToWorkspaceState::Creating)));
}

#[tokio::test]
async fn a_conversion_that_waits_for_no_operation_is_not_cancelled_by_one() {
    let (waited, step) = cancelled(Pending::Chat(to_chat()), "operation").await;
    assert!(!waited);
    assert_eq!(step, Some(Step::ToChat(HandoffState::Waiting)));
}
