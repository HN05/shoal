use std::time::Duration;

use proptest::prelude::*;
use shoal_ids::member_ids::MemberId;

use super::*;

const REPOSITORY: &str = "forge.example/o/r";

fn machines(names: &[&str]) -> Vec<MemberId> {
    names
        .iter()
        .map(|name| MemberId::from((*name).to_owned()))
        .collect()
}

#[test]
fn only_the_first_in_rank_drives_while_the_queue_progresses() {
    let drivers = machines(&["a", "b", "c"]);
    let ranked = ranking(REPOSITORY, &drivers);
    let driving: Vec<_> = (drivers.iter())
        .filter(|own| drives(REPOSITORY, &drivers, own, Duration::ZERO, GRACE))
        .collect();
    assert_eq!(driving, [ranked[0]]);
}

#[test]
fn the_kth_machine_takes_over_after_k_grace_periods_without_progress() {
    let drivers = machines(&["a", "b", "c"]);
    let third = ranking(REPOSITORY, &drivers)[2].clone();
    assert!(!drives(
        REPOSITORY,
        &drivers,
        &third,
        GRACE * 2 - Duration::from_secs(1),
        GRACE
    ));
    assert!(drives(REPOSITORY, &drivers, &third, GRACE * 2, GRACE));
}

#[test]
fn a_machine_that_cannot_drive_never_drives() {
    let drivers = machines(&["a", "b"]);
    let outsider = MemberId::from("z".to_owned());
    assert!(!drives(REPOSITORY, &drivers, &outsider, GRACE * 100, GRACE));
}

#[test]
fn a_machine_without_the_hubs_news_drives_its_own_queue() {
    assert!(takes_step(REPOSITORY, None, Duration::ZERO));
}

#[test]
fn a_machine_ranks_itself_before_the_others_hear_it() {
    let others = machines(&["a", "b"]);
    let own = MemberId::from("c".to_owned());
    let mut all = others.clone();
    all.push(own.clone());
    let rank = QueueDrivers {
        own: own.clone(),
        drivers: others,
    };
    let place = (ranking(REPOSITORY, &all).iter()).position(|machine| **machine == own);
    let grace_periods = u32::try_from(place.unwrap()).unwrap();
    let before = (GRACE * grace_periods).checked_sub(Duration::from_secs(1));
    if let Some(before) = before {
        assert!(!takes_step(REPOSITORY, Some(&rank), before));
    }
    assert!(takes_step(REPOSITORY, Some(&rank), GRACE * grace_periods));
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn every_machine_ranks_the_drivers_alike(
        names in proptest::collection::btree_set("[a-z]{1,6}", 1..6),
        rotation in 0usize..6,
    ) {
        let drivers: Vec<MemberId> = names.iter().cloned().map(MemberId::from).collect();
        let mut seen = drivers.clone();
        seen.rotate_left(rotation % drivers.len());
        prop_assert_eq!(ranking(REPOSITORY, &drivers), ranking(REPOSITORY, &seen));
    }
}
