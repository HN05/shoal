use std::collections::{HashMap, HashSet};
use std::time::Duration;

use shoal_ids::space_ids::SpaceId;

use super::{AtOnce, claimed_slots, heavy_at_once};
use crate::capacity::Activity;
use crate::queue::pooled::{ClaimStep, ClaimedWork, PoolClaim};
use crate::queue::weight::Light;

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

/// A pooled start's launch that waits to start a light agent at once keeps
/// no heavy slot for its claim.
#[test]
fn only_a_heavy_launch_waiting_at_once_keeps_its_claim_s_slot() {
    let at_once = |space: &str, mode: &str| AtOnce {
        space: space.to_owned().into(),
        repository: None,
        mode: Some(mode.into()),
    };
    let launches = vec![at_once("heavy", "worker"), at_once("light", "triage")];
    let heavy = heavy_at_once(launches, &Light::of_modes(None, &["triage"]));
    assert_eq!(heavy, HashSet::from([SpaceId::from("heavy".to_owned())]));
}
