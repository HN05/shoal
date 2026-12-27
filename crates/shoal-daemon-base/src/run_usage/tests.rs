use super::*;
use rusqlite::Connection;
use shoal_curves::{CpuCounter, READ_STEP, Reading, Recording};
use shoal_protocol::runs::{Estimate, EstimateSource, ExpectedDuration, Margin};
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;
use std::path::Path;

const GIB: u64 = 1 << 30;

/// A store with one repository, `repo`.
fn database() -> Connection {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let repository = test_support::repository("repo", Path::new("/repo"));
    shoal_store::test_support::seeded(&mut db, |tx| seeds::repository(tx, &repository)).unwrap();
    db
}

fn repository() -> RepositoryId {
    RepositoryId::from("repo")
}

fn seed_build() -> RunKey {
    warming("target")
}

fn warming(cache: &str) -> RunKey {
    RunKey::SeedBuild {
        cache: cache.into(),
    }
}

fn job(name: &str) -> RunKey {
    job_on(name, &["shoal"])
}

/// The CI job `name` that asks its runner for `labels`.
fn job_on(name: &str, labels: &[&str]) -> RunKey {
    RunKey::CiJob {
        workflow: "ci.yml".into(),
        name: name.into(),
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
    }
}

/// A run that ended at `ended_at` seconds, reaching `peak` bytes.
fn run(ended_at: i64, peak: u64) -> RunUsage {
    RunUsage {
        ended_at: UnixTime::from_seconds(ended_at),
        peak_memory: peak,
        duration: Duration::from_secs(600),
        whole: true,
        oom_killed: false,
        estimate: None,
        pauses: Vec::new(),
        stop: None,
        curve: Curve::default(),
        after_stop: false,
        failed: false,
        shortfall: None,
        request: None,
        lesson: None,
        arguments: None,
    }
}

/// Keep `runs` of the job `rust`, the last one latest.
fn record(db: &shoal_store::Write<'_>, runs: impl IntoIterator<Item = RunUsage>) {
    for run in runs {
        record_run(db, &repository(), &job("rust"), &run);
    }
}

fn estimate(db: &shoal_store::Write<'_>) -> Option<Estimate> {
    expected_memory(&db.state(), &repository(), &job("rust"), None)
}

fn memory(db: &shoal_store::Write<'_>) -> Option<u64> {
    estimate(db).map(|estimate| estimate.memory)
}

/// The seconds of placement's demand window, past which runs the estimate
/// does not read go.
fn window() -> i64 {
    DEMAND_WINDOW.as_secs() as i64
}

fn kept_runs(db: &shoal_store::Write<'_>) -> usize {
    super::kept_runs(&db.state())
}

/// A run that ended at `ended_at` seconds, reaching `peak` bytes, which
/// protection stopped.
fn stopped(ended_at: i64, peak: u64) -> RunUsage {
    RunUsage {
        whole: false,
        stop: Some(RunStop::Protection),
        ..run(ended_at, peak)
    }
}

#[test]
fn a_key_is_unknown_until_its_runs_make_a_prediction_error() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    assert_eq!(estimate(db), None);

    record(db, [run(1, 10 * GIB)]);
    assert_eq!(estimate(db), None, "one run predicts nothing it can miss");

    record(db, [run(2, 10 * GIB)]);
    let margin = Some(Margin {
        memory: 0,
        errors: EstimateSource::Repository,
    });
    let duration = Some(ExpectedDuration {
        seconds: 600,
        margin: 0,
        source: EstimateSource::Own,
        errors: EstimateSource::Repository,
    });
    let expected = Estimate {
        memory: 10 * GIB,
        source: EstimateSource::Own,
        margin,
        duration,
    };
    assert_eq!(estimate(db), Some(expected));
}

#[test]
fn a_key_s_duration_reads_its_whole_runs_less_their_pauses() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let paused = RunUsage {
        duration: Duration::from_secs(900),
        pauses: vec![Duration::from_secs(200), Duration::from_secs(100)],
        ..run(2, 10 * GIB)
    };
    let cut_short = RunUsage {
        duration: Duration::from_secs(30),
        ..stopped(3, 12 * GIB)
    };
    record(db, [run(1, 10 * GIB), paused, cut_short]);

    let duration = estimate(db).and_then(|estimate| estimate.duration);

    let seconds = duration.map(|duration| (duration.seconds, duration.margin));
    assert_eq!(seconds, Some((600, 0)), "{duration:?}");
}

