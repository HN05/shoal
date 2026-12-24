use std::{slice::from_ref, time::Duration};

use proptest::prelude::*;
use shoal_protocol::{priority::Priority, rank::Tier};

use super::{
    growth::{Coverage, Growths, Held},
    response::Responses,
    *,
};

mod machine;

const NORMAL: Band = Band::Ranked {
    priority: Priority::NORMAL,
    tier: Tier::New,
};

const CHECKING: Band = Band::Ranked {
    priority: Priority::NORMAL,
    tier: Tier::Checking,
};

/// 16 units of memory and 8 cores, with nothing in use.
fn machine() -> Machine {
    Machine {
        in_use: 0,
        freeing: 0,
        start_below: 16,
        limit: 16,
        others: 0,
        free_swap: 0,
        swaps_in_time: 0,
        pause_frees: ALL_FREED,
        busy: 0,
        may_keep_busy: 8 * ONE_CORE,
        settling: false,
        response_known: true,
    }
}

fn build(id: &str, stand: Stand, growth: u64) -> Build {
    Build {
        id: id.to_owned().into(),
        band: NORMAL,
        stand,
        before: Before::New,
        growth: Some(growth),
        to_show: None,
    }
}

fn running(id: &str, holds: u64, growth: u64) -> Build {
    let stand = Stand::Running {
        holds,
        tokens: Tokens::None,
        stalled: false,
    };
    build(id, stand, growth)
}

fn frozen(id: &str, resident: u64, swapped: u64) -> Build {
    let stand = Stand::Frozen {
        resident,
        swapped,
        too_long: false,
    };
    build(id, stand, 0)
}

fn frozen_too_long(id: &str) -> Build {
    let stand = Stand::Frozen {
        resident: 2,
        swapped: 0,
        too_long: true,
    };
    build(id, stand, 0)
}

fn waiting(id: &str, growth: u64) -> Build {
    build(id, Stand::Waiting, growth)
}

fn stopped(id: &str, held: u64) -> Build {
    Build {
        before: Before::Stopped { held },
        ..waiting(id, 1)
    }
}

fn using(builds: &[Build]) -> Machine {
    let in_use = builds.iter().map(Build::resident).sum();
    Machine {
        in_use,
        ..machine()
    }
}

fn start(id: &str) -> Action {
    Action::Start(id.to_owned().into())
}

fn stop(id: &str) -> Action {
    Action::Stop(id.to_owned().into())
}

fn freeze(id: &str) -> Action {
    Action::Freeze(id.to_owned().into())
}

fn thaw(id: &str) -> Action {
    Action::Thaw(id.to_owned().into())
}

fn actions(machine: &Machine, builds: &[Build]) -> Vec<Action> {
    decide(machine, builds).actions
}

fn held(decision: &Decision, id: &str) -> Option<Hold> {
    decision.held.get(id).copied()
}

#[test]
fn a_build_starts_beside_others_while_their_growth_leaves_room() {
    let builds = [running("a", 6, 3), waiting("b", 4)];
    assert_eq!(actions(&using(&builds), &builds), [start("b")]);

    let builds = [running("a", 6, 8), waiting("b", 8)];
    let decision = decide(&using(&builds), &builds);
    assert_eq!(decision.actions, []);
    let hold = Hold::Memory {
        needs: 16,
        left: 10,
    };
    assert_eq!(held(&decision, "b"), Some(hold));
}

/// `build`, whose use of `cores` no reading shows yet.
fn fresh(cores: u64, build: Build) -> Build {
    Build {
        to_show: Some(cores * ONE_CORE),
        ..build
    }
}

#[test]
fn builds_start_together_while_all_they_grow_by_fits() {
    let builds = ["a", "b", "c"].map(|id| fresh(1, waiting(id, 6)));
    let decision = decide(&machine(), &builds);
    assert_eq!(decision.actions, [start("a"), start("b")]);
    let hold = Hold::Memory {
        needs: 18,
        left: 16,
    };
    assert_eq!(held(&decision, "c"), Some(hold));

    let started = [
        fresh(1, running("a", 1, 5)),
        fresh(1, running("b", 0, 6)),
        fresh(1, waiting("c", 6)),
    ];
    assert_eq!(actions(&using(&started), &started), []);
}

