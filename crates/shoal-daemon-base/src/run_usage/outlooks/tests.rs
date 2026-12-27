use std::time::Duration;

use shoal_curves::{
    Cpu, End, Expected, FifoUse, HIGH, Outlook, PROFILE_STEP, Programs, READ_STEP, Reading,
    Recording, Step,
};
use shoal_protocol::runs::CommandKey;

use super::*;
use crate::run_usage::{
    RunHistory, median,
    recorded::{Fixture, FixtureRun},
};

mod finish;
mod together;

const GIB: f64 = (1u64 << 30) as f64;

fn test_command() -> RunKey {
    RunKey::Command(CommandKey::Named("test".into()))
}

fn argv(words: &str) -> RunKey {
    let words = words.split(' ').map(str::to_owned);
    RunKey::Command(CommandKey::Argv(words.collect()))
}

/// Record `run` after those of `history`, with what it teaches.
fn record(history: &mut RunHistory, key: &RunKey, run: RunUsage) {
    let lesson = history.lesson(key, &run);
    history.record(key, &RunUsage { lesson, ..run });
}

fn expected(forecast: &Forecast) -> Expected {
    match forecast.outlook() {
        Outlook::Expected(expected) => expected,
        Outlook::Unfamiliar => panic!("the run is unfamiliar"),
    }
}

/// How well something foresaw the memory of runs, each step it foresaw
/// from each earlier one, and each run counted once.
#[derive(Debug, Default)]
struct Foresaw {
    runs: f64,
    /// The share of the steps that stayed within it.
    held: f64,
    /// The mean room it kept, in GiB.
    room: f64,
}

impl Foresaw {
    fn step(&mut self, weight: f64, room: f64, reached: f64) {
        self.runs += weight;
        self.room += weight * room;
        self.held += weight * f64::from(reached <= room);
    }

    fn held(&self) -> f64 {
        self.held / self.runs
    }

    fn room(&self) -> f64 {
        self.room / self.runs
    }
}

/// How often something held, each run counted once, over the forecasts of
/// the runs added.
#[derive(Debug, Default)]
struct Share {
    held: f64,
    runs: f64,
}

impl Share {
    /// Add one run's forecasts, each whether it held.
    fn add_run(&mut self, held: &[bool]) {
        if held.is_empty() {
            return;
        }
        let share = held.iter().filter(|held| **held).count() as f64 / held.len() as f64;
        self.held += share;
        self.runs += 1.0;
    }

    fn of_runs(&self) -> f64 {
        self.held / self.runs
    }
}

/// About how many times over each run a calibration checks its outlook.
const CHECKS: usize = 10;

/// How the outlooks on a command's recorded runs held, each made from the
/// runs before it alone.
#[derive(Debug, Default)]
struct Calibration {
    /// Each step ahead within `high`.
    steps: Foresaw,
    /// Each step ahead within the peak nine in ten earlier runs stayed
    /// within, which a forecast without a curve would keep free.
    fixed: Foresaw,
    /// Whole runs within `high` in every step ahead.
    whole: Share,
    /// By how much each of the other forecasts was passed, in GiB.
    passed_by: Vec<f64>,
    /// Ends by `late`, where it is known.
    late: Share,
    /// How many forecasts said something.
    expected: usize,
    /// How many said nothing, the run being unfamiliar.
    unfamiliar: usize,
}

impl Calibration {
    fn of(runs: &[FixtureRun]) -> Self {
        let mut calibration = Self::default();
        let mut history = RunHistory::default();
        let mut peaks: Vec<f64> = Vec::new();
        for run in runs {
            let whole = run.whole && !run.oom_killed;
            if peaks.len() >= 5 && whole {
                peaks.sort_by(f64::total_cmp);
                let peak = peaks[(peaks.len() * 9).div_ceil(10) - 1];
                calibration.add(history.forecast(Asked::by_key(&test_command())), run, peak);
            }
            if whole {
                peaks.push(run.peak_memory as f64 / GIB);
            }
            record(&mut history, &test_command(), run.usage());
        }
        calibration
    }

