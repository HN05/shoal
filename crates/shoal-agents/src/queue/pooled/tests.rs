use std::collections::HashSet;

use super::{ClaimStep, ClaimedWork, PoolClaim};

fn claim(step: ClaimStep) -> PoolClaim {
    PoolClaim {
        space: "pooled".to_owned().into(),
        repository: None,
        step,
        work: ClaimedWork::Start,
    }
}

#[test]
fn a_claim_holds_its_slot_until_its_launch_waits_as_any_other() {
    let waiting = HashSet::from(["pooled".to_owned().into()]);
    assert!(
        claim(ClaimStep::Bidding).holds_slot(&HashSet::new()),
        "a bid holds its slot"
    );
    assert!(
        claim(ClaimStep::Claimed).holds_slot(&HashSet::new()),
        "a won start holds its slot while it records its space"
    );
    assert!(
        claim(ClaimStep::Recorded).holds_slot(&waiting),
        "a prepared start holds its slot"
    );
    assert!(
        !claim(ClaimStep::Recorded).holds_slot(&HashSet::new()),
        "a launch that started, lapsed or went holds none through its claim"
    );
}