#[test]
fn a_key_s_duration_takes_its_margin_from_how_far_its_durations_missed() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let lasting = |at: i64, seconds| RunUsage {
        duration: Duration::from_secs(seconds),
        ..run(at, 8 * GIB)
    };
    let seconds = [600, 900, 600, 900, 600, 900, 600, 900, 600, 900, 600, 900];
    record(
        db,
        (0..).zip(seconds).map(|(at, seconds)| lasting(at, seconds)),
    );

    let estimate = estimate(db).unwrap();

    let duration = estimate.duration.unwrap();
    assert_eq!(duration.errors, EstimateSource::Own);
    assert!(duration.margin > 0, "{estimate:?}");
    assert_eq!(estimate.margin.map(|margin| margin.memory), Some(0));
}

#[test]
fn a_key_with_its_own_errors_sets_its_margin_by_them() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let peaks = [10, 12, 10, 12, 10, 12, 10, 12, 10, 12, 10, 12];
    record(db, (0..).zip(peaks).map(|(at, peak)| run(at, peak * GIB)));

    let estimate = estimate(db).unwrap();

    let margin = estimate.margin.unwrap();
    assert_eq!(margin.errors, EstimateSource::Own);
    assert_eq!(estimate.central(), 11 * GIB);
    assert!(margin.memory > 0, "{estimate:?}");
}

#[test]
fn a_key_with_few_errors_borrows_its_repository_s() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let docs = (0..12).map(|at| run(at, if at % 2 == 0 { GIB } else { 2 * GIB }));
    for run in docs {
        record_run(db, &repository(), &job("docs"), &run);
    }
    record(db, [run(20, 10 * GIB), run(21, 10 * GIB)]);

    let estimate = estimate(db).unwrap();

    let margin = estimate.margin.unwrap();
    assert_eq!(margin.errors, EstimateSource::Repository);
    assert!(margin.memory > 0, "{estimate:?}");
}

#[test]
fn a_protection_stop_raises_the_estimate_above_its_peak() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..4).map(|at| run(at, 8 * GIB)));
    assert_eq!(memory(db), Some(8 * GIB));

    record(db, [stopped(20, 12 * GIB)]);
    let raised = memory(db);
    assert!(raised > Some(12 * GIB), "{raised:?}");

    // A whole run says what the job needs, so the floor goes, but the
    // stop's error keeps the margin up.
    record(db, [run(window() + 21, 8 * GIB)]);
    let after = memory(db);
    assert!(after > Some(8 * GIB) && after < raised, "{after:?}");
}

#[test]
fn a_run_the_oom_killer_hit_bounds_the_estimate_from_below() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..3).map(|at| run(at, 4 * GIB)));
    let oom_killed = RunUsage {
        whole: false,
        oom_killed: true,
        ..run(3, 10 * GIB)
    };
    record(db, [oom_killed]);
    assert!(memory(db) > Some(10 * GIB), "{:?}", estimate(db));
}

#[test]
fn a_run_cut_short_within_its_estimate_counts_for_nothing() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..3).map(|at| run(at, 4 * GIB)));
    let cut_short = RunUsage {
        whole: false,
        estimate: Some(32 * GIB),
        stop: Some(RunStop::Other),
        ..run(3, 30 * GIB)
    };
    record(db, [cut_short]);
    assert_eq!(memory(db), Some(4 * GIB));
}

#[test]
fn every_stop_past_the_estimate_raises_the_next_above_its_peak() {
    const MIB: u64 = 1 << 20;
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..4).map(|at| run(at, 6_861 * MIB)));
    let stops = [
        (RunStop::Displaced, 10_957 * MIB),
        (RunStop::LongPause, 11_162 * MIB),
        (RunStop::Other, 10_650 * MIB),
    ];
    for (at, (stop, peak)) in (10..).zip(stops) {
        let stopped = RunUsage {
            whole: false,
            estimate: Some(6_861 * MIB),
            stop: Some(stop),
            ..run(at, peak)
        };
        record(db, [stopped]);
        let next = memory(db);
        assert!(next > Some(peak), "after {stop:?} at {peak}: {next:?}");
    }
}