    /// Follow `run` with `forecast`, comparing each outlook with the rest
    /// of the run.
    fn add(&mut self, mut forecast: Forecast, run: &FixtureRun, peak: f64) {
        let steps = run.curve.steps();
        let paused: u64 = run.pauses.iter().sum();
        let active = Duration::from_secs(run.duration - paused);
        let every = steps.len().div_ceil(CHECKS);
        let (mut whole, mut late) = (Vec::new(), Vec::new());
        for (at, step) in steps.iter().enumerate() {
            let Some(step) = step else { continue };
            forecast.record(reading(run.curve.step(), at, step));
            let later = &steps[at..];
            // The forecast reads the steps that are complete: those before.
            if at == 0 || at % every != 0 {
                continue;
            }
            let Outlook::Expected(expected) = forecast.outlook() else {
                self.unfamiliar += 1;
                continue;
            };
            self.expected += 1;
            let high = expected.demand(1).memory.high;
            let weight = 1.0 / (steps.len() * later.len()) as f64;
            let mut passed_by = 0.0_f64;
            for (ahead, later) in later.iter().enumerate() {
                let Some(later) = later else { continue };
                let ahead = run.curve.step() * u32::try_from(ahead).unwrap();
                let step = ahead.as_secs() / PROFILE_STEP.as_secs();
                let room = high.at(step as usize) as f64 / GIB;
                let reached = later.memory as f64 / GIB;
                self.steps.step(weight, room, reached);
                self.fixed.step(weight, peak, reached);
                passed_by = passed_by.max(reached - room);
            }
            whole.push(passed_by == 0.0);
            if passed_by > 0.0 {
                self.passed_by.push(passed_by);
            }
            let ran = run.curve.step() * u32::try_from(at).unwrap();
            if let Some(by) = expected.end(1).late {
                late.push(ran + by + Duration::from_secs(1) >= active);
            }
        }
        self.whole.add_run(&whole);
        self.late.add_run(&late);
    }

    /// What `share` of the forecasts that were passed were passed by at
    /// most, in GiB.
    fn passed_by(&self, share: f64) -> f64 {
        let mut passed_by = self.passed_by.clone();
        passed_by.sort_by(f64::total_cmp);
        passed_by[((passed_by.len() - 1) as f64 * share) as usize]
    }
}

/// What a run whose curve has steps of `length` read in its step `at`.
fn reading(length: Duration, at: usize, step: &Step) -> Reading {
    Reading {
        at: length * u32::try_from(at).unwrap(),
        memory: step.memory,
        cpu: (step.millicores).map(|millicores| Cpu::Cores(f64::from(millicores) / 1000.0)),
        concurrency: step.concurrency,
        programs: step.programs.clone(),
        fifo: step.fifo,
    }
}

/// `high` holds in about as many steps as it says, in far less room than
/// the peak nine in ten earlier runs stayed within. Whole runs pass it
/// somewhere more often, mostly by little. `late` holds a little less often
/// than it says, as few runs tell when a run like none of them ends.
#[test]
fn recorded_runs_of_test_stay_within_their_high_as_often_as_it_says() {
    let calibration = Calibration::of(&Fixture::test_runs().runs);

    assert!(calibration.unfamiliar * 50 < calibration.expected);
    assert!((calibration.steps.held() - HIGH).abs() < 0.05);
    assert!(calibration.steps.room() < calibration.fixed.room() * 0.6);
    assert!(calibration.whole.of_runs() > 0.65);
    assert!(calibration.passed_by(0.5) < 1.0);
    assert!(calibration.late.of_runs() > 0.8);
}

/// Its largest miss is the runaway request's last run, which only the
/// runs of that request itself came near.
#[test]
fn recorded_runs_of_test_affected_stay_within_their_high_as_often_as_it_says() {
    let calibration = Calibration::of(&Fixture::test_affected_runs().runs);

    assert!(calibration.unfamiliar * 50 < calibration.expected);
    assert!((calibration.steps.held() - HIGH).abs() < 0.05);
    assert!(calibration.steps.room() < calibration.fixed.room());
    assert!(calibration.whole.of_runs() > 0.45);
    assert!(calibration.passed_by(0.5) < 1.0);
    assert!(calibration.late.of_runs() > 0.8);
}

