use shoal_protocol::test_support::pooled_task;

use super::{Step, all, bid, bidding, claim, forget, recording, set, step_of};

#[test]
fn a_claim_keeps_its_step_until_it_is_forgotten() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    claim(&tx, &space).unwrap();
    assert_eq!(step_of(&tx, &space).unwrap(), Some(Step::Claimed));
    set(&tx, &space, Step::Recorded).unwrap();
    let claims = all(&tx).unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].step, Step::Recorded);
    forget(&tx, &space).unwrap();
    assert!(all(&tx).unwrap().is_empty());
    assert_eq!(step_of(&tx, &space).unwrap(), None);
}

/// Only a claim at its first step may be recorded again; a recorded one is
/// its machine's, as a local start is.
#[test]
fn only_a_claim_at_its_first_step_may_be_recorded_again() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let [cut_off, recorded] = ["cut-off", "recorded"].map(|space| {
        let space = pooled_task(space, 7, "laptop", (None, 10)).space;
        claim(&tx, &space).unwrap();
        space
    });
    set(&tx, &recorded, Step::Recorded).unwrap();
    assert_eq!(recording(&tx).unwrap(), [cut_off].into());
}

#[test]
fn a_bid_holds_its_claim_until_the_hub_grants_it() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    bid(&tx, &space, None).unwrap();
    assert_eq!(bidding(&tx).unwrap(), std::slice::from_ref(&space));
    // A bid the admission makes again leaves the claim where it stands.
    claim(&tx, &space).unwrap();
    bid(&tx, &space, None).unwrap();
    assert_eq!(step_of(&tx, &space).unwrap(), Some(Step::Claimed));
    assert!(bidding(&tx).unwrap().is_empty());
}
