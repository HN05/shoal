use shoal_protocol::test_support::pooled_task;

use shoal_ids::space_ids::SpaceId;

use super::{
    Claimed, Step, Work, all, bid, bidding, claim, forget, forget_bidding, recording, set, step_of,
};

pub(super) fn claims() -> Vec<Claimed> {
    let claimed = |at: usize, step, repository: Option<&str>| Claimed {
        space: SpaceId::from(format!("space-{at}")),
        step,
        work: match step {
            Step::Queued => Work::Job { memory: None },
            _ => Work::Start,
        },
        repository: repository.map(|id| id.to_owned().into()),
        displaces: false,
    };
    let job_bid = Claimed {
        work: Work::Job {
            memory: Some(1 << 30),
        },
        displaces: true,
        ..claimed(4, Step::Bidding, Some("repo"))
    };
    vec![
        claimed(0, Step::Bidding, Some("repo")),
        claimed(1, Step::Claimed, None),
        claimed(2, Step::Recorded, None),
        claimed(3, Step::Queued, None),
        job_bid,
    ]
}

#[test]
fn a_claim_keeps_its_step_until_it_is_forgotten() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    claim(&tx, &space, Work::Start);
    assert_eq!(step_of(&tx.state(), &space), Some(Step::Claimed));
    set(&tx, &space, Step::Recorded);
    let claims = all(&tx.state());
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].step, Step::Recorded);
    forget(&tx, &space);
    assert!(all(&tx.state()).is_empty());
    assert_eq!(step_of(&tx.state(), &space), None);
}

/// Only a claim at its first step may be recorded again; a recorded one is
/// its machine's, as a local start is.
#[test]
fn only_a_claim_at_its_first_step_may_be_recorded_again() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let [cut_off, recorded] = ["cut-off", "recorded"].map(|space| {
        let space = pooled_task(space, 7, "laptop", (None, 10)).space;
        claim(&tx, &space, Work::Start);
        space
    });
    set(&tx, &recorded, Step::Recorded);
    assert_eq!(recording(&tx.state()), [cut_off].into());
}

#[test]
fn a_bid_holds_its_claim_until_the_hub_grants_it() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    bid(&tx, (&space, None), Work::Start, true);
    let bids = bidding(&tx.state());
    let bids: Vec<_> = (bids.iter())
        .map(|claimed| (&claimed.space, claimed.displaces))
        .collect();
    assert_eq!(bids, [(&space, true)]);
    // A bid the admission makes again leaves the claim where it stands.
    claim(&tx, &space, Work::Start);
    bid(&tx, (&space, None), Work::Start, false);
    assert_eq!(step_of(&tx.state(), &space), Some(Step::Claimed));
    assert!(bidding(&tx.state()).is_empty());
}

#[test]
fn a_machine_in_no_hub_forgets_only_its_bids() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let [bidding_for, claimed] = ["bidding", "claimed"].map(|space| {
        let space = pooled_task(space, 7, "laptop", (None, 10)).space;
        bid(&tx, (&space, None), Work::Start, false);
        space
    });
    set(&tx, &claimed, Step::Claimed);
    assert!(forget_bidding(&tx));
    assert_eq!(step_of(&tx.state(), &bidding_for), None);
    assert_eq!(step_of(&tx.state(), &claimed), Some(Step::Claimed));
    assert!(!forget_bidding(&tx), "no bid is left to forget");
}

#[test]
fn a_job_claim_keeps_what_it_holds_room_for_through_its_steps() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    let work = Work::Job {
        memory: Some(1 << 30),
    };
    bid(&tx, (&space, None), work, false);
    set(&tx, &space, Step::Recorded);
    assert_eq!(
        (all(&tx.state()).iter())
            .map(|claimed| claimed.work)
            .collect::<Vec<_>>(),
        [work]
    );
}