/// A run of `test` of `seconds`, at `gib` throughout.
fn lasting(at: i64, seconds: u64, gib: f64) -> RunUsage {
    let mut recording = Recording::new(READ_STEP);
    for second in 0..seconds {
        recording.record(Reading {
            at: Duration::from_secs(second),
            memory: (gib * GIB) as u64,
            cpu: Some(Cpu::Cores(2.0)),
            concurrency: None,
            programs: Programs::new(),
            fifo: FifoUse::Unknown,
        });
    }
    RunUsage {
        ended_at: UnixTime::from_seconds(at),
        peak_memory: (gib * GIB) as u64,
        duration: Duration::from_secs(seconds),
        whole: true,
        oom_killed: false,
        estimate: None,
        pauses: Vec::new(),
        stop: None,
        curve: recording.curve(),
        after_stop: false,
        failed: false,
        shortfall: None,
        request: None,
        lesson: None,
        arguments: None,
    }
}

/// The outlook on the end of a run after `history` that has run for
/// `seconds` at `gib`.
fn end_after(history: &RunHistory, seconds: u64, gib: f64) -> End {
    let mut forecast = history.forecast(Asked::by_key(&test_command()));
    if seconds > 0 {
        let curve = lasting(0, seconds, gib).curve;
        for (at, step) in curve.steps().iter().enumerate() {
            let step = step.as_ref().unwrap();
            forecast.record(Reading {
                at: READ_STEP * u32::try_from(at).unwrap(),
                memory: step.memory,
                cpu: Some(Cpu::Cores(2.0)),
                concurrency: None,
                programs: Programs::new(),
                fifo: FifoUse::Unknown,
            });
        }
    }
    expected(&forecast).end(1)
}

/// `test` on one name: filtered runs with a median of 4 seconds, then full
/// ones of up to 995 seconds, as laptop recorded on 24 December 2026.
#[test]
fn runs_from_seconds_to_a_quarter_hour_are_told_apart_as_they_run() {
    let mut history = RunHistory::default();
    let short = [6, 4, 3, 4, 7, 4, 4, 6, 3, 4, 4];
    for (at, seconds) in (0..).zip(short) {
        record(&mut history, &test_command(), lasting(at, seconds, 1.0));
    }
    assert_eq!(median(&[3, 3, 4, 4, 4, 4, 4, 4, 6, 6, 7]), 4);
    assert!(end_after(&history, 0, 1.0).late.unwrap() < Duration::from_secs(20));

    // Nothing says how long a run takes that outlives them all.
    assert_eq!(end_after(&history, 120, 4.0).likely, None);

    // An interrupted overrun says that a run may last as long, not when
    // one ends.
    let interrupted = RunUsage {
        whole: false,
        ..lasting(20, 600, 4.0)
    };
    record(&mut history, &test_command(), interrupted);
    let after_overrun = end_after(&history, 120, 4.0);
    assert_eq!(after_overrun.likely, None, "{after_overrun:?}");

    for (at, seconds) in (30..).zip([700, 995, 640, 820]) {
        record(&mut history, &test_command(), lasting(at, seconds, 4.0));
    }
    let long = end_after(&history, 120, 4.0);
    let (likely, late) = (long.likely.unwrap(), long.late.unwrap());
    assert!(likely > Duration::from_secs(400), "{long:?}");
    assert!(late < Duration::from_secs(1500), "{long:?}");

    // The short runs' misses, as shares of 4 seconds, never scale the long
    // ones: today's estimate comes to 149,626 seconds after these.
    let more = [905, 760, 870, 690, 930, 810, 780, 850, 720, 900, 830, 795];
    for (at, seconds) in (40..).zip(more) {
        record(&mut history, &test_command(), lasting(at, seconds, 4.0));
        let waiting = end_after(&history, 0, 1.0);
        assert!(
            waiting.late.unwrap() < Duration::from_secs(1200),
            "{waiting:?}"
        );
    }
    let waiting = end_after(&history, 0, 1.0);
    assert!(
        waiting.likely.unwrap() > Duration::from_secs(600),
        "{waiting:?}"
    );
}

