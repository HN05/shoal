use shoal_ids::space_ids::SpaceId;

use super::MaybeKept;

fn space(id: &str) -> SpaceId {
    id.to_owned().into()
}

#[tokio::test]
async fn a_claim_found_on_the_first_bids_may_have_a_kept_bid() {
    let kept = MaybeKept::default();
    kept.find([space("before")].into_iter()).await;
    kept.find([space("later")].into_iter()).await;
    assert!(
        kept.note(&space("before"), None).await,
        "made before this run"
    );
    assert!(!kept.note(&space("later"), None).await, "made by this run");
}

#[tokio::test]
async fn a_pending_bid_may_be_kept_until_the_hub_answers() {
    let kept = MaybeKept::default();
    kept.find(std::iter::empty()).await;
    assert!(kept.note(&space("pooled"), Some(true)).await);
    assert!(
        kept.note(&space("pooled"), None).await,
        "a call that never left"
    );
    assert!(!kept.note(&space("pooled"), Some(false)).await);
}