#[test]
fn only_the_latest_runs_an_estimate_reads_are_kept_whatever_their_age() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, [run(1, 40 * GIB)]);
    // After the window a median reads, so only an estimate could read it.
    let later = MEDIAN_WINDOW.as_secs() as i64;
    let runs = OBSERVED_RUNS as i64;
    record(db, (2..=runs + 1).map(|n| run(later + n, 10 * GIB)));
    assert_eq!(memory(db), Some(10 * GIB));
    assert_eq!(kept_runs(db), OBSERVED_RUNS);
}

/// `run` with a curve of one read at its peak that ran `jobs`.
fn at_jobs(run: RunUsage, jobs: u32) -> RunUsage {
    let mut recording = Recording::new(READ_STEP);
    recording.record(Reading {
        at: Duration::ZERO,
        memory: run.peak_memory,
        cpu: None,
        concurrency: Some(jobs),
        programs: Default::default(),
        fifo: shoal_curves::FifoUse::Unknown,
    });
    RunUsage {
        curve: recording.curve(),
        ..run
    }
}

#[test]
fn a_stop_no_whole_run_cleared_is_kept_and_holds_its_floor_whatever_its_age() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let stopped = RunUsage {
        request: Some("stopped".into()),
        ..at_jobs(stopped(1, 20 * GIB), 8)
    };
    record(db, [stopped]);
    let later = MEDIAN_WINDOW.as_secs() as i64;
    let runs = OBSERVED_RUNS as i64 + 5;
    record(db, (2..=runs).map(|n| at_jobs(run(later + n, GIB), 1)));

    let rerun_of = ExecutionId::from("stopped");
    let jobs = expected_jobs(&db.state(), &repository(), &job("rust"), Some(&rerun_of));

    let floors = jobs.model.expect("its runs at one job fit").floors;
    assert_eq!((floors.at(1), floors.at(8)), (0, 20 * GIB));
}

#[test]
fn a_key_that_has_not_run_for_the_kept_period_is_forgotten() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, [run(1, 10 * GIB), run(2, 10 * GIB)]);
    let later = 3 + i64::try_from(KEPT_FOR.as_secs()).unwrap();
    record_run(db, &repository(), &job("docs"), &run(later, GIB));
    assert_eq!(estimate(db), None);
    assert_eq!(kept_runs(db), 1);
}

#[test]
fn a_command_by_name_and_one_by_arguments_keep_their_own_estimates() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let named = RunKey::Command(CommandKey::Named("test".into()));
    let argv = RunKey::Command(CommandKey::Argv(vec!["test".into()]));
    for at in [1, 2] {
        record_run(db, &repository(), &named, &run(at, 8 * GIB));
        record_run(db, &repository(), &argv, &run(at, GIB));
        record_run(db, &repository(), &seed_build(), &run(at, 12 * GIB));
    }
    let central = |key| {
        let estimate = expected_memory(&db.state(), &repository(), key, None);
        estimate.map(|estimate| estimate.central())
    };
    assert_eq!(central(&named), Some(8 * GIB));
    assert_eq!(central(&argv), Some(GIB));
    assert_eq!(central(&seed_build()), Some(12 * GIB));
}

#[test]
fn each_cache_s_warming_keeps_its_own_estimate() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    for at in [1, 2] {
        record_run(db, &repository(), &warming("target"), &run(at, 12 * GIB));
        record_run(db, &repository(), &warming("node"), &run(at, GIB));
    }
    let central = |cache| {
        let estimate = expected_memory(&db.state(), &repository(), &warming(cache), None);
        estimate.map(|estimate| estimate.central())
    };
    assert_eq!(central("target"), Some(12 * GIB));
    assert_eq!(central("node"), Some(GIB));
    assert_eq!(central("go"), None);
}

/// A whole run of `seconds` that ended at `ended_at`.
fn lasting(ended_at: i64, seconds: u64) -> RunUsage {
    RunUsage {
        duration: Duration::from_secs(seconds),
        ..run(ended_at, GIB)
    }
}

