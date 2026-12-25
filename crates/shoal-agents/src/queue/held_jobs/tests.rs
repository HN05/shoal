use std::collections::HashSet;

use super::{HeldJob, held_jobs};
use crate::capacity::JobCost;
use crate::queue::pooled::{ClaimStep, ClaimedWork, PoolClaim};

fn cost() -> JobCost {
    JobCost::counted_at(8 << 30)
}

fn claim(space: &str, step: ClaimStep, work: ClaimedWork) -> PoolClaim {
    PoolClaim {
        space: space.to_owned().into(),
        repository: None,
        step,
        work,
        asked_at_once: false,
    }
}

fn held(space: &str, won: bool) -> HeldJob {
    HeldJob {
        space: space.to_owned().into(),
        cost: cost(),
        won,
    }
}

#[test]
fn a_job_claim_holds_room_until_its_entry_leaves_the_queue() {
    let job = ClaimedWork::Job(cost());
    let claims = [
        claim("bidding", ClaimStep::Bidding, job),
        claim("claimed", ClaimStep::Claimed, job),
        claim("waiting", ClaimStep::Recorded, job),
        claim("admitted", ClaimStep::Recorded, job),
        claim("start", ClaimStep::Bidding, ClaimedWork::Start),
    ];
    let waiting = HashSet::from(["waiting".to_owned().into()]);
    assert_eq!(
        held_jobs(&claims, &waiting),
        [
            held("bidding", false),
            held("claimed", true),
            held("waiting", true)
        ]
    );
}

#[test]
fn a_bid_reserves_its_job_and_a_won_job_takes_its_room_in_its_band() {
    let agents = crate::capacity::Agents::count([held("bid", false).activity()]);
    assert_eq!(
        (agents.jobs, agents.job_reservation, agents.newest),
        (1, 8 << 30, Some(std::time::Duration::ZERO))
    );
    let agents = crate::capacity::Agents::count([held("won", true).activity()]);
    assert_eq!(
        (agents.jobs, agents.job_reservation, agents.newest),
        (1, 0, None)
    );
}