#[test]
fn a_build_that_just_started_counts_at_the_cores_its_runs_used() {
    let builds = ["a", "b", "c"].map(|id| fresh(4, waiting(id, 1)));
    let decision = decide(&machine(), &builds);
    assert_eq!(decision.actions, [start("a"), start("b")]);
    assert_eq!(held(&decision, "c"), Some(Hold::Cpu));
}

#[test]
fn nothing_starts_while_an_action_has_yet_to_show() {
    let builds = [waiting("a", 1), waiting("b", 1)];
    let settling = Machine {
        settling: true,
        ..machine()
    };
    let decision = decide(&settling, &builds);
    assert_eq!(decision.actions, []);
    assert_eq!(held(&decision, "a"), Some(Hold::Settling));
}

#[test]
fn runs_use_their_average_cores_from_their_start() {
    let step = Duration::from_secs(5);
    let runs = [
        (step, vec![Some(1000), Some(3000), Some(9000)]),
        // Nothing read its second step, whose time counts all the same.
        (step, vec![Some(4000), None, Some(9000)]),
    ];
    assert_eq!(cpu::from_start(step * 2, runs), Some(3000));
    assert_eq!(cpu::from_start(step, [(step, Vec::new())]), None);
}

#[test]
fn without_a_measured_response_or_growth_a_build_starts_only_alone() {
    let unmeasured = Machine {
        response_known: false,
        ..machine()
    };
    assert_eq!(actions(&unmeasured, &[waiting("a", 1)]), [start("a")]);
    let beside = [running("a", 1, 1), waiting("b", 1)];
    assert_eq!(actions(&unmeasured, &beside), []);

    let unknown = |id| Build {
        growth: None,
        ..waiting(id, 0)
    };
    assert_eq!(actions(&machine(), &[unknown("a")]), [start("a")]);
    assert_eq!(actions(&machine(), &[running("a", 1, 1), unknown("b")]), []);
}

#[test]
fn a_build_waits_for_a_core_unless_lower_ranked_work_runs() {
    let busy = |builds: &[Build]| Machine {
        busy: 7 * ONE_CORE + 1,
        ..using(builds)
    };
    let builds = [running("a", 1, 1), waiting("b", 1)];
    let decision = decide(&busy(&builds), &builds);
    assert_eq!(decision.actions, []);
    assert_eq!(held(&decision, "b"), Some(Hold::Cpu));

    let urgent = Build {
        band: CHECKING,
        ..waiting("b", 1)
    };
    let builds = [running("a", 1, 1), urgent, running("c", 1, 1)];
    assert_eq!(actions(&busy(&builds), &builds), [start("b")]);
}

#[test]
fn growth_past_the_room_withholds_tokens_and_then_freezes_the_last() {
    let with = |tokens| Build {
        stand: Stand::Running {
            holds: 5,
            tokens,
            stalled: false,
        },
        ..running("b", 5, 8)
    };
    let builds = [
        running("a", 5, 4),
        with(Tokens::Granted { jobs: 2 }),
        running("c", 1, 0),
    ];
    let withhold = Action::WithholdTokens("b".to_owned().into());
    assert_eq!(actions(&using(&builds), &builds), [withhold]);

    let builds = [running("a", 5, 7), running("b", 5, 7)];
    assert_eq!(actions(&using(&builds), &builds), [freeze("b")]);
    let builds = [running("a", 10, 7)];
    assert_eq!(actions(&using(&builds), &builds), []);
}

#[test]
fn tokens_return_once_what_the_jobs_held_and_their_growth_fit() {
    let withheld = |held| Build {
        stand: Stand::Running {
            holds: 5,
            tokens: Tokens::Withheld { jobs: 4, held },
            stalled: false,
        },
        ..running("b", 5, 8)
    };
    let after = |first, held| {
        let builds = [running("a", first, 1), withheld(held)];
        actions(&using(&builds), &builds)
    };
    let returned = Action::ReturnTokens("b".to_owned().into());
    assert_eq!(after(1, 6), [returned]);
    assert_eq!(after(1, 7), []);
    assert_eq!(after(4, 5), []);
}

