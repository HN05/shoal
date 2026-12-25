use super::*;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{priority::Priority, rank::Tier};
use std::time::Duration;

const GIB: u64 = 1 << 30;

fn flat(bytes: u64) -> Profile {
    Profile::flat(bytes)
}

/// A budget of `free` memory, less `deficit`, and what the `givers` hold.
fn budget_of((free, deficit): (u64, u64), givers: Vec<Giver>) -> Budget {
    let room = BudgetRoom {
        free,
        deficit,
        ..BudgetRoom::default()
    };
    Budget::new(&room, givers)
}

fn band(priority: Priority, tier: Tier) -> Band {
    Band::Ranked { priority, tier }
}

fn checking() -> Band {
    band(Priority::NORMAL, Tier::Checking)
}

fn finishing() -> Band {
    band(Priority::NORMAL, Tier::Finishing)
}

fn run(id: &str, band: Band, cost: u64) -> Giver {
    Giver::new(Giving::Run(id.into()), band, cost)
}

/// The work of the givers `budget` displaces.
fn displaced(budget: Budget) -> Vec<Giving> {
    (budget.displaced().into_iter())
        .map(|giver| giver.work)
        .collect()
}

fn agent(id: &str, band: Band, cost: u64) -> Giver {
    Giver::new(Giving::Agent(id.into()), band, cost)
}

#[test]
fn a_higher_band_takes_the_memory_of_lower_ranked_givers() {
    let mut budget = budget_of((GIB, 0), vec![run("build", finishing(), 8 * GIB)]);
    assert_eq!(budget.claim(checking(), 6 * GIB), Ok(()));
    assert_eq!(displaced(budget), [Giving::Run("build".into())]);
    // As admission, a claim needs more than its cost left.
    let mut budget = budget_of((4 * GIB, 0), Vec::new());
    assert_eq!(budget.claim(checking(), 4 * GIB), Err(4 * GIB));
}

#[test]
fn work_of_one_band_never_takes_memory_from_running_work() {
    let mut budget = budget_of((GIB, 0), vec![run("build", checking(), 8 * GIB)]);
    assert_eq!(budget.claim(checking(), 6 * GIB), Err(GIB));
    assert_eq!(displaced(budget), []);
}

#[test]
fn work_that_does_not_fit_leaves_its_memory_to_lower_ranked_work() {
    let mut budget = budget_of((2 * GIB, 0), vec![run("build", finishing(), 4 * GIB)]);
    assert_eq!(budget.claim(checking(), 20 * GIB), Err(6 * GIB));
    assert_eq!(budget.claim(finishing(), GIB), Ok(()));
    assert_eq!(displaced(budget), []);
}

#[test]
fn of_one_band_the_giver_that_loses_least_goes_first() {
    // In stop order: the idle agent loses least.
    let givers = vec![
        agent("idle", finishing(), 2 * GIB),
        run("build", finishing(), 2 * GIB),
    ];
    let mut budget = budget_of((0, 0), givers);
    assert_eq!(budget.claim(checking(), GIB), Ok(()));
    assert_eq!(displaced(budget), [Giving::Agent("idle".into())]);
}

#[test]
fn a_higher_band_takes_back_what_a_lower_claim_left_placed() {
    // A schedule put the new launch first; it placed the started build.
    let started = band(Priority::NORMAL, Tier::Started);
    let new = band(Priority::NORMAL, Tier::New);
    let mut budget = budget_of((GIB, 0), vec![run("build", started, 4 * GIB)]);
    assert_eq!(budget.claim(new, 6 * GIB), Err(GIB));
    assert_eq!(budget.claim(finishing(), 4 * GIB), Ok(()));
    assert_eq!(displaced(budget), [Giving::Run("build".into())]);
}

#[test]
fn the_first_start_takes_back_what_a_lower_claim_left_placed() {
    // A lower claim that did not fit placed the idle agent first.
    let started = band(Priority::NORMAL, Tier::Started);
    let new = band(Priority::NORMAL, Tier::New);
    let mut budget = budget_of((GIB, 0), vec![agent("idle", started, 8 * GIB)]);
    assert_eq!(budget.claim(new, 20 * GIB), Err(GIB));
    // The first command, too large for all of it, takes it anyway.
    assert_eq!(budget.claim(finishing(), 10 * GIB), Err(GIB));
    budget.claim_all(finishing());
    assert_eq!(displaced(budget), [Giving::Agent("idle".into())]);
}

