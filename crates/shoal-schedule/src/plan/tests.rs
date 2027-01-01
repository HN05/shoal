use proptest::prelude::*;
use shoal_curves::{Band, Profile};

use super::*;

const NOW: UnixTime = UnixTime::from_seconds(1_798_000_000);
const MACHINE: Room = Room {
    memory: 24,
    swap: 0,
    millicores: None,
    free: u64::MAX,
    agents: Agents {
        memory: 0,
        millicores: 0,
    },
    shared: Shared(0),
};

fn after(steps: u32) -> Duration {
    PROFILE_STEP * steps
}

fn flat(bytes: u64) -> Band {
    of(&[], bytes)
}

fn of(steps: &[u64], after: u64) -> Band {
    let profile = Profile::new(steps.to_vec(), after);
    Band {
        likely: profile.clone(),
        high: profile,
    }
}

fn need(memory: Band, lasts: Option<u32>) -> Need {
    Need {
        demand: Demand {
            memory,
            millicores: None,
        },
        lasts: lasts.map(after),
        change: None,
    }
}

fn runs(bytes: u64, lasts: Option<u32>) -> Running {
    Running {
        need: need(flat(bytes), lasts),
        kind: Kind::Build,
        started: NOW,
    }
}

/// The machine once agents hold `memory`.
fn beside(memory: u64) -> Room {
    let agents = Agents {
        memory,
        ..Agents::default()
    };
    Room { agents, ..MACHINE }
}

fn waits(memory: Band, lasts: Option<u32>) -> Waiting {
    Waiting {
        need: need(memory, lasts),
        unfamiliar: false,
        overdue_since: None,
        late: false,
        grown: false,
        cleared: false,
    }
}

fn build(bytes: u64, lasts: u32) -> Waiting {
    waits(flat(bytes), Some(lasts))
}

fn unfamiliar(bytes: u64) -> Waiting {
    Waiting {
        unfamiliar: true,
        ..waits(flat(bytes), None)
    }
}

fn overdue(entry: Waiting) -> Waiting {
    Waiting {
        overdue_since: Some(NOW + Duration::from_secs(1)),
        ..entry
    }
}

fn booked(steps: u32, waits_for: &[Work]) -> Place {
    Place::Booked {
        after: after(steps),
        waits_for: waits_for.to_vec(),
        limit: Limit::Memory,
    }
}

#[test]
fn runs_whose_peaks_come_at_different_times_overlap() {
    let early = || of(&[20, 20, 2], 2);
    let late = || of(&[2, 2, 2, 20], 20);
    let plans = plan(
        MACHINE,
        &[],
        &[waits(early(), Some(5)), waits(late(), Some(5))],
    );
    assert_eq!(plans, [Place::Start, Place::Start]);
    let plans = plan(
        MACHINE,
        &[],
        &[waits(early(), Some(5)), waits(early(), Some(5))],
    );
    assert_eq!(plans, [Place::Start, booked(2, &[])]);
}

#[test]
fn several_entries_are_booked_one_after_another() {
    let entries = [build(20, 4), build(20, 3), build(20, 2)];
    let plans = plan(MACHINE, &[runs(20, Some(6))], &entries);
    let expected = [
        booked(6, &[Work::Running(0)]),
        booked(10, &[Work::Waiting(0)]),
        booked(13, &[Work::Waiting(1)]),
    ];
    assert_eq!(plans, expected);
}

#[test]
fn entries_that_start_together_share_the_room_once() {
    let entries = [build(10, 4), build(10, 4), build(10, 4), build(4, 4)];
    let expected = [
        Place::Start,
        Place::Start,
        booked(4, &[Work::Waiting(0), Work::Waiting(1)]),
        Place::Start,
    ];
    assert_eq!(plan(MACHINE, &[], &entries), expected);
}

#[test]
fn an_entry_keeps_its_booking_while_the_build_before_it_overruns() {
    let entries = [build(20, 4), build(20, 4), build(4, 1)];
    let plans = |ends| plan(MACHINE, &[runs(20, Some(ends))], &entries);
    let expected = |ends| {
        [
            booked(ends, &[Work::Running(0)]),
            booked(ends + 4, &[Work::Waiting(0)]),
            Place::Start,
        ]
    };
    assert_eq!([2, 1, 7].map(plans), [2, 1, 7].map(expected));
}

#[test]
fn a_small_check_starts_behind_a_large_build_unless_it_would_delay_it() {
    let entries = |lasts| [build(24, 9), build(2, lasts)];
    let running = [runs(20, Some(6))];
    assert_eq!(plan(MACHINE, &running, &entries(6))[1], Place::Start);
    assert_eq!(
        plan(MACHINE, &running, &entries(7))[1],
        booked(15, &[Work::Waiting(0)])
    );
}

