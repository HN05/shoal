use proptest::prelude::*;

use super::*;

fn phases() -> impl Strategy<Value = Vec<Phase>> {
    let phase = (1..30u32, 1..64u64, 0..16u32, proptest::option::of(1..16u32));
    let phase = phase.prop_map(|(steps, eighths, cores, jobs)| Phase {
        steps,
        memory: eighths * GIB / 8,
        cores: f64::from(cores),
        jobs,
    });
    proptest::collection::vec(phase, 1..5)
}

fn runs() -> impl Strategy<Value = Vec<Run>> {
    let relation = prop_oneof![
        Just(Relation::Same),
        Just(Relation::Similar),
        Just(Relation::Repository)
    ];
    let one = (phases(), any::<bool>(), relation).prop_map(|(phases, whole, relation)| Run {
        whole,
        relation,
        ..run(&phases)
    });
    proptest::collection::vec(one, 0..6)
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_forecast_is_ordered_and_never_falls_to_nothing(
        earlier in runs(),
        so_far in phases(),
        jobs in 1..32u32,
    ) {
        let Outlook::Expected(outlook) = after(&earlier, &so_far) else {
            return Ok(());
        };
        let demand = outlook.demand(jobs);
        for step in [0, 1, 5, 50, 719, 100_000] {
            let (likely, high) = (demand.memory.likely.at(step), demand.memory.high.at(step));
            prop_assert!(0 < likely && likely <= high, "{step}: {likely} {high}");
        }
        let end = outlook.end(jobs);
        if let Some(late) = end.late {
            prop_assert!(end.likely.is_some_and(|likely| likely <= late), "{end:?}");
        }
        let finish = outlook.finish(jobs);
        let mut before = finish.within(Duration::ZERO);
        for budget in (1..200).map(|steps| READ_STEP * steps) {
            let chance = finish.within(budget);
            prop_assert!(0.0 <= chance.at_least && chance.at_most <= 1.0, "{chance:?}");
            prop_assert!(chance.at_least <= chance.at_most, "{chance:?}");
            prop_assert!(before.at_least <= chance.at_least && before.at_most <= chance.at_most);
            before = chance;
        }
        let evidence = outlook.evidence();
        prop_assert!((0.0..=1.0 + 1e-9).contains(&evidence.unlike));
        prop_assert!(evidence.runs <= earlier.len() as f64 + 1e-6);
    }

    #[test]
    fn following_in_parts_says_what_following_at_once_does(
        earlier in runs(),
        so_far in phases(),
        cut in 0..100usize,
    ) {
        let curve = run(&so_far).curve;
        let cut = cut.min(curve.steps().len());
        let part = Curve::new(curve.step().as_secs(), curve.steps()[..cut].to_vec());
        let mut at_once = follower(&earlier);
        let mut in_parts = at_once.clone();

        at_once.follow(&curve, Duration::ZERO);
        in_parts.follow(&part, Duration::ZERO);
        in_parts.follow(&curve, Duration::ZERO);

        match (at_once.outlook(), in_parts.outlook()) {
            (Outlook::Expected(one), Outlook::Expected(other)) => {
                prop_assert_eq!(one.demand(1), other.demand(1));
                prop_assert_eq!(one.end(1), other.end(1));
                prop_assert_eq!(one.finish(1), other.finish(1));
            }
            (Outlook::Unfamiliar, Outlook::Unfamiliar) => {}
            _ => prop_assert!(false, "one is familiar, the other not"),
        }
    }
}