#[test]
fn only_eligible_swap_takes_a_paused_command() {
    assert!(swap_takes(4 * GIB, 6 * GIB));
    assert!(!swap_takes(8 * GIB, 6 * GIB), "too little room");
    assert!(!swap_takes(0, 0), "no eligible swap, and nothing reported");
    assert!(!swap_takes(0, 6 * GIB), "nothing reported yet");
    assert!(!swap_takes(GIB, 0), "no eligible swap");
}

fn hold(resident: u64) -> CommandHold {
    CommandHold {
        resident,
        pausable: true,
    }
}

#[test]
fn displaced_commands_pause_while_swap_has_room_and_stop_after() {
    let displaced = [
        run("build", finishing(), 6 * GIB),
        run("test", finishing(), 4 * GIB),
        run("lint", finishing(), GIB),
    ];
    let holds = HashMap::from([
        ("build".into(), hold(4 * GIB)),
        ("test".into(), hold(3 * GIB)),
        ("lint".into(), hold(GIB)),
    ]);
    // The build's pause leaves 2 GiB of the 6, too little for the test.
    let plan = give_back(&displaced, &holds, 6 * GIB, &[]);
    let ids = |ids: &[&str]| -> Vec<QueueEntryId> { ids.iter().map(|id| (*id).into()).collect() };
    assert_eq!(plan.pauses, ids(&["build", "lint"]));
    assert_eq!(stopped(&plan), ids(&["test"]));
    // Without eligible swap, every command stops.
    let plan = give_back(&displaced, &holds, 0, &[]);
    assert_eq!(stopped(&plan), ids(&["build", "test", "lint"]));
}

#[test]
fn a_command_that_cannot_pause_stops() {
    let displaced = [
        run("build", finishing(), 4 * GIB),
        run("gone", finishing(), GIB),
    ];
    let holds = HashMap::from([(
        "build".into(),
        CommandHold {
            resident: GIB,
            pausable: false,
        },
    )]);
    let plan = give_back(&displaced, &holds, 8 * GIB, &[]);
    assert!(plan.pauses.is_empty());
    assert_eq!(stopped(&plan), [QueueEntryId::from("build"), "gone".into()]);
}

fn stopped(plan: &GiveBack) -> Vec<QueueEntryId> {
    plan.stops.iter().map(|stop| stop.id.clone()).collect()
}