#[test]
fn work_runs_around_an_entry_that_agents_leave_no_room_for() {
    let running = [runs(4, Some(5))];
    let plans = plan(beside(11), &running, &[build(20, 9), build(8, 9)]);
    let no_room = Unbooked::NoRoom { short: 7 };
    assert_eq!(plans, [Place::Unbooked(no_room), Place::Start]);
}

/// A build likely to need 12 and at most 22, for nine steps.
fn wide() -> Waiting {
    let mut entry = build(12, 9);
    entry.need.demand.memory.high = Profile::flat(22);
    entry
}

#[test]
fn a_claim_asks_for_no_more_room_than_agents_leave() {
    let wide = || overdue(wide());
    let plans = plan(beside(4), &[], &[wide(), build(1, 1)]);
    let margin = Place::Booked {
        after: after(9),
        waits_for: vec![Work::Waiting(0)],
        limit: Limit::Margin,
    };
    assert_eq!(plans, [Place::Start, margin]);
    let plans = plan(beside(4), &[runs(4, Some(3))], &[wide()]);
    assert!(matches!(&plans[0], Place::Booked { after: at, .. } if *at == after(3)));
    // Once the agents grow, it holds nothing back.
    let running = [runs(4, Some(3))];
    let plans = plan(beside(13), &running, &[wide(), build(7, 9)]);
    let no_room = Place::Unbooked(Unbooked::NoRoom { short: 1 });
    assert_eq!(plans, [no_room, Place::Start]);
}

#[test]
fn a_claim_of_all_that_agents_leave_has_the_machine_cleared_once() {
    let again = Waiting {
        cleared: true,
        ..overdue(wide())
    };
    let running = [runs(4, Some(3))];
    let plans = plan(beside(4), &running, &[again.clone(), build(16, 9)]);
    assert_eq!(
        plans,
        [Place::Unbooked(Unbooked::ClearedBefore), Place::Start]
    );
    assert_eq!(plan(beside(4), &[], &[again]), [Place::Start]);
}

#[test]
fn beside_agents_alone_likely_demand_decides_whether_measured_room_does() {
    let first = |free| {
        let room = Room { free, ..beside(4) };
        plan(room, &[], &[wide(), build(2, 2)])
    };
    assert_eq!(first(12)[0], Place::Start);
    let no_room = Place::Unbooked(Unbooked::NoRoom { short: 1 });
    assert_eq!(first(11), [no_room, Place::Start]);
}

const ONE_BOOKED: Most = Most { booked: 1, ..MOST };

#[test]
fn work_behind_the_bookings_starts_only_where_it_fits_now() {
    let running = [runs(20, Some(6))];
    let entries = [build(20, 4), build(20, 4), build(2, 9), build(4, 9)];
    let plans = plan_most(ONE_BOOKED, MACHINE, &running, &entries);
    let behind = Place::Unbooked(Unbooked::Behind(Work::Waiting(0)));
    let expected = [
        booked(6, &[Work::Running(0)]),
        behind.clone(),
        Place::Start,
        behind,
    ];
    assert_eq!(plans, expected);
}

#[test]
fn work_passes_an_overdue_entry_past_the_bookings_unless_it_would_delay_it() {
    let running = [runs(20, Some(6))];
    let plans = |lasts| {
        let entries = [build(20, 4), overdue(build(20, 4)), build(4, lasts)];
        plan_most(ONE_BOOKED, MACHINE, &running, &entries)
    };
    let expected = [
        booked(6, &[Work::Running(0)]),
        booked(10, &[Work::Waiting(0)]),
        Place::Start,
    ];
    assert_eq!(plans(6), expected);
    let after_the_passed = Place::Unbooked(Unbooked::Behind(Work::Waiting(1)));
    let entries = [build(20, 4), overdue(build(22, 4)), build(4, 11)];
    assert_eq!(
        plan_most(ONE_BOOKED, MACHINE, &running, &entries)[2],
        after_the_passed
    );
}

#[test]
fn work_behind_more_overdue_work_than_a_pass_plans_waits_for_its_turn() {
    let plans = |running: &[Running], waiting: &[Waiting]| {
        plan_most(Most { overdue: 1, ..MOST }, MACHINE, running, waiting)
    };
    let (large, small) = (overdue(build(20, 4)), overdue(build(1, 1)));
    let behind = |place| Place::Unbooked(Unbooked::Behind(Work::Waiting(place)));
    let after = |place| vec![booked(6, &[Work::Running(0)]), behind(place), behind(place)];
    let running = [runs(20, Some(6))];

    let held = [large.clone(), small.clone(), build(1, 1)];
    assert_eq!(plans(&running, &held), after(0));

    let urgent = build(1, 1);
    let with_urgent = [&[urgent][..], &held].concat();
    let places = plans(&running, &with_urgent);
    assert_eq!(places[0], Place::Start);
    assert_eq!(places[1..], after(1));

    let once_it_started = plans(&[runs(20, Some(4))], &held[1..]);
    assert_eq!(once_it_started, [Place::Start, Place::Start]);
}

