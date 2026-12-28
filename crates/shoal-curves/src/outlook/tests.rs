use std::time::Duration;

use super::*;
use crate::{
    fifo::FifoUse,
    recording::{Cpu, Reading, Recording},
};

mod finish;
mod margins;
mod properties;
mod together;

const GIB: u64 = 1 << 30;

/// Steps of [`READ_STEP`] in which a run holds and uses the same.
#[derive(Debug, Clone, Copy)]
struct Phase {
    steps: u32,
    memory: u64,
    cores: f64,
    jobs: Option<u32>,
}

fn phase(steps: u32, memory: u64, cores: f64) -> Phase {
    Phase {
        steps,
        memory,
        cores,
        jobs: None,
    }
}

impl Phase {
    fn at_jobs(self, jobs: u32) -> Self {
        let jobs = Some(jobs);
        Self { jobs, ..self }
    }
}

/// A run that went through some phases.
#[derive(Debug, Clone)]
struct Run {
    curve: Curve,
    active: Duration,
    paused: Duration,
    whole: bool,
    relation: Relation,
}

fn run(phases: &[Phase]) -> Run {
    let mut recording = Recording::new(READ_STEP);
    let mut at = 0;
    for phase in phases {
        for _ in 0..phase.steps {
            at += 1;
            recording.record(Reading {
                at: READ_STEP * at - Duration::from_secs(1),
                memory: phase.memory,
                cpu: Some(Cpu::Cores(phase.cores)),
                concurrency: phase.jobs,
                programs: Default::default(),
                fifo: FifoUse::Unknown,
            });
        }
    }
    Run {
        curve: recording.curve(),
        active: READ_STEP * at,
        paused: Duration::ZERO,
        whole: true,
        relation: Relation::Same,
    }
}

impl Run {
    fn interrupted(self) -> Self {
        Self {
            whole: false,
            ..self
        }
    }

    fn of(self, relation: Relation) -> Self {
        Self { relation, ..self }
    }

    fn earlier(&self) -> Earlier<'_> {
        let steps = self.curve.steps().iter().flatten();
        Earlier {
            curve: &self.curve,
            peak: steps.map(|step| step.memory).max().unwrap_or(0),
            active: self.active,
            paused: self.paused,
            whole: self.whole,
            relation: self.relation,
        }
    }
}

/// A run yet to start after the runs `earlier`, with what each taught.
fn follower(earlier: &[Run]) -> Follower {
    let mut lessons: Vec<Lesson> = Vec::new();
    for (at, run) in earlier.iter().enumerate() {
        let before: Vec<Earlier<'_>> = earlier[..at].iter().map(Run::earlier).collect();
        let follower = Follower::new(&before, &Learned::from_lessons(&lessons));
        lessons.extend(follower.lesson(&run.curve, run.paused));
    }
    let earlier: Vec<Earlier<'_>> = earlier.iter().map(Run::earlier).collect();
    Follower::new(&earlier, &Learned::from_lessons(&lessons))
}

/// The outlook of a run after `earlier` once it completed `so_far`.
fn after(earlier: &[Run], so_far: &[Phase]) -> Outlook {
    let mut follower = follower(earlier);
    // The last step may still be filling, so one more follows.
    let last = so_far.last().map(|last| Phase { steps: 1, ..*last });
    let so_far: Vec<Phase> = so_far.iter().copied().chain(last).collect();
    follower.follow(&run(&so_far).curve, Duration::ZERO);
    follower.outlook()
}

fn expected(outlook: Outlook) -> Expected {
    match outlook {
        Outlook::Expected(expected) => expected,
        Outlook::Unfamiliar => panic!("the run is unfamiliar"),
    }
}

/// `memory` in GiB.
fn gib(memory: u64) -> f64 {
    memory as f64 / GIB as f64
}

/// A build that compiles for `compiles` steps, links at 6 GiB for four and
/// tests at 1 GiB for `tests`.
fn build(compiles: u32, tests: u32) -> Run {
    run(&build_phases(compiles, tests))
}

fn build_phases(compiles: u32, tests: u32) -> [Phase; 3] {
    [
        phase(compiles, 2 * GIB, 8.0),
        phase(4, 6 * GIB, 1.5),
        phase(tests, GIB, 4.0),
    ]
}

#[test]
fn a_command_without_history_is_unfamiliar() {
    assert!(matches!(after(&[], &[]), Outlook::Unfamiliar));
}