#[test]
fn a_stopped_command_names_the_first_claim_above_it_else_the_first() {
    let displaced = [run("build", finishing(), 4 * GIB)];
    let claimants = [
        (QueueEntryId::from("lint"), finishing()),
        (QueueEntryId::from("job"), checking()),
    ];
    let plan = give_back(&displaced, &HashMap::new(), 0, &claimants);
    let by = |plan: &GiveBack| {
        plan.stops
            .iter()
            .map(|stop| stop.by.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(by(&plan), [Some(QueueEntryId::from("job"))]);
    let level = [run("build", checking(), 4 * GIB)];
    let plan = give_back(&level, &HashMap::new(), 0, &claimants);
    assert_eq!(by(&plan), [Some(QueueEntryId::from("lint"))]);
    let plan = give_back(&displaced, &HashMap::new(), 0, &[]);
    assert_eq!(by(&plan), [None]);
}

#[test]
fn a_displaced_idle_agent_sleeps_for_the_claims_above_it() {
    let displaced = [agent("idle", finishing(), 2 * GIB)];
    let claimants = [
        (QueueEntryId::from("job"), checking()),
        (QueueEntryId::from("build"), finishing()),
    ];
    let plan = give_back(&displaced, &HashMap::new(), 0, &claimants);
    let expected = HashMap::from([("idle".into(), vec![QueueEntryId::from("job")])]);
    assert_eq!(plan.sleeps, expected);
    assert!(plan.pauses.is_empty() && plan.stops.is_empty());
}

#[test]
fn a_displacement_answers_only_to_claims_of_a_higher_band() {
    let claimants = [
        (QueueEntryId::from("job"), checking()),
        (QueueEntryId::from("build"), finishing()),
    ];
    assert_eq!(
        claimants_above(&claimants, finishing()),
        [QueueEntryId::from("job")]
    );
    assert!(claimants_above(&claimants, checking()).is_empty());
}

#[test]
fn reservations_past_what_is_free_count_against_the_givers() {
    // 9 GiB of the command's 10 GiB is yet to use, 8 GiB more than is free.
    let mut budget = budget_of((0, 8 * GIB), vec![run("build", finishing(), 10 * GIB)]);
    assert_eq!(budget.claim(checking(), 9 * GIB), Err(2 * GIB));
    assert_eq!(displaced(budget), []);
}

#[test]
fn free_memory_goes_to_waiting_work_before_any_giver_falls_out() {
    let mut budget = budget_of((4 * GIB, 0), vec![run("build", finishing(), 8 * GIB)]);
    assert_eq!(budget.claim(checking(), 3 * GIB), Ok(()));
    assert_eq!(displaced(budget), []);
    // Admission needs more than a claim's cost free, which taking all the
    // free memory leaves only once the giver falls out.
    let mut budget = budget_of((4 * GIB, 0), vec![run("build", finishing(), 8 * GIB)]);
    assert_eq!(budget.claim(checking(), 4 * GIB), Ok(()));
    assert_eq!(displaced(budget), [Giving::Run("build".into())]);
}

fn bands() -> impl proptest::strategy::Strategy<Value = Band> {
    use proptest::{prelude::*, sample::select};
    let tiers = select(vec![
        Tier::Conflicting,
        Tier::New,
        Tier::Started,
        Tier::Finishing,
        Tier::Checking,
    ]);
    let priorities = select(vec![Priority::LOW, Priority::NORMAL, Priority::URGENT]);
    prop_oneof![
        Just(Band::Unranked),
        (priorities, tiers).prop_map(|(priority, tier)| band(priority, tier)),
        Just(Band::First),
    ]
}

fn givers() -> impl proptest::strategy::Strategy<Value = Vec<Giver>> {
    use proptest::prelude::*;
    let giver = (bands(), 0..8u64, any::<bool>()).prop_map(|(band, cost, idle)| (band, cost, idle));
    proptest::collection::vec(giver, 0..6).prop_map(|givers| {
        (givers.into_iter().enumerate())
            .map(|(at, (band, cost, idle))| {
                let id = at.to_string();
                match idle {
                    true => agent(&id, band, cost * GIB),
                    false => run(&id, band, cost * GIB),
                }
            })
            .collect()
    })
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A giver falls out only for a claim of a higher band, whatever
    /// overrun the running work had, and what the claims and the givers
    /// that stay hold never passes the budget.
    #[test]
    fn only_a_higher_band_displaces_and_the_budget_holds(
        free in 0..8u64,
        deficit in 0..8u64,
        givers in givers(),
        claims in proptest::collection::vec((bands(), 0..8u64), 0..6),
    ) {
        let mut budget = budget_of((free * GIB, deficit * GIB), givers.clone());
        let granted: Vec<(Band, u64)> = (claims.into_iter())
            .filter(|(band, cost)| budget.claim(*band, cost * GIB).is_ok())
            .map(|(band, cost)| (band, cost * GIB))
            .collect();
        let displaced = displaced(budget);
        let kept = (givers.iter())
            .filter(|giver| !displaced.contains(&giver.work))
            .map(|giver| giver.cost.highest());
        let used = (granted.iter().map(|(_, cost)| *cost)).chain(kept).sum::<u64>();
        let held: u64 = givers.iter().map(|giver| giver.cost.highest()).sum();
        proptest::prop_assert!(used <= free * GIB + held);
        for gone in givers.iter().filter(|giver| displaced.contains(&giver.work)) {
            proptest::prop_assert!(
                granted.iter().any(|(band, _)| *band > gone.band),
                "{gone:?} fell out without a higher claim in {granted:?}"
            );
        }
    }
}

#[test]
fn a_won_claim_displaces_only_what_it_takes_back() {
    let low = band(Priority::LOW, Tier::New);
    let urgent = band(Priority::URGENT, Tier::New);
    let gib = 1 << 30;
    let beside_an_agent = budget_of((2 * gib, 0), vec![agent("idle", low, 4 * gib)]);
    assert_eq!(
        beside_an_agent.claim_displaces((urgent, (gib).into()), None, false),
        Ok(false)
    );
    assert_eq!(
        beside_an_agent.claim_displaces((urgent, (4 * gib).into()), None, false),
        Ok(true)
    );
    // The idle machine's exception still takes back what it needs.
    assert_eq!(
        beside_an_agent.claim_displaces((urgent, (4 * gib).into()), None, true),
        Ok(true)
    );
    assert_eq!(
        beside_an_agent.claim_displaces((urgent, (8 * gib).into()), None, true),
        Ok(true)
    );
    assert!(
        beside_an_agent
            .claim_displaces((urgent, (8 * gib).into()), None, false)
            .is_err()
    );
    let empty = budget_of((2 * gib, 0), Vec::new());
    assert_eq!(
        empty.claim_displaces((urgent, (4 * gib).into()), None, true),
        Ok(false)
    );
}

const MINUTE: Duration = Duration::from_secs(60);

/// A command of `finishing` holding 8 GiB, predicted to end in `ends_in`.
fn ending(ends_in: Duration) -> Giver {
    Giver {
        ends_in: Some(ends_in),
        ..run("build", finishing(), 8 * GIB)
    }
}

#[test]
fn a_run_near_its_end_is_not_paused_for_longer_work() {
    let mut budget = budget_of((GIB, 0), vec![ending(MINUTE)]);
    budget.guard(Some(10 * MINUTE));

    assert_eq!(budget.claim(checking(), 6 * GIB), Err(GIB));
    assert_eq!(displaced(budget), []);
}

#[test]
fn a_run_far_from_its_end_gives_way_to_shorter_work() {
    let mut budget = budget_of((GIB, 0), vec![ending(30 * MINUTE)]);
    budget.guard(Some(10 * MINUTE));

    assert_eq!(budget.claim(checking(), 6 * GIB), Ok(()));
    assert_eq!(displaced(budget), [Giving::Run("build".into())]);
}

#[test]
fn an_agent_never_pauses_a_run_whose_end_is_predicted() {
    let mut budget = budget_of((GIB, 0), vec![ending(30 * MINUTE)]);
    budget.guard(None);

    assert_eq!(budget.claim(checking(), 6 * GIB), Err(GIB));
    let mut unknown = budget_of((GIB, 0), vec![run("build", finishing(), 8 * GIB)]);
    unknown.guard(None);
    assert_eq!(
        unknown.claim(checking(), 6 * GIB),
        Ok(()),
        "its end is unknown"
    );
}

#[test]
fn a_run_too_young_to_have_shown_its_size_is_never_paused() {
    let young = Giver {
        settling: true,
        ..run("build", finishing(), 8 * GIB)
    };
    let mut budget = budget_of((GIB, 0), vec![young]);
    budget.guard(Some(10 * MINUTE));

    assert_eq!(budget.claim(checking(), 6 * GIB), Err(GIB));
    assert_eq!(displaced(budget), []);
}

#[test]
fn a_guarded_run_keeps_its_memory_from_every_later_claim() {
    let near = Giver {
        ends_in: Some(MINUTE),
        ..run("build", band(Priority::LOW, Tier::New), 8 * GIB)
    };
    let mut budget = budget_of((GIB, 0), vec![near]);
    assert_eq!(budget.claim(finishing(), GIB / 2), Ok(()));
    budget.guard(Some(10 * MINUTE));

    assert_eq!(budget.claim(checking(), 6 * GIB), Err(GIB / 2));
    assert_eq!(displaced(budget), []);
}

#[test]
fn a_claim_that_does_not_fit_leaves_the_runs_it_kept_to_later_claims() {
    // An agent's claim keeps the run due in 30 minutes but does not fit;
    // a 10-minute build after it takes the run's memory.
    let mut budget = budget_of((GIB, 0), vec![ending(30 * MINUTE)]);

    assert_eq!(budget.claim_guarded(checking(), 20 * GIB, None), Err(GIB));
    assert_eq!(
        budget.claim_guarded(checking(), 6 * GIB, Some(10 * MINUTE)),
        Ok(())
    );
    assert_eq!(displaced(budget), [Giving::Run("build".into())]);
}

#[test]
fn a_won_claim_that_swaps_which_giver_falls_out_displaces() {
    let (low, between, normal, urgent) = (
        band(Priority::LOW, Tier::New),
        band(Priority::LOW, Tier::Checking),
        band(Priority::NORMAL, Tier::New),
        band(Priority::URGENT, Tier::New),
    );
    let givers = vec![run("large", normal, 4 * GIB), run("small", low, GIB)];
    let mut budget = budget_of((2 * GIB, 0), givers);
    assert_eq!(budget.claim(between, 2 * GIB), Ok(()));
    assert_eq!(displaced(budget.clone()), vec![Giving::Run("small".into())]);
    assert_eq!(
        budget.claim_displaces((urgent, (2 * GIB).into()), None, false),
        Ok(true)
    );
}

/// Two commands each holding 1 GiB, beside an unused 6 GiB margin, pool
/// their margins into about 8.5 GiB. One alone releases only 2.5 GiB of
/// that, but both together release all of it: with 1 GiB free, a
/// higher-ranked 9 GiB claim fits once both give their memory back.
#[test]
fn givers_together_release_all_their_margins_free_of_the_pool() {
    let with_margin = |id| Giver {
        margin: 6 * GIB,
        ..run(id, finishing(), GIB)
    };
    let pool = crate::capacity::pooled_margin([6 * GIB, 6 * GIB]);
    let budget = || budget_of((GIB, 0), vec![with_margin("a"), with_margin("b")]).pooled(pool);

    let mut both = budget();
    assert_eq!(both.claim(checking(), 9 * GIB), Ok(()));
    assert_eq!(displaced(both).len(), 2);

    // A claim that one giver's release meets displaces only that one.
    let mut one = budget();
    assert_eq!(one.claim(checking(), 4 * GIB), Ok(()));
    assert_eq!(displaced(one).len(), 1);

    // What every giver keeps leaves the free memory alone.
    assert_eq!(budget().kept_free(), i128::from(GIB));
}

/// A lower-ranked command holds 1 GiB beside an unused 6 GiB margin, the
/// running builds' whole pool. A claim of 3 GiB beside a 6 GiB margin that
/// displaces it holds the pool alone once that command gives its memory
/// back, so it needs its whole 9 GiB: 2 GiB free leaves it short, and 3 GiB
/// lets it start in that command's place.
#[test]
fn a_claim_that_displaces_a_giver_reserves_its_margin_beside_what_stays() {
    let giver = Giver {
        margin: 6 * GIB,
        ..run("build", finishing(), GIB)
    };
    let budget = |free| budget_of((free, 0), vec![giver.clone()]).pooled(6 * GIB);
    let cost = Cost {
        central: flat(3 * GIB),
        margin: 6 * GIB,
    };

    assert_eq!(
        budget(2 * GIB).claim(checking(), cost.clone()),
        Err(9 * GIB)
    );

    let mut fits = budget(3 * GIB);
    assert_eq!(fits.claim(checking(), cost), Ok(()));
    assert_eq!(displaced(fits), [Giving::Run("build".into())]);
}

/// Two claims of 3 GiB beside 6 GiB margins pool them, as running builds'
/// margins do: together they need 3 + 3 + 8.49 GiB, so 14 GiB free leaves
/// the second short, and 15 GiB starts both.
#[test]
fn claims_of_one_pass_pool_their_margins() {
    let cost = Cost {
        central: flat(3 * GIB),
        margin: 6 * GIB,
    };
    let both = |free| {
        let mut budget = budget_of((free, 0), Vec::new()).pooled(0);
        budget.claim(checking(), cost.clone()).is_ok()
            && budget.claim(checking(), cost.clone()).is_ok()
    };
    assert!(!both(14 * GIB));
    assert!(both(15 * GIB));
}

fn curve(steps: &[u64], after: u64) -> Profile {
    Profile::new(steps.iter().map(|gib| gib * GIB).collect(), after * GIB)
}

/// A budget of `free` memory, where the running work's curves leave
/// `relief` beyond its reservations and claims may run past what is left
/// by `allowance`.
fn budget_over_time(free: u64, relief: Profile, allowance: Overrun) -> Budget {
    let room = BudgetRoom {
        free,
        relief,
        allowance,
        ..BudgetRoom::default()
    };
    Budget::new(&room, Vec::new())
}

#[test]
fn a_build_fits_where_a_running_builds_curve_falls_before_its_own_peak() {
    // A running build holds 10 GiB more for a minute, then ends.
    let relief = curve(&[0; 6], 10);
    let mut budget = budget_over_time(4 * GIB, relief.clone(), Overrun::default());
    // The waiting build needs 2 GiB at first and 12 GiB once the other ended.
    assert_eq!(budget.claim(checking(), curve(&[2; 6], 12)), Ok(()));
    let mut peaks = budget_over_time(4 * GIB, relief, Overrun::default());
    assert_eq!(peaks.claim(checking(), 12 * GIB), Err(4 * GIB));
}

#[test]
fn what_is_kept_free_counts_running_work_at_one_number() {
    // A running build counted at 10 GiB holds only 2 GiB in its test tail,
    // and nothing once it ends; nothing else is free.
    let relief = curve(&[8; 6], 10);
    let budget = budget_over_time(0, relief, Overrun::default());
    assert_eq!(budget.kept_free(), 0);
}

#[test]
fn a_claim_runs_past_what_is_left_only_within_the_allowance() {
    let allowance = Overrun {
        bytes: 2 * GIB,
        steps: 3,
    };
    let briefly = curve(&[1, 5, 5, 5, 1], 1);
    assert_eq!(
        budget_over_time(4 * GIB, Profile::default(), allowance).claim(checking(), briefly.clone()),
        Ok(())
    );
    let too_long = curve(&[1, 5, 5, 5, 5, 1], 1);
    assert_eq!(
        budget_over_time(4 * GIB, Profile::default(), allowance)
            .claim(checking(), too_long.clone()),
        Err(4 * GIB)
    );
    let too_far = curve(&[1, 6, 1], 1);
    assert_eq!(
        budget_over_time(4 * GIB, Profile::default(), allowance).claim(checking(), too_far.clone()),
        Err(4 * GIB)
    );
    let for_good = curve(&[1], 5);
    assert_eq!(
        budget_over_time(4 * GIB, Profile::default(), allowance)
            .claim(checking(), for_good.clone()),
        Err(4 * GIB)
    );
    let without = Overrun::default();
    assert_eq!(
        budget_over_time(4 * GIB, Profile::default(), without).claim(checking(), briefly.clone()),
        Err(4 * GIB)
    );
}

fn profiles() -> impl proptest::strategy::Strategy<Value = Profile> {
    use proptest::prelude::*;
    (proptest::collection::vec(0..8u64, 0..6), 0..8u64)
        .prop_map(|(steps, after)| curve(&steps, after))
}

/// The bands claimed, the givers that fall out and what is left beside the
/// running work as `budget` takes each of `claims`.
fn outcome(mut budget: Budget, claims: &[(Band, Profile)]) -> (Vec<bool>, i128, Vec<Giving>) {
    let granted = (claims.iter())
        .map(|(band, cost)| budget.claim(*band, cost.clone()).is_ok())
        .collect();
    (granted, budget.kept_free(), displaced(budget))
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A curve that holds the same in every step decides as the flat
    /// count it holds does.
    #[test]
    fn a_flat_curve_decides_as_its_flat_count(
        free in 0..8u64,
        deficit in 0..8u64,
        givers in givers(),
        claims in proptest::collection::vec((bands(), 0..8u64, 0..6usize), 0..6),
    ) {
        let flat_claims: Vec<(Band, Profile)> = (claims.iter())
            .map(|(band, cost, _)| (*band, flat(cost * GIB)))
            .collect();
        let stepped: Vec<(Band, Profile)> = (claims.iter())
            .map(|(band, cost, steps)| (*band, curve(&vec![*cost; *steps], *cost)))
            .collect();
        let room = (free * GIB, deficit * GIB);
        proptest::prop_assert_eq!(
            outcome(budget_of(room, givers.clone()), &flat_claims),
            outcome(budget_of(room, givers), &stepped)
        );
    }

    /// More running or waiting work never lets a claim fit that did not.
    #[test]
    fn more_work_never_makes_a_claim_fit(
        free in 0..16u64,
        relief in profiles(),
        more in profiles(),
        claim in profiles(),
    ) {
        let room = |relief: Profile| budget_over_time(free * GIB, relief, Overrun::default());
        let alone = room(relief.clone()).claim(checking(), claim.clone()).is_ok();
        let mut beside_waiting = room(relief.clone());
        let _ = beside_waiting.claim(checking(), more.clone());
        let beside_waiting = beside_waiting.claim(checking(), claim.clone()).is_ok();
        let less_relief = relief.map(|bytes| bytes.saturating_sub(more.highest()));
        let beside_running = room(less_relief).claim(checking(), claim.clone()).is_ok();
        proptest::prop_assert!(alone || !beside_waiting, "fit only beside {more:?}");
        proptest::prop_assert!(alone || !beside_running, "fit only beside less relief");
    }

    /// What the granted claims hold in any step stays below the room.
    #[test]
    fn granted_claims_stay_within_the_room_in_every_step(
        free in 0..16u64,
        relief in profiles(),
        claims in proptest::collection::vec(profiles(), 0..6),
    ) {
        let mut budget = budget_over_time(free * GIB, relief.clone(), Overrun::default());
        let granted: Vec<&Profile> = (claims.iter())
            .filter(|claim| budget.claim(checking(), (*claim).clone()).is_ok())
            .collect();
        for step in 0..8 {
            let held: u64 = granted.iter().map(|claim| claim.at(step)).sum();
            proptest::prop_assert!(
                held < free * GIB + relief.at(step) || granted.is_empty(),
                "{held} in step {step} of {granted:?}"
            );
        }
    }
}

#[test]
fn only_a_build_s_claim_draws_on_the_bytes_only_builds_may_claim() {
    let room = BudgetRoom {
        free: GIB,
        builds_only: 4 * GIB,
        ..BudgetRoom::default()
    };
    let new = band(Priority::NORMAL, Tier::New);
    let mut budget = Budget::new(&room, Vec::new());
    let build = Cost {
        central: flat(3 * GIB),
        margin: GIB,
    };

    assert!(budget.claim_guarded(new, 2 * GIB, None).is_err());
    assert_eq!(budget.claim_build_guarded(new, build, None), Ok(()));
    assert_eq!(
        budget.builds_only(),
        0,
        "the build's margin drew on them too"
    );
    assert!(budget.claim_build_guarded(new, 2 * GIB, None).is_err());
    assert_eq!(budget.builds_only(), 0);
}

#[test]
fn a_build_s_claim_leaves_a_shortfall_from_before_to_what_is_left() {
    let room = BudgetRoom {
        free: GIB,
        builds_only: 4 * GIB,
        ..BudgetRoom::default()
    };
    let new = band(Priority::NORMAL, Tier::New);
    let mut budget = Budget::new(&room, Vec::new());
    budget.left.sub(&Profile::new(vec![3 * GIB], 0));

    assert!(budget.claim_build_guarded(new, 8 * GIB, None).is_err());
    assert_eq!(
        budget.builds_only(),
        4 * GIB,
        "a claim that failed drew none"
    );
    assert_eq!(budget.claim_build_guarded(new, GIB, None), Ok(()));
    assert_eq!(budget.builds_only(), 3 * GIB);
    assert!(budget.claim_guarded(new, GIB / 2, None).is_err());
}

/// #5534: Shoal paused doctest, which holds the build directory lock, and
/// admitted lint, which blocks on it. Doctest's resume ranks with lint, as
/// its holder, and takes lint's memory, which serves nothing meanwhile.
#[test]
fn a_paused_holder_s_resume_takes_the_memory_of_the_command_blocked_on_it() {
    use crate::queue::givers::yielded;
    let normal = band(Priority::NORMAL, Tier::New);
    // Lint only just started, and is predicted to end before doctest would.
    let lint = Giver {
        settling: true,
        ends_in: Some(Duration::from_secs(30)),
        ..run("lint", normal, 4 * GIB)
    };
    let doctest = Some(Duration::from_secs(120));
    let mut held = budget_of((2 * GIB, 0), vec![lint.clone()]);
    assert!(held.claim_guarded(normal, 5 * GIB, doctest).is_err());
    let mut freed = budget_of((2 * GIB, 0), vec![yielded(lint)]);
    assert_eq!(freed.claim_guarded(normal, 5 * GIB, doctest), Ok(()));
    assert_eq!(displaced(freed), [Giving::Run("lint".into())]);
}
