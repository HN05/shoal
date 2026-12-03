use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_protocol::space_names::SpaceSelector;

use crate::protocol::operations::OperationSpec;
use crate::refusal::Reason;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::transfer::{MoveDestination, MoveOrder};

#[tokio::test]
async fn a_move_packs_only_for_a_worker_this_daemon_run_started_under_its_claim() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let order = MoveOrder {
        spaces: vec![chat.id.clone()],
        destination: MoveDestination::Held,
        recursive: false,
        keep: false,
        checkpoint: None,
        consent: None,
        check_only: false,
    };
    let spec = OperationSpec::Move {
        order: Box::new(order),
    };
    let spaces = [chat.id.clone()];
    let started = manager
        .spaces
        .spawn_claiming(&spaces, spec, None, Caller::root())
        .await;
    let worker = started.unwrap().unwrap();

    manager
        .spaces
        .ensure_move_claimed(&selector, &worker)
        .await
        .unwrap();
    // As a worker of an earlier daemon run, which this one did not start,
    // while the claim of this one's worker holds the space.
    let refused = manager
        .spaces
        .ensure_move_claimed(&selector, "earlier-worker")
        .await
        .unwrap_err();
    assert_eq!(Reason::of(&refused), Some(Reason::MoveInProgress));
    let wanted = Wanted::exclusive(ClaimKind::OperationStep, [chat.id.as_str()]);
    assert!(
        manager
            .spaces
            .claims
            .try_take(wanted)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_step_without_a_worker_runs_under_a_claim_no_other_step_holds() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let refused = |error: anyhow::Error| Reason::of(&error) == Some(Reason::MoveInProgress);

    let step = manager.spaces.claim_step(&selector, None).await.unwrap();
    assert!(step.is_some());
    // Another step holds the move meanwhile.
    let second = manager.spaces.claim_step(&selector, None).await;
    assert!(refused(second.unwrap_err()));
    // A worker of an earlier daemon run carries no step of it.
    let earlier = manager
        .spaces
        .claim_step(&selector, Some("earlier-worker"))
        .await;
    assert!(refused(earlier.unwrap_err()));
}
