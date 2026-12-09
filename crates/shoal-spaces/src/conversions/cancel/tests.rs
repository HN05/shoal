use super::*;
use crate::conversions::pending::tests::{to_chat, to_workspace};
use crate::conversions::steps::{HandoffState, Step, ToWorkspaceState};
use crate::stand_in::Fixture;

/// The step of the conversion `pending` of space `id` after a cancel of
/// the worker operation `operation`, with what follows the cancel, none
/// when none waited for it.
async fn cancelled(pending: Pending, operation: &str) -> (Option<FollowUps>, Option<Step>) {
    let manager = Fixture::new().await;
    let id = SpaceId::from("w");
    let operation = operation.to_owned();
    (manager.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &id)?;
            pending::record(tx, &id, &pending)?;
            let follow_ups = cancel_waiting_on(tx, &id, &operation)?;
            let left = pending::conversion(&tx.state(), &id)?;
            Ok((follow_ups, left.map(|conversion| conversion.step)))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_cancel_of_its_preparation_reaches_the_conversion_which_goes_on() {
    let pending = Pending::Workspace(to_workspace());
    let (follow_ups, step) = cancelled(pending, "operation").await;
    // The conversion goes on as it was, which wakes nothing.
    assert_eq!(follow_ups, Some(FollowUps::default()));
    assert_eq!(step, Some(Step::ToWorkspace(ToWorkspaceState::Creating)));
}

#[tokio::test]
async fn a_cancel_of_another_operation_leaves_the_conversion() {
    let pending = Pending::Workspace(to_workspace());
    let (follow_ups, step) = cancelled(pending, "other").await;
    assert_eq!(follow_ups, None);
    assert_eq!(step, Some(Step::ToWorkspace(ToWorkspaceState::Creating)));
}

#[tokio::test]
async fn a_conversion_that_waits_for_no_operation_is_not_cancelled_by_one() {
    let (follow_ups, step) = cancelled(Pending::Chat(to_chat()), "operation").await;
    assert_eq!(follow_ups, None);
    assert_eq!(step, Some(Step::ToChat(HandoffState::Waiting)));
}
