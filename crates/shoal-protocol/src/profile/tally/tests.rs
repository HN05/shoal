use std::time::Duration;

use super::*;

fn millis(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn totals_sum_each_kind_apart() {
    let mut tally = Tally::default();
    tally.add(Kind::StoreRun, millis(3), || Source::Named("a"));
    tally.add(Kind::StoreRun, millis(4), || Source::Named("b"));
    tally.add(Kind::GateWait, millis(5), || Source::Named("git"));

    assert_eq!(tally.total(Kind::StoreRun), millis(7));
    assert_eq!(tally.total(Kind::GateWait), millis(5));
    assert_eq!(tally.total(Kind::Subprocess), Duration::ZERO);
}

#[test]
fn keeps_the_slowest_steps_slowest_first() {
    let mut tally = Tally::default();
    for ms in [4, 9, 1, 7, 2, 8, 3] {
        tally.add(Kind::Subprocess, millis(ms), || {
            Source::Text(ms.to_string())
        });
    }

    let kept: Vec<_> = (tally.slowest().into_iter())
        .map(|step| step.source.to_string())
        .collect();
    assert_eq!(kept, ["9", "8", "7", "4", "3"]);
}

#[test]
fn names_a_step_only_when_kept() {
    let mut tally = Tally::default();
    for _ in 0..SLOWEST {
        tally.add(Kind::StoreRun, millis(10), || Source::Named("kept"));
    }

    tally.add(Kind::StoreRun, millis(1), || {
        panic!("a faster step is not named")
    });

    assert_eq!(tally.total(Kind::StoreRun), millis(51));
}

#[test]
fn own_work_leaves_out_holding_a_gate() {
    let mut tally = Tally::default();
    tally.add(Kind::GateHold, millis(20), || Source::Named("git"));
    tally.add(Kind::Subprocess, millis(15), || Source::Named("git fetch"));
    tally.add(Kind::GateWait, millis(5), || Source::Named("git"));

    assert_eq!(tally.own_work(), millis(20));
}