#[test]
fn a_command_s_family_is_similar_and_the_rest_of_the_repository_is_not() {
    let nextest = argv("cargo nextest run -E one");
    let relation = |key: &RunKey, other: &RunKey| relation(key, other).unwrap();

    assert_eq!(relation(&nextest, &nextest), Relation::Same);
    let filtered = argv("cargo nextest run -E other");
    assert_eq!(relation(&nextest, &filtered), Relation::Similar);
    assert_eq!(relation(&nextest, &argv("cargo doc")), Relation::Repository);
    assert_eq!(relation(&nextest, &test_command()), Relation::Repository);
    assert_eq!(
        relation(
            &test_command(),
            &RunKey::SeedBuild {
                cache: "target".to_owned()
            }
        ),
        Relation::Repository
    );
}

#[test]
fn a_ci_job_s_other_labels_tell_its_forecast_nothing() {
    let job = |name: &str, label: &str| RunKey::CiJob {
        workflow: "ci.yml".to_owned(),
        name: name.to_owned(),
        labels: vec![label.to_owned()].into(),
    };
    let full = job("rust", "shoal");

    assert_eq!(relation(&full, &job("rust", "docker")), None);
    assert_eq!(relation(&full, &full), Some(Relation::Same));
    let unrelated = job("docs", "docker");
    assert_eq!(relation(&full, &unrelated), Some(Relation::Repository));

    let follow = |other: &RunKey| {
        let mut history = RunHistory::default();
        for at in 0..4 {
            record(&mut history, other, lasting(at, 60, 3.0));
        }
        record(&mut history, &full, lasting(4, 60, 8.0));
        let forecast = expected(&history.forecast(Asked::by_key(&full)));
        forecast.demand(1).memory.high.at(0)
    };
    let mut alone = RunHistory::default();
    record(&mut alone, &full, lasting(4, 60, 8.0));
    let alone = expected(&alone.forecast(Asked::by_key(&full)));
    assert_eq!(
        follow(&job("rust", "docker")),
        alone.demand(1).memory.high.at(0)
    );
}

/// `run` of a configured command with or without `arguments`.
fn with(arguments: bool, run: RunUsage) -> RunUsage {
    RunUsage {
        arguments: Some(arguments),
        ..run
    }
}

fn asked(key: &RunKey, arguments: bool) -> Asked<'_> {
    Asked {
        key,
        arguments: Some(arguments),
    }
}

#[test]
fn a_filtered_test_and_the_full_suite_are_foreseen_apart() {
    let test = test_command();
    let mut history = RunHistory::default();
    for at in 0..8 {
        record(&mut history, &test, with(false, lasting(10 * at, 900, 6.0)));
        record(
            &mut history,
            &test,
            with(true, lasting(10 * at + 5, 6, 1.0)),
        );
    }

    let filtered = expected(&history.forecast(asked(&test, true)));
    let full = expected(&history.forecast(asked(&test, false)));

    assert!(filtered.end(1).likely.unwrap() < Duration::from_secs(60));
    assert!(full.end(1).likely.unwrap() > Duration::from_secs(600));
    assert_eq!(filtered.evidence().relation, Some(Relation::Same));
}

#[test]
fn runs_that_never_said_whether_they_had_arguments_are_similar_to_both() {
    let test = test_command();
    let mut history = RunHistory::default();
    for at in 0..4 {
        record(&mut history, &test, lasting(at, 60, 3.0));
    }

    for arguments in [true, false] {
        let next = expected(&history.forecast(asked(&test, arguments)));
        assert_eq!(next.evidence().relation, Some(Relation::Similar));
        assert_eq!(next.demand(1).memory.likely.at(0), 3 << 30);
    }
}

#[test]
fn similar_runs_fill_the_room_a_run_s_own_leave() {
    let test = test_command();
    let runs = |arguments: bool, count: i64| {
        (0..count).map(move |at| with(arguments, lasting(at, 10, 1.0)))
    };
    let read_with = |own: i64| {
        let kept: Vec<RunUsage> = runs(true, own).chain(runs(false, 30)).collect();
        let of_key = OfKey::of(asked(&test, true), &test, kept.iter().map(RunUsage::kept));
        let keys = [of_key.unwrap()];
        let (same, similar): (Vec<_>, Vec<_>) =
            read(&keys).partition(|(relation, _)| *relation == Relation::Same);
        (same.len(), similar.len())
    };

    assert_eq!(
        [0, 4, 15, 30].map(read_with),
        [(0, 20), (4, 16), (15, 10), (20, 10)]
    );
}

