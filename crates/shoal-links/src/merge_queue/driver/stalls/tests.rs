use std::time::{Duration, Instant};

use shoal_ids::repository_ids::RepositoryId;

use super::Stalls;
use crate::merge_queue::step::Step;

fn repository() -> RepositoryId {
    RepositoryId::from("r1")
}

fn unlabel(number: u64) -> Step {
    Step::Unlabel { number }
}

#[test]
fn the_same_step_waits_from_the_round_that_first_decided_it() {
    let (stalls, start) = (Stalls::default(), Instant::now());
    let later = start + Duration::from_secs(90);
    assert_eq!(
        stalls.waited(&repository(), &unlabel(1), start),
        Duration::ZERO
    );
    assert_eq!(
        stalls.waited(&repository(), &unlabel(1), later),
        Duration::from_secs(90)
    );
}

#[test]
fn another_step_or_a_wait_starts_the_count_again() {
    let (stalls, start) = (Stalls::default(), Instant::now());
    let at = |seconds| start + Duration::from_secs(seconds);
    stalls.waited(&repository(), &unlabel(1), at(0));
    assert_eq!(
        stalls.waited(&repository(), &unlabel(2), at(60)),
        Duration::ZERO
    );
    assert_eq!(
        stalls.waited(&repository(), &unlabel(2), at(90)),
        Duration::from_secs(30)
    );
    assert_eq!(
        stalls.waited(&repository(), &Step::Wait, at(120)),
        Duration::ZERO
    );
    assert_eq!(
        stalls.waited(&repository(), &unlabel(2), at(150)),
        Duration::ZERO
    );
}