/// The build fits only until the overdue entry starts.
#[test]
fn work_that_ends_in_time_passes_an_overdue_entry_until_it_is_late() {
    let running = [runs(8, Some(6))];
    let second = |late, lasts| {
        let first = Waiting {
            late,
            ..overdue(build(23, 9))
        };
        plan(MACHINE, &running, &[first, build(4, lasts)]).remove(1)
    };
    assert_eq!(second(false, 6), Place::Start);
    assert_ne!(second(false, 7), Place::Start);
    assert_ne!(second(true, 6), Place::Start);
}

#[test]
fn an_entry_waits_for_a_build_to_end_beside_agents() {
    let running = [runs(6, None)];
    let plans = plan(beside(8), &running, &[overdue(build(12, 3)), build(5, 1)]);
    let build = Unbooked::NoKnownEnd(vec![Work::Running(0)]);
    let kept = Unbooked::KeptFor(Work::Waiting(0));
    assert_eq!(plans, [build, kept].map(Place::Unbooked));
}

#[test]
fn work_passes_an_overdue_entry_only_beside_it() {
    let running = [runs(8, None), runs(4, Some(5))];
    let first = || overdue(build(20, 9));
    let passes = |bytes| plan(beside(3), &running, &[first(), build(bytes, 1)]).remove(1);
    assert_eq!(passes(1), Place::Start);
    let kept = Place::Unbooked(Unbooked::KeptFor(Work::Waiting(0)));
    assert_eq!(passes(2), kept);
    let together = plan(beside(3), &running, &[first(), build(1, 1), build(1, 1)]);
    assert_eq!(together[2], kept);
}

#[test]
fn work_booked_behind_an_overdue_entry_takes_none_of_the_room_beside_it() {
    let entries = [overdue(build(20, 4)), build(20, 4), build(4, 9)];
    let plans = plan(MACHINE, &[runs(20, Some(6))], &entries);
    let expected = [
        booked(6, &[Work::Running(0)]),
        booked(10, &[Work::Waiting(0)]),
        Place::Start,
    ];
    assert_eq!(plans, expected);
}

#[test]
fn nothing_passes_on_the_strength_of_the_end_of_work_that_passed_before() {
    let second = |started| {
        let passed = Running {
            started,
            ..runs(1, Some(1))
        };
        let entries = [overdue(build(23, 9)), build(1, 1)];
        plan(MACHINE, &[runs(8, None), passed], &entries).remove(1)
    };
    assert_eq!(second(NOW), booked(1, &[Work::Running(1)]));
    let kept = Place::Unbooked(Unbooked::KeptFor(Work::Waiting(0)));
    assert_eq!(second(NOW + Duration::from_secs(2)), kept);
}

#[test]
fn one_unfamiliar_build_starts_at_a_time() {
    let entries = [unfamiliar(4), unfamiliar(4), build(4, 3)];
    let plans = plan(MACHINE, &[], &entries);
    let second = Place::Unbooked(Unbooked::Unfamiliar(Work::Waiting(0)));
    assert_eq!(plans, [Place::Start, second, Place::Start]);
}

#[test]
fn an_unfamiliar_build_booked_for_later_holds_up_no_other() {
    let running = [runs(10, Some(3))];
    let plans = plan(beside(4), &running, &[unfamiliar(16), unfamiliar(4)]);
    assert_eq!(plans, [booked(3, &[Work::Running(0)]), Place::Start]);
}

#[test]
fn work_too_large_for_the_machine_has_it_cleared_once() {
    let running = [runs(10, Some(4))];
    let large = || build(30, 5);
    let plans = plan(beside(5), &running, &[large(), build(4, 4), build(4, 5)]);
    let expected = [
        booked(4, &[Work::Running(0)]),
        Place::Start,
        booked(9, &[Work::Waiting(0)]),
    ];
    assert_eq!(plans, expected);
    let again = || Waiting {
        cleared: true,
        ..large()
    };
    let plans = plan(beside(5), &running, &[again(), build(4, 5)]);
    assert_eq!(
        plans,
        [Place::Unbooked(Unbooked::ClearedBefore), Place::Start]
    );
    assert_eq!(plan(beside(5), &[], &[again()]), [Place::Start]);
}

