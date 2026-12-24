use std::time::{Duration, Instant};

use shoal_ids::repository_ids::RepositoryId;

use super::Unworked;
use crate::merge_queue::rank::GRACE;

#[test]
fn the_user_hears_once_of_prs_held_back_for_a_grace_period() {
    let (unworked, repository) = (Unworked::default(), RepositoryId::from("r1"));
    let start = Instant::now();
    let held = || Some("the queue holds PRs back".to_owned());

    assert_eq!(unworked.news(&repository, held(), start), None);
    let almost = start + GRACE - Duration::from_secs(1);
    assert_eq!(unworked.news(&repository, held(), almost), None);
    let told = unworked.news(&repository, held(), start + GRACE);
    assert_eq!(told, held());
    assert_eq!(unworked.news(&repository, held(), start + GRACE * 2), None);
}

#[test]
fn a_round_that_holds_none_back_makes_a_later_hold_news() {
    let (unworked, repository) = (Unworked::default(), RepositoryId::from("r1"));
    let start = Instant::now();
    let held = || Some("the queue holds PRs back".to_owned());
    unworked.news(&repository, held(), start);
    assert!(unworked.news(&repository, held(), start + GRACE).is_some());

    assert_eq!(unworked.news(&repository, None, start + GRACE * 2), None);
    assert_eq!(unworked.news(&repository, held(), start + GRACE * 3), None);
    assert!(
        unworked
            .news(&repository, held(), start + GRACE * 4)
            .is_some()
    );
}