#[test]
fn a_keys_median_reads_its_whole_runs_since_the_window_began() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let cut_short = RunUsage {
        whole: false,
        ..lasting(20, 1)
    };
    let oom_killed = RunUsage {
        oom_killed: true,
        ..lasting(21, 1)
    };
    // The run before the window, and those cut short or OOM killed, are
    // left out.
    record(db, [lasting(5, 1000), lasting(10, 100), lasting(11, 300)]);
    record(
        db,
        [cut_short, oom_killed, lasting(12, 200), lasting(13, 600)],
    );
    record_run(db, &repository(), &seed_build(), &lasting(14, 90));
    let now = UnixTime::from_seconds(10) + MEDIAN_WINDOW;
    let medians = median_durations(&db.state(), now);
    let medians: Vec<(&str, u64)> = (medians.iter())
        .map(|median| (median.run.as_str(), median.seconds))
        .collect();
    assert_eq!(
        medians,
        [
            (r#"ci_job ["ci.yml","rust",["shoal"]]"#, 250),
            (r#"seed_build {"cache":"target"}"#, 90)
        ]
    );
    let seed = median_duration(&db.state(), (&repository(), &seed_build()), now);
    assert_eq!(seed, Some(Duration::from_secs(90)));
}

#[test]
fn a_keys_median_reads_every_whole_run_of_the_window_beyond_those_an_estimate_reads() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let window = MEDIAN_WINDOW.as_secs() as i64;
    // Long runs well before the window, then many short runs across it.
    record(db, (0..20).map(|at| lasting(at, 1000)));
    let start = window + 100;
    record(db, (0..70).map(|at| lasting(start + at, 600)));
    record(db, (70..100).map(|at| lasting(start + at, 100)));
    let now = UnixTime::from_seconds(start + 100);
    let medians = median_durations(&db.state(), now);
    assert_eq!(medians[0].seconds, 600);
    // Runs before the window go once an estimate reads them no more.
    assert_eq!(kept_runs(db), 100);
}

#[test]
fn placement_reads_every_run_of_its_window_beside_the_estimate_s() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (1..=40).map(|n| run(n, GIB)));
    assert_eq!(kept_runs(db), 40);
    record_run(db, &repository(), &seed_build(), &run(41, GIB));

    let busy = busy_since(&db.state(), UnixTime::from_seconds(11));
    assert_eq!(
        busy.get(&repository()),
        Some(&Duration::from_secs(30 * 600))
    );
}

