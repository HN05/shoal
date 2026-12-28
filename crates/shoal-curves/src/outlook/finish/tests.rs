use proptest::prelude::*;

use super::*;

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn ends(after: u64, chance: f64) -> Ending {
    Ending {
        chance,
        after: seconds(after),
        kind: EndingKind::Ends,
    }
}

fn cut(after: u64, chance: f64) -> Ending {
    Ending {
        kind: EndingKind::LastsPast,
        ..ends(after, chance)
    }
}

/// The chances of a run whose speed is known.
fn finish(endings: &[Ending], unknown: f64) -> Finish {
    let endings = Endings::new(endings.to_vec(), unknown);
    Finish::new(endings.clone(), endings)
}

fn assert_within(finish: &Finish, budget: u64, at_least: f64, at_most: f64) {
    let chance = finish.within(seconds(budget));
    let near = |one: f64, other: f64| (one - other).abs() < 1e-9;
    assert!(
        near(chance.at_least, at_least) && near(chance.at_most, at_most),
        "{budget} s: {chance:?}"
    );
}

#[test]
fn an_ending_counts_from_its_own_time_on() {
    let finish = finish(&[ends(10, 0.5), ends(20, 0.5)], 0.0);

    let just_before = finish.within(seconds(10) - Duration::from_nanos(1));
    assert_eq!((just_before.at_least, just_before.at_most), (0.0, 0.0));
    assert_within(&finish, 10, 0.5, 0.5);
    assert_within(&finish, 20, 1.0, 1.0);
    assert_eq!(finish.by(0.5), Some(seconds(10)));
    assert_eq!(finish.by(0.51), Some(seconds(20)));
    assert_eq!(finish.by(1.0), Some(seconds(20)));
}

#[test]
fn endings_at_the_same_time_count_together() {
    let finish = finish(&[ends(10, 0.25), ends(10, 0.25), ends(20, 0.5)], 0.0);

    assert_within(&finish, 10, 0.5, 0.5);
    assert_eq!(finish.by(0.1), finish.by(0.5));
}

#[test]
fn a_run_cut_short_counts_for_an_end_at_the_same_time() {
    let finish = finish(&[cut(10, 0.5), ends(10, 0.5)], 0.0);

    assert_within(&finish, 9, 0.0, 0.0);
    // Nothing tells when the other would have ended.
    assert_within(&finish, 10, 0.5, 1.0);
    assert_eq!(finish.by(0.9), None);
}

#[test]
fn a_run_cut_short_leaves_its_chance_to_those_that_last_longer() {
    let finish = finish(&[cut(10, 0.5), ends(20, 0.25), ends(30, 0.25)], 0.0);

    assert_within(&finish, 15, 0.0, 0.0);
    assert_within(&finish, 20, 0.5, 0.5);
    assert_within(&finish, 30, 1.0, 1.0);
}

#[test]
fn runs_all_cut_short_rule_out_an_end_only_until_they_were() {
    let finish = finish(&[cut(10, 0.5), cut(20, 0.5)], 0.0);

    assert_within(&finish, 19, 0.0, 0.0);
    assert_within(&finish, 20, 0.0, 1.0);
    assert_eq!(finish.by(0.01), None);
}

#[test]
fn a_chance_that_nothing_is_known_stays_between_the_bounds() {
    let half_known = finish(&[ends(10, 0.5)], 0.5);
    assert_within(&half_known, 5, 0.0, 0.5);
    assert_within(&half_known, 10, 0.5, 1.0);

    let nothing_known = finish(&[], 1.0);
    assert_within(&nothing_known, 0, 0.0, 1.0);
    assert_within(&nothing_known, 1_000_000, 0.0, 1.0);
    assert_eq!(nothing_known.by(0.01), None);
}

#[test]
fn an_unknown_speed_parts_the_bounds_from_the_soonest_end_to_the_latest() {
    let at = |after| Endings::new(vec![ends(after, 1.0)], 0.0);
    let finish = Finish::new(at(40), at(10));

    assert_within(&finish, 9, 0.0, 0.0);
    assert_within(&finish, 10, 0.0, 1.0);
    assert_within(&finish, 40, 1.0, 1.0);
    assert_eq!(finish.by(0.5), Some(seconds(40)));
}

fn endings() -> impl Strategy<Value = Endings> {
    let ending = (0..20u64, 1..100u32, any::<bool>()).prop_map(|(after, weight, whole)| {
        let chance = f64::from(weight);
        if whole {
            ends(after, chance)
        } else {
            cut(after, chance)
        }
    });
    let unknown = prop_oneof![Just(0.0), 0.0..200.0f64];
    (proptest::collection::vec(ending, 0..12), unknown).prop_map(|(mut endings, unknown)| {
        let sum = endings.iter().map(|ending| ending.chance).sum::<f64>() + unknown;
        if sum <= 0.0 {
            return Endings::new(Vec::new(), 1.0);
        }
        (endings.iter_mut()).for_each(|ending| ending.chance /= sum);
        Endings::new(endings, unknown / sum)
    })
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn more_time_never_lowers_a_chance_and_a_higher_chance_takes_no_less_time(
        (slowest, fastest) in (endings(), endings()),
        chances in proptest::collection::vec(0.0..=1.0f64, 2..10),
    ) {
        let finish = Finish::new(slowest, fastest);
        let mut before = Chance { at_least: 0.0, at_most: 0.0 };
        for budget in 0..25 {
            let chance = finish.within(seconds(budget));
            prop_assert!(before.at_least <= chance.at_least && before.at_most <= chance.at_most);
            prop_assert!(chance.at_least <= chance.at_most && chance.at_most <= 1.0);
            before = chance;
        }

        let mut chances = chances;
        chances.sort_by(f64::total_cmp);
        let by = |chance: f64| finish.by(chance).unwrap_or(Duration::MAX);
        prop_assert!(chances.is_sorted_by_key(|chance| by(*chance)));
    }

    #[test]
    fn the_time_for_a_chance_is_the_least_that_reaches_it(
        endings in endings(),
        chance in 0.001..=1.0f64,
    ) {
        let finish = Finish::new(endings.clone(), endings);
        let reaches = |time: Duration| finish.within(time).at_least >= chance - ROUNDING;
        match finish.by(chance) {
            Some(by) => {
                prop_assert!(reaches(by));
                let sooner = by.checked_sub(Duration::from_nanos(1));
                prop_assert!(sooner.is_none_or(|sooner| !reaches(sooner)));
            }
            None => prop_assert!(!reaches(Duration::MAX)),
        }
    }
}
