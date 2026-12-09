use std::collections::{HashMap, HashSet};
use std::time::Duration;

use shoal_ids::space_ids::SpaceId;

use super::claimed_slots;
use crate::capacity::Activity;
use crate::queue::pooled::{ClaimStep, ClaimedWork, PoolClaim};

fn claim(space: &str, step: ClaimStep) -> PoolClaim {
    PoolClaim {
        space: space.to_owned().into(),
        repository: None,
        step,
        work: ClaimedWork::Start,
    }
}

#[test]
fn a_won_claim_holds_a_granted_slot_and_a_bid_a_starting_one() {
    let claims = vec![
        claim("bidding", ClaimStep::Bidding),
        claim("claimed", ClaimStep::Claimed),
        claim("recorded", ClaimStep::Recorded),
    ];
    let waiting_at_once = HashSet::from([SpaceId::from("recorded".to_owned())]);
    let slots = claimed_slots(claims, &waiting_at_once, HashSet::new(), &HashMap::new());
    let held = (slots.iter())
        .map(|slot| {
            (
                slot.activity,
                slot.granted.as_ref().map(|space| space.to_string()),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        held,
        [
            (Activity::Starting(Duration::ZERO), None),
            (Activity::Granted, Some("claimed".to_owned())),
            (Activity::Granted, Some("recorded".to_owned())),
        ]
    );
}