/// The runs of keys as their records keep them, one key of each kind.
pub(super) fn runs() -> Vec<StoredRuns> {
    let runs = serde_json::json!([
        {
            "repository_id": "repo", "kind": "ci_job", "key": ["ci.yml", "rust", ["linux", "shoal"]],
            "runs": [
                {"ended_at": 2, "peak_memory": 900, "duration": null, "whole": true, "oom_killed": false, "estimate": null, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
                {"ended_at": 1, "peak_memory": 100, "duration": 10, "whole": false, "oom_killed": true, "estimate": null, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
            ],
        },
        {
            "repository_id": "repo", "kind": "command", "key": {"named": "test"},
            "runs": [
                {"ended_at": 6, "peak_memory": 1500, "duration": 600, "whole": false, "oom_killed": false, "estimate": 2000, "pauses": [30, 45], "stop": "other", "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
                {"ended_at": 5, "peak_memory": 1500, "duration": 600, "whole": false, "oom_killed": false, "estimate": 2000, "pauses": [30, 45], "stop": "long_pause", "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
                {"ended_at": 4, "peak_memory": 1500, "duration": 600, "whole": false, "oom_killed": false, "estimate": 2000, "pauses": [30, 45], "stop": "displaced", "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
                {"ended_at": 3, "peak_memory": 1500, "duration": 600, "whole": false, "oom_killed": false, "estimate": 2000, "pauses": [30, 45], "stop": "protection", "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
                {"ended_at": 2, "peak_memory": 1500, "duration": 600, "whole": true, "oom_killed": false, "estimate": 2000, "pauses": [30, 45], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
                {"ended_at": 1, "peak_memory": 100, "duration": 10, "whole": true, "oom_killed": false, "estimate": null, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null},
            ],
        },
        {
            "repository_id": "repo", "kind": "command",
            "key": {"argv": ["cargo", "nextest", "run", "-E", "test(a)"]},
            "family": ["cargo", "nextest", "run"],
            "runs": [{"ended_at": 1, "peak_memory": 100, "duration": 10, "whole": true, "oom_killed": false, "estimate": null, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null}],
        },
        {
            "repository_id": "repo", "kind": "command", "key": {"named": "build"},
            "runs": [{"ended_at": 1, "peak_memory": 100, "duration": 10, "whole": true, "oom_killed": false, "estimate": null, "pauses": [], "stop": null, "curve": {"step_seconds": 5, "programs": ["rustc"], "steps": [[100, 1500, 4, [[0, 2]], "unknown"], null]}, "after_stop": false, "failed": false, "shortfall": 600, "request": null}],
        },
        {
            "repository_id": "other", "kind": "command", "key": {"named": "build"},
            "runs": [{"ended_at": 1, "peak_memory": 300, "duration": 10, "whole": true, "oom_killed": false, "estimate": null, "pauses": [], "stop": null, "curve": {"step_seconds": 5, "programs": [], "steps": [[200, null, 2, [], "read"], [300, null, 2, [], "ignored"]]}, "after_stop": false, "failed": false, "shortfall": null, "request": null}],
        },
        {
            "repository_id": "repo", "kind": "seed_build", "key": {"cache": "target"},
            "runs": [{"ended_at": 1, "peak_memory": 100, "duration": 10, "whole": true, "oom_killed": false, "estimate": null, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null}],
        },
        {
            "repository_id": "repo", "kind": "command", "key": {"named": "rerun"},
            "runs": [{"ended_at": 2, "peak_memory": 1200, "duration": 30, "whole": true, "oom_killed": false, "estimate": 1000, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": true, "failed": false, "shortfall": null, "request": "first"}],
        },
        {
            "repository_id": "repo", "kind": "command", "key": {"named": "taught"},
            "runs": [{"ended_at": 2, "peak_memory": 1200, "duration": 30, "whole": true, "oom_killed": false, "estimate": 1000, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": false, "failed": false, "shortfall": null, "request": null, "lesson": {"resembled": [0.75, null, 0.25], "losses": [[0.5, 0.5, 0.5, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5, 0.5, 0.5]]}}],
        },
        {
            "repository_id": "repo", "kind": "command", "key": {"named": "slice"},
            "runs": [{"ended_at": 2, "peak_memory": 1200, "duration": 30, "whole": true, "oom_killed": false, "estimate": 1000, "pauses": [], "stop": null, "curve": {"step_seconds": 0, "programs": [], "steps": []}, "after_stop": true, "failed": false, "shortfall": null, "request": "first", "arguments": true}],
        },
    ]);
    serde_json::from_value(runs).unwrap()
}

/// A run that ended at `ended_at` seconds, within its estimate, which an
/// estimate reads when `observed`, as a whole run, and a median when
/// `timed` too.
fn kept(ended_at: i64, observed: bool, timed: bool) -> StoredRun {
    StoredRun {
        ended_at: UnixTime::from_seconds(ended_at),
        peak_memory: GIB,
        duration: timed.then_some(1),
        whole: observed,
        oom_killed: false,
        estimate: Some(GIB),
        pauses: Vec::new(),
        stop: None,
        curve: Curve::default(),
        after_stop: false,
        failed: false,
        shortfall: None,
        request: None,
        lesson: None,
        arguments: None,
    }
}

/// A curve of three steps, the second without a reading.
fn curve() -> Curve {
    let mut recording = Recording::new(READ_STEP);
    let mut counter = CpuCounter::default();
    for (second, memory) in [(1, 60), (2, 100), (11, 80)] {
        let at = Duration::from_secs(second);
        recording.record(Reading {
            at,
            memory,
            cpu: counter.used(at, at),
            concurrency: Some(4),
            programs: [("rustc".to_owned(), 2)].into(),
            fifo: shoal_curves::FifoUse::Read,
        });
    }
    recording.curve()
}

#[test]
fn a_run_keeps_its_curve() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let run = RunUsage {
        curve: curve(),
        ..run(1, GIB)
    };
    record(db, [run.clone()]);
    let kept = runs_since(&db.state(), UnixTime::EPOCH).unwrap();
    assert_eq!(
        kept.iter().map(|run| &run.usage).collect::<Vec<_>>(),
        [&run]
    );
}

#[test]
fn many_filtered_runs_leave_the_full_suite_s_for_its_forecast() {
    let with = |ended_at: i64, arguments: bool| StoredRun {
        arguments: Some(arguments),
        ..kept(ended_at, true, true)
    };
    let filtered = (0..60).map(|at| with(100 - at, true));
    let full = (0..30).map(|at| with(30 - at, false));
    let runs: Vec<StoredRun> = filtered.chain(full).collect();
    let since = UnixTime::from_seconds(1000);

    let unread = unread(&runs, since, since);

    // The latest 40 set the estimate, and the latest 20 full ones their
    // forecast.
    let expected: Vec<usize> = (40..60).chain(80..90).collect();
    assert_eq!(unread, expected);
}

#[test]
fn runs_no_estimate_median_or_demand_reads_are_unread() {
    let (median_since, demand_since) = (UnixTime::from_seconds(50), UnixTime::from_seconds(100));
    // Latest first: a recent whole run, a short one before the demand
    // window, an untimed whole run in the median's window and an old one.
    let mut runs = vec![
        kept(200, true, true),
        kept(90, false, true),
        kept(60, true, false),
        kept(10, true, true),
    ];
    runs.extend((0..OBSERVED_RUNS).map(|_| kept(5, true, true)));
    let unread = unread(&runs, median_since, demand_since);
    let mut expected = vec![1];
    expected.extend(4 + OBSERVED_RUNS - 3..4 + OBSERVED_RUNS);
    assert_eq!(unread, expected);
}

#[test]
fn a_key_without_a_run_an_estimate_reads_keeps_its_other_runs() {
    let runs = [kept(10, false, true), kept(5, false, true)];
    let since = UnixTime::from_seconds(100);
    assert_eq!(unread(&runs, since, since), Vec::<usize>::new());
}

#[test]
fn runs_read_back_with_their_key_estimate_pauses_and_stop() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let stopped = RunUsage {
        whole: false,
        estimate: Some(4 * GIB),
        pauses: vec![Duration::from_secs(30)],
        stop: Some(RunStop::LongPause),
        ..run(20, 5 * GIB)
    };
    let command = RunKey::Command(CommandKey::Named("test".into()));
    record(db, [run(10, GIB)]);
    record_run(db, &repository(), &command, &stopped);

    let runs = runs_since(&db.state(), UnixTime::from_seconds(15)).unwrap();

    let expected = RecordedRun {
        repository: repository(),
        key: command,
        usage: stopped,
    };
    assert_eq!(runs, [expected]);
}

#[test]
fn a_running_run_is_matched_against_the_curves_of_whole_runs_the_latest_first() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let with_curve = |ended_at, peak| RunUsage {
        curve: curve(),
        ..run(ended_at, peak)
    };
    let killed = RunUsage {
        oom_killed: true,
        ..with_curve(4, 4 * GIB)
    };
    let cut_short = RunUsage {
        curve: curve(),
        ..stopped(3, 3 * GIB)
    };
    record(
        db,
        [
            with_curve(1, GIB),
            run(2, GIB),
            cut_short,
            killed,
            with_curve(5, GIB),
        ],
    );
    let curves = earlier_curves(&db.state(), &repository(), &job("rust"));
    assert_eq!(curves, [curve(), curve()]);
}

#[test]
fn a_key_s_predictions_miss_by_its_predicted_runs_shortfalls_stopped_ones_included() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let missed = |ended_at, shortfall| RunUsage {
        shortfall: Some(shortfall),
        ..run(ended_at, GIB)
    };
    let cut_short = RunUsage {
        shortfall: Some(50),
        ..stopped(5, GIB)
    };
    let missed_by = || predictions_miss_by(&db.state(), &repository(), &job("rust"));
    record(db, (1..=4).map(|n: i64| missed(n, 10 * n.unsigned_abs())));
    record(db, [cut_short, run(6, GIB)]);
    record(db, (7..=11).map(|n: i64| missed(n, 10 * n.unsigned_abs())));
    let ten = missed_by();
    record(db, [missed(12, 120)]);

    // Of 11 requests, the 0.9 quantile no longer reads the largest.
    assert_eq!(ten, None, "too few to tell");
    assert_eq!(missed_by(), Some(110));
}

#[test]
fn a_request_s_reruns_miss_once_by_the_most_of_them() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let missed = |ended_at, shortfall, request: &str| RunUsage {
        shortfall: Some(shortfall),
        request: Some(request.into()),
        ..run(ended_at, GIB)
    };
    record(db, (1..=10).map(|n| missed(n, 10, &format!("request {n}"))));
    record(
        db,
        [(11, 100), (12, 500), (13, 300)].map(|(n, by)| missed(n, by, "rerun")),
    );

    let missed_by = predictions_miss_by(&db.state(), &repository(), &job("rust"));

    assert_eq!(
        missed_by,
        Some(10),
        "ten requests that missed by 10, one by 500"
    );
}

mod labels;