/// Work without a known end runs, so nothing says when the machine is clear.
#[test]
fn nothing_passes_overdue_work_too_large_for_the_machine_until_it_was_cleared() {
    let running = [runs(4, None)];
    let second = |first| plan(MACHINE, &running, &[first, build(1, 1)]).remove(1);
    let kept = Place::Unbooked(Unbooked::KeptFor(Work::Waiting(0)));
    assert_eq!(second(build(30, 5)), Place::Start);
    assert_eq!(second(overdue(build(30, 5))), kept);
    let cleared = Waiting {
        cleared: true,
        ..overdue(build(30, 5))
    };
    assert_eq!(second(cleared), Place::Start);
    let entries = [overdue(build(30, 5)), build(1, 1)];
    let behind = Place::Unbooked(Unbooked::Behind(Work::Waiting(0)));
    assert_eq!(
        plan_most(ONE_BOOKED, MACHINE, &running, &entries)[1],
        behind
    );
}

#[test]
fn work_that_ends_in_time_passes_work_too_large_for_the_machine_until_it_is_late() {
    let second = |late| {
        let first = Waiting {
            late,
            ..overdue(build(30, 5))
        };
        plan(MACHINE, &[runs(4, Some(3))], &[first, build(1, 3)]).remove(1)
    };
    assert_eq!(second(false), Place::Start);
    assert_eq!(
        second(true),
        Place::Unbooked(Unbooked::KeptFor(Work::Waiting(0)))
    );
}

#[test]
fn nothing_passes_a_grown_entry_while_another_build_without_a_forecast_runs() {
    let running = [Running {
        kind: Kind::Unfamiliar,
        ..runs(4, None)
    }];
    let second = |grown| {
        let first = Waiting {
            unfamiliar: true,
            grown,
            ..overdue(build(21, 5))
        };
        plan(MACHINE, &running, &[first, build(1, 1)]).remove(1)
    };
    assert_eq!(second(false), Place::Start);
    let kept = Place::Unbooked(Unbooked::KeptFor(Work::Waiting(0)));
    assert_eq!(second(true), kept);
}

/// Beside agents that use every core, a build asks for none.
#[test]
fn agents_that_use_all_cpu_keep_no_build_from_starting() {
    let mut entry = build(2, 3);
    entry.need.demand.millicores = Some(flat(1000));
    let room = Room {
        millicores: Some(4000),
        agents: Agents {
            memory: 16,
            millicores: 5000,
        },
        ..MACHINE
    };
    assert_eq!(plan(room, &[], &[entry]), [Place::Start]);
}

#[test]
fn a_start_waits_for_measured_room_and_keeps_it_from_later_work() {
    let room = Room { free: 6, ..MACHINE };
    let plans = plan(room, &[], &[build(4, 2), build(4, 2), build(1, 2)]);
    let short = |short| Place::Unmeasured { short };
    assert_eq!(plans, [Place::Start, short(2), short(1)]);
}

#[test]
fn margins_of_one_change_add_up_in_full_and_others_by_their_squares() {
    let margin = |change| {
        let mut entry = waits(flat(4), Some(5));
        entry.need.demand.memory.high = Profile::flat(10);
        entry.need.change = change;
        entry
    };
    let starts = |change| {
        let room = Room {
            memory: 18,
            ..MACHINE
        };
        plan(room, &[], &[margin(change), margin(change)]).remove(1)
    };
    assert_eq!(starts(None), Place::Start);
    let Place::Booked { limit, .. } = starts(Some(Change(1))) else {
        panic!("the second starts beside the first");
    };
    assert_eq!(limit, Limit::Margin);
}

#[test]
fn misses_that_runs_share_add_up_in_full() {
    let entry = || {
        let mut entry = waits(flat(4), Some(5));
        entry.need.demand.memory.high = Profile::flat(10);
        entry
    };
    let second = |shared| {
        let room = Room {
            memory: 18,
            shared,
            ..MACHINE
        };
        plan(room, &[], &[entry(), entry()]).remove(1)
    };
    assert_eq!(second(Shared::shown_by(-5, 10)), Place::Start);
    assert!(matches!(
        second(Shared::shown_by(9, 10)),
        Place::Booked {
            limit: Limit::Margin,
            ..
        }
    ));
}

#[test]
fn cpu_holds_work_back_only_where_it_has_a_limit() {
    let uses = || {
        let mut entry = build(1, 5);
        entry.need.demand.millicores = Some(flat(6000));
        entry
    };
    let second = |millicores| {
        let room = Room {
            millicores,
            ..MACHINE
        };
        plan(room, &[], &[uses(), uses()]).remove(1)
    };
    assert_eq!(second(None), Place::Start);
    assert!(matches!(
        second(Some(8000)),
        Place::Booked {
            limit: Limit::Cpu,
            ..
        }
    ));
}