#[test]
fn another_command_s_runs_make_no_new_command_familiar() {
    let others = vec![build(20, 20).of(Relation::Repository); 5];

    assert!(matches!(after(&others, &[]), Outlook::Unfamiliar));
}

#[test]
fn a_run_without_history_is_expected_by_its_own_readings_once_they_hold() {
    let steady = |steps| after(&[], &[phase(steps, 2 * GIB, 1.0)]);

    assert!(matches!(steady(3), Outlook::Unfamiliar));
    let expected = expected(steady(30));

    let memory = expected.demand(1).memory;
    assert_eq!(gib(memory.likely.at(0)), 2.0);
    assert!(gib(memory.high.highest()) < 2.5, "{memory:?}");
    let unknown = End {
        likely: None,
        late: None,
    };
    assert_eq!(expected.end(1), unknown);
    assert_eq!(expected.evidence().relation, None);
}

#[test]
fn a_run_without_history_that_keeps_growing_stays_unfamiliar() {
    let doubling: Vec<Phase> = (0..6)
        .map(|at| phase(4, (1 << at) * GIB / 8, 1.0))
        .collect();

    assert!(matches!(after(&[], &doubling), Outlook::Unfamiliar));
}

#[test]
fn a_peak_keeps_its_room_over_the_time_it_may_come_and_loses_it_once_past() {
    let earlier: Vec<Run> = [10, 14, 18, 22, 12, 16, 20, 24]
        .map(|at| build(at, 40))
        .into();

    let compiling = expected(after(&earlier, &[phase(8, 2 * GIB, 8.0)]))
        .demand(1)
        .memory;
    // From the earliest link, 2 steps on, to the latest, 16 steps on.
    for ahead in [15, 40, 70] {
        let step = ahead / 10;
        assert!(
            gib(compiling.high.at(step)) >= 6.0,
            "{ahead} s: {compiling:?}"
        );
    }

    let tests = after(
        &earlier,
        &[
            phase(16, 2 * GIB, 8.0),
            phase(4, 6 * GIB, 1.5),
            phase(6, GIB, 4.0),
        ],
    );
    let testing = expected(tests).demand(1).memory;
    assert!(gib(testing.high.highest()) < 2.0, "{testing:?}");
}

#[test]
fn a_light_phase_frees_its_room_while_its_end_stays_uncertain() {
    let earlier: Vec<Run> = [10, 200, 30, 120, 60, 15, 180, 90]
        .map(|tests| build(10, tests))
        .into();
    let [compiles, links, tests] = build_phases(10, 5);

    let outlook = expected(after(&earlier, &[compiles, links, tests]));

    let memory = outlook.demand(1).memory;
    assert!(gib(memory.high.highest()) < 2.0, "{memory:?}");
    let end = outlook.end(1);
    assert!(end.late.unwrap() > end.likely.unwrap() * 2, "{end:?}");
}

#[test]
fn a_run_with_less_cpu_is_matched_by_what_it_did_not_by_the_clock() {
    let earlier = vec![build(12, 40); 5];

    // At a quarter of the cores the compile takes four times as long.
    let compiling = expected(after(&earlier, &[phase(30, 2 * GIB, 2.0)]));
    assert!(gib(compiling.demand(1).memory.high.highest()) >= 6.0);

    let so_far = [
        phase(48, 2 * GIB, 2.0),
        phase(16, 6 * GIB, 0.4),
        phase(8, GIB, 1.0),
    ];
    let testing = expected(after(&earlier, &so_far)).demand(1).memory;
    assert!(gib(testing.high.highest()) < 2.0, "{testing:?}");
}

#[test]
fn a_peak_that_recurs_is_expected_again() {
    let cycle = [phase(6, GIB, 4.0), phase(3, 5 * GIB, 1.0)];
    let earlier = vec![run(&cycle.repeat(5)); 4];

    let outlook = expected(after(&earlier, &cycle.repeat(2)));

    assert!(gib(outlook.demand(1).memory.high.highest()) >= 5.0);
}

#[test]
fn a_run_that_skips_or_reorders_phases_is_still_recognized() {
    let earlier = vec![build(20, 40); 5];
    let [_, links, tests] = build_phases(20, 10);

    let skipped = expected(after(&earlier, &[links, tests])).demand(1).memory;
    assert!(gib(skipped.high.highest()) < 2.0, "{skipped:?}");
}

