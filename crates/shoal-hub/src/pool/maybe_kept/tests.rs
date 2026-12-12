use shoal_ids::space_ids::SpaceId;

use super::MaybeKept;

fn space(id: &str) -> SpaceId {
    id.to_owned().into()
}

#[tokio::test]
async fn a_claim_found_as_the_run_started_may_have_a_kept_bid() {
    let kept = MaybeKept::default();
    kept.found([space("before")].into_iter()).await;
    let before = kept.note(&space("before"), None).await;
    assert!(before, "made before this run");
}

#[tokio::test]
async fn a_first_bid_that_never_left_leaves_a_new_claim_unkept() {
    let kept = MaybeKept::default();
    kept.found(std::iter::empty()).await;
    assert!(!kept.note(&space("new"), None).await, "made by this run");
}

#[tokio::test]
async fn a_pending_bid_may_be_kept_until_the_hub_answers() {
    let kept = MaybeKept::default();
    assert!(kept.note(&space("pooled"), Some(true)).await);
    assert!(
        kept.note(&space("pooled"), None).await,
        "a call that never left"
    );
    assert!(!kept.note(&space("pooled"), Some(false)).await);
}