fn bands() -> impl Strategy<Value = Band> {
    let step = (0_u64..14, 0_u64..6);
    (prop::collection::vec(step.clone(), 0..5), step).prop_map(|(steps, last)| {
        let (likely, high) = steps
            .iter()
            .map(|(likely, room)| (*likely, likely + room))
            .unzip();
        Band {
            likely: Profile::new(likely, last.0),
            high: Profile::new(high, last.0 + last.1),
        }
    })
}

fn needs() -> impl Strategy<Value = Need> {
    (bands(), prop::option::weighted(0.8, 1_u32..9)).prop_map(|(memory, lasts)| need(memory, lasts))
}

fn running() -> impl Strategy<Value = Vec<Running>> {
    let run = (needs(), 0_u64..3).prop_map(|(need, ago)| Running {
        need,
        kind: Kind::Build,
        started: NOW + Duration::from_secs(ago),
    });
    prop::collection::vec(run, 0..4)
}

fn waiting() -> impl Strategy<Value = Vec<Waiting>> {
    let entry =
        (needs(), prop::option::weighted(0.3, 0_u64..3)).prop_map(|(need, since)| Waiting {
            late: since == Some(0),
            grown: false,
            need,
            unfamiliar: false,
            overdue_since: since.map(|ago| NOW + Duration::from_secs(ago)),
            cleared: false,
        });
    prop::collection::vec(entry, 1..7)
}

const SMALL: Room = Room { swap: 4, ..MACHINE };

/// The small machine once agents hold `memory`.
fn small_beside(memory: u64) -> Room {
    Room {
        swap: 4,
        ..beside(memory)
    }
}

/// The start of a place in steps from now.
fn start(place: &Place) -> Option<u32> {
    match place {
        Place::Start | Place::Unmeasured { .. } => Some(0),
        Place::Booked { after, .. } => {
            Some(u32::try_from(after.as_secs() / PROFILE_STEP.as_secs()).unwrap())
        }
        Place::Unbooked(_) => None,
    }
}

/// A build of a simulated queue: what it holds, how long its forecast says
/// and how long it really takes.
#[derive(Debug, Clone)]
struct Simulated {
    bytes: u64,
    foretold: Option<u32>,
    takes: u32,
    /// What it holds beyond its forecast.
    over: u64,
    /// What it holds from its fourth step on.
    then: u64,
    /// How much longer its forecast says once it runs, though it doesn't.
    revised: u32,
}

impl Simulated {
    /// What its forecast says it holds, `ran` steps after its start.
    fn holds(&self, ran: u32) -> Band {
        let first = 3_u32.saturating_sub(ran) as usize;
        of(&vec![self.bytes + self.over; first], self.then + self.over)
    }
}

fn simulated(most: u64) -> impl Strategy<Value = Simulated> {
    let foretold = prop::option::weighted(0.8, 1_u32..9);
    (1..=most, foretold, 1_u32..20).prop_map(|(bytes, foretold, takes)| Simulated {
        bytes,
        foretold,
        takes,
        over: 0,
        then: bytes,
        revised: 0,
    })
}

/// Builds that arrive later. Their forecasts may hold more or less from their
/// fourth step on, and grow longer while they run.
fn arriving(most: u64) -> impl Strategy<Value = Vec<Simulated>> {
    let arriving =
        (simulated(most), 1..=most, 0_u32..6).prop_map(|(run, then, revised)| Simulated {
            then,
            revised,
            ..run
        });
    prop::collection::vec(arriving, 1..6)
}

/// A simulated run of an entry that became overdue.
#[derive(Debug, Default)]
struct Overtaken {
    started: Option<u32>,
    /// When the builds that ran as it became overdue had ended.
    clear: u32,
    /// The first start it was booked for from then on.
    booked: Option<u32>,
    /// When the builds had ended that ran as that start came.
    late: Option<u32>,
    /// When the builds had ended that ran once its forecast had risen and no
    /// due time was to come.
    cleared: Option<u32>,
    /// Whether its booked start moved later while each build kept to its
    /// forecast.
    moved: bool,
}

impl Overtaken {
    fn by(&self) -> u32 {
        self.clear
            .max(self.booked.unwrap_or(0))
            .max(self.late.unwrap_or(0))
            .max(self.cleared.unwrap_or(0))
    }
}

/// Runs `first` behind `running` while one of `later` arrives in each step,
/// over and over. Those that start while `first` is overdue keep to their
/// forecast of memory, though not of time, unless it has a due time to come.
fn simulate(
    room: Room,
    running: &[Simulated],
    first: &Simulated,
    later: &[Simulated],
) -> Overtaken {
    simulate_renewed(room, running, std::slice::from_ref(first), later)
}

