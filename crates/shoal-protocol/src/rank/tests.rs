use super::*;

fn rank(last: Option<Last>) -> QueueRank {
    QueueRank {
        priority: Priority::URGENT,
        priority_from: None,
        tier: Tier::Checking,
        tier_from: None,
        shared_areas: Vec::new(),
        last,
    }
}

#[test]
fn work_that_ranks_last_takes_memory_from_no_band() {
    assert_eq!(rank(Some(Last::SeedBuild)).band(), Band::Unranked);
    let ranked = Band::Ranked {
        priority: Priority::URGENT,
        tier: Tier::Checking,
    };
    assert_eq!(rank(None).band(), ranked);
}