#[test]
fn a_command_s_first_run_is_foreseen_from_its_family() {
    let mut history = RunHistory::default();
    for at in 0..4 {
        record(
            &mut history,
            &argv("cargo nextest run -E one"),
            lasting(at, 60, 3.0),
        );
    }

    let similar = expected(&history.forecast(Asked::by_key(&argv("cargo nextest run -E two"))));
    let unrelated = history.forecast(Asked::by_key(&argv("cargo doc")));

    assert_eq!(similar.evidence().relation, Some(Relation::Similar));
    assert_eq!(similar.demand(1).memory.likely.at(0), 3 << 30);
    assert!(matches!(unrelated.outlook(), Outlook::Unfamiliar));
}

/// #6344: a link check under a second was held for the 2 GiB
/// the repository's other commands missed their estimates by.
#[test]
fn a_command_too_short_to_measure_takes_no_room_from_the_repository() {
    let mut history = RunHistory::default();
    for at in 0..6 {
        record(
            &mut history,
            &argv("make all"),
            lasting(at, 300, 2.0 + at as f64),
        );
    }
    let unmeasured = |at| lasting(at, 0, 0.0);
    record(&mut history, &argv("check-links"), unmeasured(10));

    let next = expected(&history.forecast(Asked::by_key(&argv("check-links"))));

    let high = next.demand(1).memory.high.at(0) as f64 / GIB;
    assert!(next.demand(1).memory.likely.at(0) < 100 << 20);
    assert!(high < 0.1, "{high}");
}

#[test]
fn a_short_command_that_grows_counts_at_what_it_holds() {
    let mut history = RunHistory::default();
    for at in 0..6 {
        record(&mut history, &test_command(), lasting(at, 0, 0.0));
    }

    let mut forecast = history.forecast(Asked::by_key(&test_command()));
    let grown = lasting(10, 180, 5.0);
    for (at, step) in grown.curve.steps().iter().enumerate() {
        forecast.record(reading(grown.curve.step(), at, step.as_ref().unwrap()));
    }

    let demand = expected(&forecast).demand(1);
    assert_eq!(demand.memory.likely.at(0), 5 << 30);
    assert!(demand.memory.high.highest() < 8 << 30, "{demand:?}");
}

#[test]
fn a_request_teaches_once_however_often_it_reran() {
    let ran = |request: &str| RunUsage {
        request: Some(request.into()),
        ..lasting(0, 60, 1.0)
    };
    let teacher = |run: RunUsage| {
        let mut history = RunHistory::default();
        history.record(&test_command(), &lasting(0, 60, 1.0));
        RunUsage {
            lesson: history.lesson(&test_command(), &run),
            ..run
        }
    };
    let runs = [ran("one"), ran("one"), ran("two")].map(teacher);
    assert!(runs.iter().all(|run| run.lesson.is_some()));
    let key = test_command();
    let of_key = OfKey::of(Asked::by_key(&key), &key, runs.iter().map(RunUsage::kept));

    assert_eq!(lessons(&[of_key.unwrap()]).len(), 2);
}

/// #6440: today's estimate counts each of these requests after the runaway
/// one at 7 to 62 GiB.
#[test]
fn a_runaway_request_among_ten_sets_no_later_one_s_room() {
    let runs = Fixture::test_affected_runs().runs;
    let of_runaway = |run: &FixtureRun| run.request.is_some();
    let first = runs.iter().position(of_runaway).unwrap();
    let last = runs.iter().rposition(of_runaway).unwrap();
    let mut history = RunHistory::default();
    for run in &runs[first - 9..=last] {
        record(&mut history, &test_command(), run.usage());
    }

    for run in &runs[last + 1..last + 5] {
        let next = expected(&history.forecast(Asked::by_key(&test_command()))).demand(1);
        let high = next.memory.high.highest() as f64 / GIB;
        assert!(high < 8.0, "{high}");
        record(&mut history, &test_command(), run.usage());
    }
}