/// The same where a renewal gives the first entry the next of its `forecasts`
/// in each step, over and over.
fn simulate_renewed(
    room: Room,
    running: &[Simulated],
    forecasts: &[Simulated],
    later: &[Simulated],
) -> Overtaken {
    let at = |step: u32| NOW + after(step);
    let mut runs: Vec<(u32, Simulated)> = running.iter().map(|run| (0, run.clone())).collect();
    let mut queue: Vec<Simulated> = Vec::new();
    let mut held_up = HeldUp::default();
    let mut overtaken: Option<Overtaken> = None;
    let mut last_booked: Option<u32> = None;
    for step in 0..400 {
        runs.retain(|(from, run)| step - from < run.takes);
        queue.push(later[step as usize % later.len()].clone());
        let ends = runs.iter().map(|(from, run)| from + run.takes).max();
        let ends = ends.unwrap_or(step).max(step);
        let first = &forecasts[step as usize % forecasts.len()];
        let overdue_since = held_up.found(at(step), first.foretold.map(after));
        if overdue_since.is_some() {
            overtaken.get_or_insert(Overtaken {
                clear: ends,
                ..Overtaken::default()
            });
        }
        let late = held_up.late(at(step));
        let due_later = |overtaken: &Overtaken| overtaken.booked.is_some() && !late;
        let may_miss = overtaken.as_ref().is_none_or(due_later);
        if let Some(overtaken) = overtaken.as_mut().filter(|_| late) {
            overtaken.late.get_or_insert(ends);
        }
        let on = |(from, run): &(u32, Simulated)| Running {
            need: need(
                run.holds(step - from),
                (run.foretold).map(|lasts| {
                    let revised = if step > *from { run.revised } else { 0 };
                    (lasts + revised).saturating_sub(step - from).max(1)
                }),
            ),
            kind: Kind::Build,
            started: at(*from),
        };
        let now: Vec<Running> = runs.iter().map(on).collect();
        let entry = |run: &Simulated| {
            let planned = Simulated {
                over: 0,
                ..run.clone()
            };
            waits(planned.holds(0), run.foretold)
        };
        let need = held_up.plans(entry(first).need);
        let entries: Vec<Waiting> = std::iter::once(Waiting {
            need,
            overdue_since,
            late,
            grown: held_up.grown(),
            ..entry(first)
        })
        .chain(queue.iter().map(entry))
        .collect();
        let places = plan(room, &now, &entries);
        let books = start(&places[0]).map(|from| step + from);
        let overran =
            (runs.iter()).any(|(from, run)| run.foretold.is_some_and(|lasts| step >= from + lasts));
        if let Some(overtaken) = overtaken.as_mut().filter(|_| !overran) {
            let later = |last: u32| books.is_none_or(|books| books > last);
            overtaken.moved |= last_booked.is_some_and(later);
        }
        last_booked = books.filter(|_| overdue_since.is_some());
        let no_due_time_to_come = late || !matches!(places[0], Place::Booked { .. });
        if let Some(overtaken) = overtaken.as_mut()
            && held_up.grown()
            && no_due_time_to_come
        {
            overtaken.cleared.get_or_insert(ends);
        }
        match &places[0] {
            Place::Start => {
                let overtaken = overtaken.unwrap_or(Overtaken {
                    clear: step,
                    ..Overtaken::default()
                });
                return Overtaken {
                    started: Some(step),
                    ..overtaken
                };
            }
            Place::Booked { after, .. } => {
                let steps = (after.as_secs() / PROFILE_STEP.as_secs()) as u32;
                held_up.booked(at(step + steps));
                if let Some(overtaken) = overtaken.as_mut() {
                    overtaken.booked.get_or_insert(step + steps);
                }
            }
            _ => {}
        }
        let mut started = places[1..].iter().map(|place| *place == Place::Start);
        queue.retain(|run| {
            let starts = started.next().unwrap_or(false);
            let run = Simulated {
                over: if may_miss { run.over } else { 0 },
                ..run.clone()
            };
            runs.extend(starts.then_some((step, run)));
            !starts
        });
    }
    overtaken.unwrap_or_default()
}

/// Whether `needs`, each from its step, all fit in every step in which one
/// of `checked` runs.
fn fit(held: u64, needs: &[(u32, &Need)], checked: impl Fn(u32) -> bool) -> bool {
    (0..80).filter(|step| checked(*step)).all(|step| {
        let active: Vec<Demand> = (needs.iter())
            .filter(|(from, need)| {
                *from <= step && need.lasts.is_none_or(|lasts| after(step - from) < lasts)
            })
            .map(|(from, need)| {
                let at = (step - from) as usize;
                let memory = &need.demand.memory;
                Demand {
                    memory: Band {
                        likely: Profile::flat(memory.likely.at(at)),
                        high: Profile::flat(memory.high.at(at)),
                    },
                    millicores: None,
                }
            })
            .collect();
        let total = Demand::together(&active).memory;
        let most = SMALL.memory - held;
        total.likely.at(0) <= most && total.high.at(0) <= most + SMALL.swap
    })
}

