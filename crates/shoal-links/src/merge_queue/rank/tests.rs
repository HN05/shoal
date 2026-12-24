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
fn the_kth_machine_takes_over_after_k_minus_one_grace_periods_without_progress() {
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
fn a_machine_in_no_network_drives_its_own_queue() {
    assert!(takes_step(REPOSITORY, Hearing::Alone, Duration::ZERO));
}

#[test]
fn a_machine_cut_off_from_its_network_waits_as_the_last_in_rank() {
    let unheard = |others| Hearing::Unheard { others };
    let second = Duration::from_secs(1);
    assert!(!takes_step(REPOSITORY, unheard(2), GRACE * 2 - second));
    assert!(takes_step(REPOSITORY, unheard(2), GRACE * 2));
    // Having heard of nobody, it waits one grace period.
    for others in [0, 1] {
        assert!(!takes_step(REPOSITORY, unheard(others), GRACE - second));
        assert!(takes_step(REPOSITORY, unheard(others), GRACE));
    }
}

#[test]
fn the_machines_last_heard_drive_the_queue_while_the_hub_is_away() {
    assert!(Hearing::Unheard { others: 1 }.driven_elsewhere());
    assert!(!Hearing::Unheard { others: 0 }.driven_elsewhere());
    assert!(!Hearing::Alone.driven_elsewhere());
}

#[test]
fn only_another_announced_machine_drives_the_queue_elsewhere() {
    let own = MemberId::from("a".to_owned());
    let alone = QueueDrivers {
        own: own.clone(),
        drivers: machines(&["a"]),
    };
    let shared = QueueDrivers {
        own,
        drivers: machines(&["a", "b"]),
    };

    assert!(!Hearing::Heard(&alone).driven_elsewhere());
    assert!(Hearing::Heard(&shared).driven_elsewhere());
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
        assert!(!takes_step(REPOSITORY, Hearing::Heard(&rank), before));
    }
    assert!(takes_step(
        REPOSITORY,
        Hearing::Heard(&rank),
        GRACE * grace_periods
    ));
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