#[test]
fn a_wrong_match_is_left_once_the_run_goes_another_way() {
    let light = run(&[phase(10, 2 * GIB, 4.0), phase(60, GIB, 1.0)]);
    let heavy = run(&[
        phase(10, 2 * GIB, 4.0),
        phase(20, 12 * GIB, 8.0),
        phase(20, GIB, 1.0),
    ]);
    let earlier = vec![
        light.clone(),
        light.clone(),
        light.clone(),
        light.clone(),
        heavy,
    ];

    let begun = after(&earlier, &[phase(10, 2 * GIB, 4.0), phase(4, GIB, 1.0)]);
    assert!(gib(expected(begun).demand(1).memory.high.highest()) < 2.0);

    let turned = after(
        &earlier,
        &[
            phase(10, 2 * GIB, 4.0),
            phase(4, GIB, 1.0),
            phase(4, 12 * GIB, 8.0),
        ],
    );
    let memory = expected(turned).demand(1).memory;
    assert!(gib(memory.likely.at(2)) >= 12.0, "{memory:?}");
}

#[test]
fn a_run_unlike_any_other_goes_by_its_own_readings() {
    let earlier = vec![build(10, 20); 5];
    let own = [phase(60, 40 * GIB, 0.1)];

    let outlook = expected(after(&earlier, &own));

    assert!(outlook.evidence().unlike > 0.5, "{:?}", outlook.evidence());
    assert_eq!(outlook.end(1).likely, None);
    assert_eq!(gib(outlook.demand(1).memory.likely.at(3)), 40.0);
}

#[test]
fn a_missed_reading_is_no_use_of_nothing() {
    let mut steps = build(10, 20).curve.steps().to_vec();
    steps[11] = None;
    steps[12] = None;
    let missed = Run {
        curve: Curve::new(READ_STEP.as_secs(), steps),
        ..build(10, 20)
    };

    let outlook = expected(after(&vec![missed; 5], &[phase(9, 2 * GIB, 8.0)]));

    let likely = outlook.demand(1).memory.likely;
    assert_eq!(gib(likely.at(1)), 6.0, "{likely:?}");
}

#[test]
fn a_pause_is_no_part_of_a_run_s_time() {
    let mut steps = build(10, 20).curve.steps().to_vec();
    steps.splice(5..5, vec![None; 100]);
    let paused = Run {
        curve: Curve::new(READ_STEP.as_secs(), steps),
        paused: READ_STEP * 100,
        ..build(10, 20)
    };
    let plain = follower(&vec![build(10, 20); 4]);

    let mut followed = plain.clone();
    followed.follow(&paused.curve, paused.paused);
    let mut unpaused = plain;
    unpaused.follow(&build(10, 20).curve, Duration::ZERO);

    let (followed, unpaused) = (expected(followed.outlook()), expected(unpaused.outlook()));
    assert_eq!(followed.end(1), unpaused.end(1));
    assert_eq!(followed.demand(1), unpaused.demand(1));
}

#[test]
fn a_follower_that_joins_late_says_what_one_from_the_start_does() {
    let earlier: Vec<Run> = [10, 14, 18, 22].map(|at| build(at, 40)).into();
    let whole = build(15, 40).curve;
    let mut from_start = follower(&earlier);
    let mut joined = from_start.clone();

    for steps in 1..=30 {
        let so_far = Curve::new(whole.step().as_secs(), whole.steps()[..steps].to_vec());
        from_start.follow(&so_far, Duration::ZERO);
        if steps == 30 {
            joined.follow(&so_far, Duration::ZERO);
        }
    }

    let (from_start, joined) = (expected(from_start.outlook()), expected(joined.outlook()));
    assert_eq!(from_start.demand(1), joined.demand(1));
    assert_eq!(from_start.end(1), joined.end(1));
}

/// A run at `jobs` that holds 1 GiB and 1 GiB for each job, and shares 320
/// core-steps of work among them.
fn parallel(jobs: u32) -> Run {
    let memory = u64::from(jobs) * GIB;
    run(&[phase(320 / jobs, memory, f64::from(jobs)).at_jobs(jobs)])
}

#[test]
fn a_change_of_jobs_changes_memory_cpu_and_the_end() {
    let earlier = [4, 8, 4, 8, 4, 8].map(parallel);

    let outlook = expected(after(&earlier, &[phase(10, 4 * GIB, 4.0).at_jobs(4)]));

    let at = |jobs| (outlook.demand(jobs), outlook.end(jobs).likely.unwrap());
    let ((four, long), (eight, short)) = (at(4), at(8));
    assert_eq!(gib(four.memory.likely.at(0)), 4.0);
    assert_eq!(gib(eight.memory.likely.at(0)), 8.0);
    assert_eq!(eight.millicores.unwrap().likely.at(0), 8000);
    assert_eq!(short, long / 2);
}