fn covers(from: u32, need: &Need) -> impl Fn(u32) -> bool {
    let lasts = need.lasts;
    move |step| from <= step && lasts.is_none_or(|lasts| after(step - from) < lasts)
}

/// Whether agents leave `entry` all it may need.
fn uncapped(entry: &Waiting, held: u64) -> bool {
    fit(held, &[(0, &entry.need)], covers(0, &entry.need))
}

proptest! {
    /// By a direct sum over every step, each start fits beside the work
    /// placed before it, and no earlier one does, but for room kept for
    /// overdue work.
    #[test]
    fn each_entry_takes_the_earliest_start_that_fits(
        held in 0_u64..20,
        running in running(),
        waiting in waiting(),
    ) {
        let waiting: Vec<Waiting> = (waiting.into_iter())
            .filter(|entry| uncapped(entry, held))
            .collect();
        let places = plan(small_beside(held), &running, &waiting);
        let mut placed: Vec<(u32, &Need)> = running.iter().map(|run| (0, &run.need)).collect();
        let mut promised = false;
        for (entry, place) in waiting.iter().zip(&places) {
            let fits = |from| {
                let mut with = placed.clone();
                with.push((from, &entry.need));
                fit(held, &with, covers(from, &entry.need))
            };
            let found = start(place);
            if let Some(found) = found {
                prop_assert!(fits(found));
            }
            if !promised {
                prop_assert_eq!(found, (0..70).find(|from| fits(*from)));
            }
            promised |= entry.overdue_since.is_some() && found != Some(0);
            placed.extend(found.map(|from| (from, &entry.need)));
        }
    }

    /// Whatever agents and other programs hold, builds that fit beside them
    /// by their likely demand never all wait while none runs.
    #[test]
    fn the_machine_never_idles_while_a_likely_demand_fits(
        (held, used) in (0_u64..40, 0_u64..8000),
        waiting in prop::collection::vec(
            (needs(), any::<bool>(), any::<bool>(), any::<bool>(), 0_u64..12_000),
            1..9,
        ),
        free in 0_u64..=24,
        millicores in prop::option::of(0_u64..8000),
        (booked, overdue) in (1_usize..5, 1_usize..5),
    ) {
        let waiting: Vec<Waiting> = (waiting.into_iter())
            .map(|(mut need, unfamiliar, is_overdue, cleared, uses)| {
                need.demand.millicores = Some(flat(uses));
                Waiting {
                    late: false,
                    grown: false,
                    need,
                    unfamiliar,
                    overdue_since: is_overdue.then_some(NOW),
                    cleared,
                }
            })
            .collect();
        let left = SMALL.memory.saturating_sub(held).min(free);
        let fits = |entry: &Waiting| entry.need.demand.memory.likely.highest() <= left;
        let agents = Agents { memory: held, millicores: used };
        let room = Room { free, millicores, agents, ..SMALL };
        let places = plan_most(Most { booked, overdue }, room, &[], &waiting);
        if held <= SMALL.memory && waiting.iter().any(fits) {
            prop_assert!(places.contains(&Place::Start), "{places:?}");
        }
    }

    #[test]
    fn later_arrivals_move_no_entry(
        running in running(),
        waiting in waiting(),
        later in waiting(),
    ) {
        let before = plan(SMALL, &running, &waiting);
        let all: Vec<Waiting> = waiting.iter().chain(&later).cloned().collect();
        prop_assert_eq!(&plan(SMALL, &running, &all)[..waiting.len()], &before[..]);
    }

    /// However many later builds arrive, and however long they and the running
    /// ones really take, the first entry starts by the time the builds that
    /// ran as it became overdue have ended, or by the first start it was then
    /// booked for. Where that start came and it still waited, it starts by the
    /// time all that ran at that point have ended. Forecasts of ends may grow
    /// while builds run.
    #[test]
    fn no_stream_of_later_arrivals_holds_an_entry_up_once_it_is_overdue(
        held in 0_u64..10,
        running in prop::collection::vec(simulated(6), 0..3),
        first in simulated(14),
        later in arriving(24),
    ) {
        let overtaken = simulate(small_beside(held), &running, &first, &later);
        let started = overtaken.started;
        prop_assert!(started.is_some_and(|started| started <= overtaken.by()), "{overtaken:?}");
    }

    /// However often its forecast is renewed, and whatever it then says, it
    /// pushes an overdue entry back once at most: the entry starts by the
    /// time the builds have ended that ran once its forecast had risen and its
    /// due time had come or was unknown.
    #[test]
    fn renewed_forecasts_push_an_overdue_entry_back_once_at_most(
        running in prop::collection::vec(simulated(6), 0..3),
        forecasts in prop::collection::vec(simulated(20), 1..9),
        later in arriving(24),
    ) {
        let overtaken = simulate_renewed(SMALL, &running, &forecasts, &later);
        let started = overtaken.started;
        prop_assert!(started.is_some_and(|started| started <= overtaken.by()), "{overtaken:?}");
    }

    #[test]
    fn renewals_of_how_long_it_lasts_push_no_overdue_entry_back(
        running in prop::collection::vec(simulated(6), 0..3),
        entry in simulated(20),
        lasts in prop::collection::vec(prop::option::weighted(0.8, 1_u32..9), 1..9),
        later in arriving(24),
    ) {
        let forecasts: Vec<Simulated> = (lasts.into_iter())
            .map(|foretold| Simulated { foretold, ..entry.clone() })
            .collect();
        let overtaken = simulate_renewed(SMALL, &running, &forecasts, &later);
        prop_assert_eq!(overtaken.cleared, None);
        let started = overtaken.started;
        prop_assert!(started.is_some_and(|started| started <= overtaken.by()), "{overtaken:?}");
    }

    /// While forecasts hold, nothing that starts or arrives once an entry is
    /// overdue moves its booked start later.
    #[test]
    fn work_that_passes_an_overdue_entry_never_moves_its_booked_start_later(
        running in prop::collection::vec(simulated(12), 1..4),
        first in simulated(20),
        later in prop::collection::vec((simulated(12), 1_u64..12), 1..12),
    ) {
        let later: Vec<Simulated> = (later.into_iter())
            .map(|(run, then)| Simulated { then, ..run })
            .collect();
        let overtaken = simulate(SMALL, &running, &first, &later);
        prop_assert!(!overtaken.moved, "{overtaken:?}");
    }

    /// The same holds beside many small builds, which pass together, and where
    /// those that start before its due time hold more than forecast.
    #[test]
    fn many_misses_at_once_delay_an_overdue_entry_no_longer_than_they_run(
        running in prop::collection::vec(simulated(6), 1..3),
        first in simulated(14),
        later in prop::collection::vec((simulated(3), 0_u64..3), 1..12),
    ) {
        let later: Vec<Simulated> = (later.into_iter())
            .map(|(run, over)| Simulated { over, ..run })
            .collect();
        let overtaken = simulate(SMALL, &running, &first, &later);
        let started = overtaken.started;
        prop_assert!(started.is_some_and(|started| started <= overtaken.by()), "{overtaken:?}");
    }

    /// The same holds for an entry that needs more than the machine has, which
    /// starts alone.
    #[test]
    fn no_stream_of_later_arrivals_holds_up_an_entry_too_large_for_the_machine(
        running in prop::collection::vec(simulated(12), 0..3),
        first in simulated(16),
        later in arriving(30),
    ) {
        let bytes = MACHINE.memory + first.bytes;
        let first = Simulated { bytes, then: bytes, ..first };
        let overtaken = simulate(SMALL, &running, &first, &later);
        let started = overtaken.started;
        prop_assert!(started.is_some_and(|started| started <= overtaken.by()), "{overtaken:?}");
    }

    /// Whatever passes an overdue entry now and then never ends, the entry
    /// starts as soon as the work it waited for has gone.
    #[test]
    fn what_passes_an_overdue_entry_never_delays_it(
        running in prop::collection::vec(1_u64..14, 1..4),
        first in 1_u64..=24,
        later in prop::collection::vec((1_u64..14, 1_u32..9), 1..7),
    ) {
        let running: Vec<Running> = running.into_iter().map(|bytes| runs(bytes, None)).collect();
        let first = overdue(build(first, 5));
        let entries: Vec<Waiting> = std::iter::once(first.clone())
            .chain(later.into_iter().map(|(bytes, lasts)| build(bytes, lasts)))
            .collect();
        let places = plan(SMALL, &running, &entries);
        let Place::Unbooked(Unbooked::NoKnownEnd(waits_for)) = &places[0] else {
            return Ok(());
        };
        let stay = (running.iter().enumerate())
            .filter(|(index, _)| !waits_for.contains(&Work::Running(*index)))
            .map(|(_, run)| run.clone());
        let passed = (entries.iter().zip(&places).skip(1))
            .filter(|(_, place)| **place == Place::Start)
            .map(|(entry, _)| Running {
                need: Need { lasts: None, ..entry.need.clone() },
                kind: Kind::Build,
                started: NOW,
            });
        let left: Vec<Running> = stay.chain(passed).collect();
        prop_assert_eq!(plan(SMALL, &left, &[first]), [Place::Start]);
    }
}