#[test]
fn past_the_limit_the_last_give_way_to_swap_and_stop_only_where_it_falls_short() {
    let builds = [running("a", 8, 1), running("b", 7, 1), running("c", 3, 1)];
    let with_swap = |bytes| Machine {
        free_swap: bytes,
        swaps_in_time: bytes,
        ..using(&builds)
    };
    let swap = Action::Swap("c".to_owned().into(), 2);
    assert_eq!(actions(&with_swap(2), &builds), [freeze("c"), swap]);
    assert_eq!(actions(&with_swap(1), &builds), [stop("c")]);

    // A pause of c frees 1 of its 3, and of b the 1 still missing.
    let third = Machine {
        pause_frees: 334,
        ..with_swap(2)
    };
    let swap = |id: &str| Action::Swap(id.to_owned().into(), 1);
    let both = [freeze("c"), swap("c"), freeze("b"), swap("b")];
    assert_eq!(actions(&third, &builds), both);
    let nothing = Machine {
        pause_frees: 0,
        ..with_swap(2)
    };
    assert_eq!(actions(&nothing, &builds), [stop("c")]);

    let freeing = Machine {
        freeing: 4,
        ..using(&builds)
    };
    assert_eq!(actions(&freeing, &builds), []);
}

#[test]
fn a_swapped_out_build_stops_only_where_the_ram_of_the_others_falls_short() {
    let stand = Stand::Frozen {
        resident: 0,
        swapped: 4,
        too_long: false,
    };
    let builds = |first| {
        [
            running("a", first, 1),
            running("b", 8, 1),
            build("c", stand, 1),
        ]
    };
    assert_eq!(actions(&using(&builds(10)), &builds(10)), [stop("b")]);
    let both = [stop("b"), stop("c")];
    assert_eq!(actions(&using(&builds(17)), &builds(17)), both);

    // Swap takes what the first holds past the limit, unless it waits for a
    // lock the swapped-out build may hold.
    let over = |stalled| {
        let stand_of_first = Stand::Running {
            holds: 17,
            tokens: Tokens::None,
            stalled,
        };
        let builds = [build("a", stand_of_first, 1), build("c", stand, 1)];
        let with_swap = Machine {
            free_swap: 100,
            ..using(&builds)
        };
        actions(&with_swap, &builds)
    };
    assert_eq!(over(false), []);
    assert_eq!(over(true), [stop("c")]);
}

#[test]
fn the_first_never_stops_and_fails_only_where_it_is_too_large_alone() {
    let builds = [running("a", 17, 1), waiting("b", 1)];
    let too_large = Action::FailTooLarge("a".to_owned().into());
    assert_eq!(actions(&using(&builds), &builds), [too_large]);

    let beside_agents = Machine {
        in_use: 17,
        others: 7,
        ..machine()
    };
    let builds = [running("a", 10, 1)];
    assert_eq!(actions(&beside_agents, &builds), [Action::FreeOutside]);

    let swapping = Machine {
        free_swap: 1,
        ..beside_agents
    };
    assert_eq!(actions(&swapping, &builds), []);
}

#[test]
fn a_stopped_build_starts_again_once_what_it_held_fits_or_alone() {
    let builds = [running("a", 5, 1), stopped("b", 11)];
    assert_eq!(actions(&using(&builds), &builds), []);
    let builds = [running("a", 5, 1), stopped("b", 10)];
    assert_eq!(actions(&using(&builds), &builds), [start("b")]);
    assert_eq!(actions(&machine(), &[stopped("b", 20)]), [start("b")]);
}