#[test]
fn jobs_no_earlier_run_ran_at_promise_no_less_memory_and_no_earlier_end() {
    let outlook = expected(after(&[parallel(4), parallel(4), parallel(4)], &[]));
    let ran = outlook.end(4);

    let (fewer, more) = (outlook.end(1), outlook.end(16));

    assert_eq!(gib(outlook.demand(1).memory.likely.at(0)), 4.0);
    assert_eq!(gib(outlook.demand(16).memory.likely.at(0)), 16.0);
    assert_eq!(more, ran);
    assert_eq!(fewer.likely, ran.likely);
    assert!(fewer.late > ran.late, "{fewer:?} {ran:?}");
}

/// A run of `seconds` too short for a reading, with no peak.
fn unread(seconds: u64) -> Run {
    Run {
        active: Duration::from_secs(seconds),
        ..run(&[])
    }
}

#[test]
fn a_short_command_without_a_measured_peak_is_expected_to_hold_next_to_nothing() {
    let outlook = expected(after(&vec![unread(1); 3], &[]));

    assert!(gib(outlook.demand(1).memory.high.highest()) < 0.1);
    assert!(outlook.end(1).late.unwrap() < Duration::from_secs(5));
}

#[test]
fn a_short_command_that_grows_later_is_seen_to() {
    let earlier = vec![unread(1); 8];

    let outlook = expected(after(&earlier, &[phase(40, 9 * GIB, 2.0)]));

    assert_eq!(gib(outlook.demand(1).memory.likely.at(0)), 9.0);
    assert_eq!(outlook.end(1).likely, None);
}

#[test]
fn an_interrupted_overrun_delays_the_next_end_without_setting_one() {
    let short = run(&[phase(1, GIB, 2.0)]);
    let long = run(&[phase(180, GIB, 2.0)]);
    let mut earlier = vec![short; 6];

    let outlived = expected(after(&earlier, &[phase(40, GIB, 2.0)]));
    assert_eq!(outlived.end(1).likely, None);

    earlier.push(long.interrupted());
    let next = expected(after(&earlier, &[]));
    // Most still end at once, and no end is known for the rest.
    assert_eq!(next.end(1).likely, Some(READ_STEP));
    assert_eq!(next.end(1).late, None);
    let running = expected(after(&earlier, &[phase(40, GIB, 2.0)]));
    assert_eq!(running.end(1).likely, None);
}

#[test]
fn a_long_run_that_ended_forecasts_the_end_of_one_that_outlives_the_short_ones() {
    let mut earlier = vec![run(&[phase(1, GIB, 2.0)]); 6];
    earlier.extend(vec![run(&[phase(180, GIB, 2.0)]); 2]);

    let running = expected(after(&earlier, &[phase(40, GIB, 2.0)])).end(1);

    let likely = running.likely.unwrap();
    let left = READ_STEP * 140;
    assert!(likely > left / 2 && likely < left * 2, "{running:?}");
}

#[test]
fn one_runaway_run_among_few_leaves_the_likely_memory_of_the_next() {
    let mut earlier = vec![build(10, 20); 4];
    let doubling = (0..8).map(|at| phase(3, (1 << at) * GIB, 1.0));
    earlier.push(run(&doubling.collect::<Vec<_>>()).interrupted());

    let waiting = expected(after(&earlier, &[])).demand(1).memory;
    assert!(gib(waiting.likely.highest()) <= 6.0, "{waiting:?}");

    let [compiles, links, tests] = build_phases(10, 5);
    let ordinary = expected(after(&earlier, &[compiles, links, tests]))
        .demand(1)
        .memory;
    assert!(gib(ordinary.high.highest()) < 8.0, "{ordinary:?}");
}

#[test]
fn a_run_past_what_the_evidence_tells_still_holds_memory() {
    let earlier = vec![build(10, 20); 5];

    let memory = expected(after(&earlier, &[phase(5, 2 * GIB, 8.0)]))
        .demand(1)
        .memory;

    let (likely, high) = (memory.likely.at(100_000), memory.high.at(100_000));
    assert!(likely > 0 && high >= likely, "{memory:?}");
}
