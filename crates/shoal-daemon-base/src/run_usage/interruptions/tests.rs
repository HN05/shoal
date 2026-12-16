use super::*;
use crate::time::UnixTime;
use shoal_curves::Curve;

/// A whole run that took `seconds` and succeeded.
fn ran(seconds: u64) -> StoredRun {
    StoredRun {
        ended_at: UnixTime::from_seconds(1),
        peak_memory: 1 << 30,
        duration: Some(seconds),
        whole: true,
        oom_killed: false,
        estimate: None,
        pauses: Vec::new(),
        stop: None,
        curve: Curve::default(),
        after_stop: false,
        failed: false,
        shortfall: None,
    }
}

fn after_stop(seconds: u64) -> StoredRun {
    StoredRun {
        after_stop: true,
        ..ran(seconds)
    }
}

fn failed(run: StoredRun) -> StoredRun {
    StoredRun {
        failed: true,
        ..run
    }
}

fn paused(run: StoredRun) -> StoredRun {
    StoredRun {
        pauses: vec![30],
        ..run
    }
}

#[test]
fn a_stop_keeps_the_share_of_a_whole_run_its_reruns_no_longer_take() {
    let runs = [ran(600), ran(600), ran(600)]
        .into_iter()
        .chain([after_stop(150), after_stop(150), after_stop(150)])
        .collect::<Vec<_>>();

    assert_eq!(of_runs(&runs).kept_by_stop, Some(0.75));
}

#[test]
fn a_stop_keeps_nothing_known_before_enough_runs_after_a_stop() {
    let runs = [
        ran(600),
        ran(600),
        ran(600),
        after_stop(150),
        after_stop(150),
    ];

    assert_eq!(of_runs(&runs).kept_by_stop, None);
}

#[test]
fn failed_runs_tell_nothing_of_what_a_stop_keeps() {
    let failing = || failed(after_stop(10));
    let runs = [ran(600), ran(600), ran(600)]
        .into_iter()
        .chain([after_stop(600), failing(), failing(), failing()])
        .collect::<Vec<_>>();

    assert_eq!(of_runs(&runs).kept_by_stop, None);
}

#[test]
fn a_pause_risks_how_much_more_often_paused_runs_fail() {
    let runs = [
        paused(failed(ran(60))),
        paused(failed(ran(60))),
        paused(ran(60)),
        paused(ran(60)),
        failed(ran(60)),
        ran(60),
        ran(60),
        ran(60),
    ];

    assert_eq!(of_runs(&runs).failed_by_pause, Some(0.25));
}

#[test]
fn a_pause_risks_nothing_known_before_enough_paused_runs() {
    let runs = [paused(failed(ran(60))), paused(failed(ran(60))), ran(60)];

    assert_eq!(of_runs(&runs).failed_by_pause, None);
}