#[test]
fn a_restarted_build_keeps_the_room_it_held_before() {
    let restarted = Build {
        before: Before::Stopped { held: 12 },
        ..running("a", 2, 1)
    };
    let builds = [restarted.clone(), stopped("b", 5)];
    let decision = decide(&using(&builds), &builds);
    let hold = Hold::Memory {
        needs: 15,
        left: 14,
    };
    assert_eq!(held(&decision, "b"), Some(hold));
    let builds = [restarted, stopped("b", 4)];
    assert_eq!(actions(&using(&builds), &builds), [start("b")]);
}

#[test]
fn memory_outside_shoal_fails_no_build_that_fits_the_machine() {
    let outside = |in_use| Machine {
        in_use,
        ..machine()
    };
    let small = [running("a", 2, 1), waiting("b", 1)];
    assert_eq!(actions(&outside(17), &small), []);

    let killed = Build {
        before: Before::Killed { held: 12 },
        ..waiting("a", 1)
    };
    let builds = [killed.clone(), waiting("b", 1)];
    let decision = decide(&outside(6), &builds);
    let hold = Hold::Memory {
        needs: 12,
        left: 10,
    };
    assert_eq!(decision.actions, [start("b")]);
    assert_eq!(held(&decision, "a"), Some(hold));

    // Nor would the end of the agents leave it the room.
    let beside_agents = Machine {
        others: 1,
        ..outside(6)
    };
    assert_eq!(actions(&beside_agents, &builds), [start("b")]);

    // Its stop would not leave the first the room either.
    let builds = [killed, running("b", 1, 1)];
    assert_eq!(actions(&outside(7), &builds), []);
}

#[test]
fn a_killed_build_gets_the_room_it_held_or_fails() {
    let killed = |held| {
        let first = Build {
            before: Before::Killed { held },
            ..waiting("a", 1)
        };
        [first, waiting("b", 1)]
    };
    let too_large = Action::FailTooLarge("a".to_owned().into());
    let beside_agents = Machine {
        in_use: 4,
        others: 4,
        ..machine()
    };
    assert_eq!(actions(&machine(), &killed(16)), [start("a")]);
    assert_eq!(actions(&machine(), &killed(17)), from_ref(&too_large));
    assert_eq!(actions(&beside_agents, &killed(12)), [start("a")]);
    assert_eq!(actions(&beside_agents, &killed(13)), [Action::FreeOutside]);
    assert_eq!(actions(&beside_agents, &killed(17)), [too_large]);

    // The frozen build keeps its swap until it stops.
    let stand = Stand::Frozen {
        resident: 0,
        swapped: 4,
        too_long: false,
    };
    let beside_frozen = |held| {
        let [first, _] = killed(held);
        [first, build("b", stand, 1)]
    };
    assert_eq!(actions(&machine(), &beside_frozen(16)), [start("a")]);
    assert_eq!(actions(&machine(), &beside_frozen(17)), [stop("b")]);
}

#[test]
fn work_behind_gives_way_to_the_first_and_to_a_higher_band() {
    let first = stopped("a", 10);
    let builds = [first.clone(), running("b", 4, 0), running("c", 4, 0)];
    assert_eq!(actions(&using(&builds), &builds), [stop("c")]);

    let same_band = [running("x", 1, 0), first.clone(), running("b", 7, 0)];
    assert_eq!(actions(&using(&same_band), &same_band), []);
    let urgent = Build {
        band: CHECKING,
        ..first
    };
    let higher = [running("x", 1, 0), urgent, running("b", 7, 0)];
    assert_eq!(actions(&using(&higher), &higher), [stop("b")]);
}

#[test]
fn a_build_frozen_for_too_long_stops_unless_it_is_the_first() {
    let builds = [running("a", 12, 1), frozen_too_long("b"), frozen("c", 1, 1)];
    assert_eq!(actions(&using(&builds), &builds), [stop("b")]);
    // It stops however far memory is past the limit, or while an action has
    // yet to show.
    let past = Machine {
        in_use: 20,
        settling: true,
        ..machine()
    };
    assert_eq!(actions(&past, &builds), [stop("b")]);

    let builds = [frozen_too_long("a"), running("b", 2, 1)];
    assert_eq!(actions(&using(&builds), &builds), [thaw("a")]);
}

