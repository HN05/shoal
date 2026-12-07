use std::collections::HashSet;

use super::PoolClaim;

fn claim(recorded: bool) -> PoolClaim {
    PoolClaim {
        space: "pooled".to_owned().into(),
        repository: None,
        recorded,
    }
}

#[test]
fn a_claim_holds_its_slot_until_its_launch_waits_as_any_other() {
    let waiting = HashSet::from(["pooled".to_owned().into()]);
    assert!(
        claim(false).holds_slot(&HashSet::new()),
        "a bid holds its slot"
    );
    assert!(
        claim(true).holds_slot(&waiting),
        "a prepared start holds its slot"
    );
    assert!(
        !claim(true).holds_slot(&HashSet::new()),
        "a launch that started, lapsed or went holds none through its claim"
    );
}
