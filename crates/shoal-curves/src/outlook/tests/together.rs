use proptest::prelude::*;

use super::*;

fn band(likely: Vec<u64>, high: Vec<u64>) -> Band {
    let profile = |steps: Vec<u64>| {
        let after = steps.last().copied().unwrap_or(0);
        Profile::new(steps, after)
    };
    Band {
        likely: profile(likely),
        high: profile(high),
    }
}

fn demand(likely: &[u64], high: &[u64]) -> Demand {
    let band = band(likely.to_vec(), high.to_vec());
    Demand {
        memory: band.clone(),
        millicores: Some(band),
    }
}

#[test]
fn likely_amounts_add_up_and_the_room_above_them_only_in_part() {
    let one = demand(&[10], &[13]);
    let other = demand(&[20], &[24]);

    assert_eq!(Demand::together([&one, &other]), demand(&[30], &[35]));
}

#[test]
fn peaks_in_different_steps_never_meet() {
    let early = demand(&[50, 1, 1], &[50, 1, 1]);
    let late = demand(&[1, 1, 50], &[1, 1, 50]);

    let together = Demand::together([&early, &late]);

    assert_eq!(together, demand(&[51, 2, 51], &[51, 2, 51]));
}

#[test]
fn a_run_goes_on_holding_its_last_amount_beside_a_longer_one() {
    let short = demand(&[5], &[9]);
    let long = demand(&[1, 2, 3], &[1, 2, 3]);

    let together = Demand::together([&short, &long]);

    assert_eq!(together, demand(&[6, 7, 8], &[10, 11, 12]));
}

#[test]
fn a_run_of_unknown_cpu_leaves_that_of_all_unknown() {
    let known = demand(&[10], &[13]);
    let unknown = Demand {
        millicores: None,
        ..demand(&[20], &[24])
    };

    let together = Demand::together([&known, &unknown]);

    assert_eq!(together.millicores, None);
    assert_eq!(together.memory, demand(&[30], &[35]).memory);
}

#[test]
fn no_runs_need_nothing() {
    assert_eq!(Demand::together([]), demand(&[], &[]));
}

#[test]
fn amounts_past_what_can_be_counted_stay_at_the_most() {
    let most = demand(&[0], &[u64::MAX]);

    let together = Demand::together([&most, &most, &most]);

    assert_eq!(together, most);
}

fn demands() -> impl Strategy<Value = Vec<Demand>> {
    let step = (0_u64..1 << 40, 0_u64..1 << 40);
    let one = prop::collection::vec(step, 1..6).prop_map(|steps| {
        let likely: Vec<u64> = steps.iter().map(|(likely, _)| *likely).collect();
        let high: Vec<u64> = steps.iter().map(|(likely, room)| likely + room).collect();
        demand(&likely, &high)
    });
    prop::collection::vec(one, 1..8)
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Any run may need all its room while the others hold what is likely,
    /// and together they never need more than all their room at once.
    #[test]
    fn together_runs_need_room_for_any_of_them_and_at_most_for_all(demands in demands()) {
        let together = Demand::together(&demands).memory;
        for step in 0..8 {
            let likely: u64 = demands.iter().map(|run| run.memory.likely.at(step)).sum();
            let rooms = demands.iter().map(|run| run.memory.high.at(step) - run.memory.likely.at(step));
            let (most, all) = rooms.fold((0, 0), |(most, all), room| (room.max(most), all + room));

            prop_assert_eq!(together.likely.at(step), likely);
            prop_assert!(together.high.at(step) >= likely + most);
            prop_assert!(together.high.at(step) <= likely + all);
        }
    }

    #[test]
    fn a_run_alone_keeps_its_demand(demands in demands()) {
        prop_assert_eq!(&Demand::together(&demands[..1]), &demands[0]);
    }

    #[test]
    fn runs_added_one_by_one_in_any_order_need_the_same(demands in demands()) {
        let at_once = Demand::together(&demands).memory;
        let one_by_one = demands.iter().rev().fold(Demand::together([]), |sum, run| {
            Demand::together([&sum, run])
        });
        for step in 0..8 {
            let (one, other) = (at_once.high.at(step), one_by_one.memory.high.at(step));
            prop_assert!(one.abs_diff(other) <= demands.len() as u64);
            prop_assert_eq!(at_once.likely.at(step), one_by_one.memory.likely.at(step));
        }
    }
}