#[test]
fn frozen_work_goes_on_or_stops_while_the_first_stalls() {
    let stalled = Build {
        stand: Stand::Running {
            holds: 5,
            tokens: Tokens::None,
            stalled: true,
        },
        ..running("a", 5, 0)
    };
    let builds = [stalled.clone(), frozen("b", 5, 6)];
    assert_eq!(actions(&using(&builds), &builds), [thaw("b")]);
    let builds = [stalled, frozen("b", 5, 7)];
    assert_eq!(actions(&using(&builds), &builds), [stop("b")]);
}

#[test]
fn growth_counts_the_most_a_run_reaches_within_the_response() {
    let step = Duration::from_secs(5);
    let run = Held {
        step,
        memory: &[1, 2, 9, 3, 4],
    };
    let growths = Growths::within(step, [run]);
    let all = Coverage::default();
    assert_eq!(growths.from_start(all), Some(2));
    assert_eq!(growths.later(all), Some(7));
    assert_eq!(Growths::within(step * 2, [run]).from_start(all), Some(9));
    assert_eq!(Growths::default().later(all), None);
}

#[test]
fn calm_that_holds_work_lowers_the_coverage_and_lost_work_restores_it() {
    let run = Held {
        step: Duration::from_secs(5),
        memory: &[0, 1, 3, 6],
    };
    let growths = Growths::within(Duration::from_secs(5), [run]);
    let mut coverage = Coverage::default();
    assert_eq!(growths.later(coverage), Some(3));
    coverage.held_in_calm(4);
    assert_eq!(growths.later(coverage), Some(2));
    coverage.held_in_calm(4);
    assert_eq!(growths.later(coverage), Some(1));
    coverage.lost_work();
    assert_eq!(growths.later(coverage), Some(3));
}

#[test]
fn calm_approaches_the_coverage_that_last_lost_work_until_it_is_forgotten() {
    let after = |calm: usize| {
        let mut coverage = Coverage::default();
        coverage.held_in_calm(1000);
        coverage.lost_work();
        coverage.lost_work();
        (0..calm).for_each(|_| coverage.held_in_calm(1000));
        coverage.share()
    };
    assert_eq!(after(0), 1.0);
    assert_eq!(after(1), 0.75);
    assert!((0.49..0.5).contains(&after(10)), "{}", after(10));
    assert!(after(600) < 0.01, "{}", after(600));
}

#[test]
fn the_slowest_kept_response_counts() {
    let mut responses = Responses::default();
    assert_eq!(responses.slowest(), None);
    responses.record(Duration::from_secs(9));
    responses.record(Duration::from_secs(2));
    assert_eq!(responses.slowest(), Some(Duration::from_secs(9)));
    (0..40).for_each(|_| responses.record(Duration::from_secs(2)));
    assert_eq!(responses.slowest(), Some(Duration::from_secs(2)));
}

#[test]
fn a_run_stalls_once_it_idles_past_the_response_and_its_earlier_runs() {
    let seconds = Duration::from_secs;
    let earlier = stall::longest_idle(seconds(5), [500, 0, 3, 9, 10, 0].map(Some));
    assert_eq!(earlier, seconds(15));
    let unread = stall::longest_idle(seconds(5), [Some(0), None, Some(0)]);
    assert_eq!(unread, seconds(5));
    assert!(!stall::stalled(seconds(15), seconds(5), Some(earlier)));
    assert!(stall::stalled(seconds(16), seconds(5), Some(earlier)));
    assert!(!stall::stalled(seconds(16), seconds(20), Some(earlier)));
}

proptest! {
    /// Whatever arrives, however fast it grows and whichever builds share a
    /// lock, every build ends: it finishes, or fails as larger than the
    /// machine.
    #[test]
    fn every_build_ends(scenario in machine::scenario()) {
        let ended = scenario.run();
        prop_assert!(ended.is_ok(), "{ended:?}");
    }
}
