use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_protocol::space_names::SpaceSelector;

use crate::refusal::Reason;
use crate::stand_in::Fixture;

#[tokio::test]
async fn a_move_packs_only_under_a_claim_of_this_daemon_run() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);

    let refused = manager
        .spaces
        .ensure_move_claimed(&selector)
        .await
        .unwrap_err();
    assert_eq!(Reason::of(&refused), Some(Reason::MoveInProgress));

    let wanted = Wanted::exclusive(ClaimKind::OperationStep, [chat.id.as_str()]);
    let _worker = manager
        .spaces
        .claims
        .try_take(wanted)
        .await
        .unwrap()
        .unwrap();
    manager.spaces.ensure_move_claimed(&selector).await.unwrap();
}
