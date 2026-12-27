use proptest::prelude::*;

use super::*;

const MIB: u64 = 1 << 20;

const NOW: UnixTime = UnixTime::from_seconds(1_798_000_000);

fn pause(at: UnixTime, held: u64, freed: u64, millis: u64) -> Relief {
    Relief {
        at,
        action: Action::Pause,
        short: true,
        held: held * MIB,
        freed: freed * MIB,
        took: Duration::from_millis(millis),
        finished: true,
    }
}

fn wanted(held: u64, seconds: u64) -> Wanted {
    Wanted {
        action: Action::Pause,
        short: true,
        held: held * MIB,
        within: Duration::from_secs(seconds),
    }
}

fn thrice(relief: Relief) -> Reliefs {
    let mut reliefs = Reliefs::default();
    (0..3).for_each(|_| reliefs.count(relief));
    reliefs
}

/// `scripts/measure_pressure.py response`, with swap at 150 and at 20 MiB/s and
/// without any.
#[test]
fn swap_decides_what_a_pause_frees_in_time() {
    let now = NOW;
    let frees = |freed, millis, seconds| {
        let reliefs = thrice(pause(now, 501, freed, millis));
        reliefs.frees_within(wanted(501, seconds), now).unwrap() / MIB
    };
    assert_eq!(frees(491, 3170, 5), 491);
    assert_eq!(frees(385, 19_060, 5), 100);
    assert_eq!(frees(385, 19_060, 30), 385);
    assert_eq!(frees(0, 0, 30), 0);
}

#[test]
fn a_stop_frees_everything_once_its_slowest_exit_passed_and_nothing_before() {
    let now = NOW;
    let mut reliefs = Reliefs::default();
    for millis in [100, 2000, 300] {
        reliefs.count(Relief {
            action: Action::Stop,
            ..pause(now, 100, 100, millis)
        });
    }
    let frees = |held, seconds| {
        let wanted = Wanted {
            action: Action::Stop,
            ..wanted(held, seconds)
        };
        reliefs.frees_within(wanted, now).unwrap() / MIB
    };
    assert_eq!(frees(8192, 5), 8192);
    assert_eq!(frees(8192, 2), 8192);
    assert_eq!(frees(100, 1), 0);
}

#[test]
fn a_pause_cut_short_slows_the_prediction_without_limiting_its_share() {
    let now = NOW;
    let mut reliefs = thrice(pause(now, 100, 90, 1000));
    reliefs.count(Relief {
        finished: false,
        ..pause(now, 100, 20, 10_000)
    });
    let frees = |seconds| reliefs.frees_within(wanted(100, seconds), now).unwrap() / MIB;
    assert_eq!(frees(10), 20);
    assert_eq!(frees(20), 40);
    assert_eq!(frees(60), 90);
}

#[test]
fn pauses_that_were_all_cut_short_predict_nothing_and_push_out_no_other() {
    let now = NOW;
    let cut = Relief {
        finished: false,
        ..pause(now, 4096, 1024, 16_000)
    };
    let mut reliefs = Reliefs::default();
    (0..KEPT).for_each(|_| reliefs.count(cut));
    assert_eq!(reliefs.frees_within(wanted(4096, 64), now), None);
    let mut reliefs = thrice(pause(now, 4096, 2048, 1000));
    (0..KEPT).for_each(|_| reliefs.count(cut));
    let spread = reliefs.spread(wanted(4096, 64), now).unwrap();
    assert_eq!((spread.least, spread.most), (2048 * MIB, 2048 * MIB));
}

#[test]
fn nobody_plans_on_what_was_not_measured_alike_and_lately() {
    let now = NOW;
    let mut reliefs = Reliefs::default();
    for count in 0..3 {
        assert_eq!(reliefs.frees_within(wanted(100, 9), now), None, "{count}");
        reliefs.count(pause(now, 100, 80, 1000));
    }
    assert_eq!(reliefs.frees_within(wanted(100, 9), now), Some(80 * MIB));
    let (stop, ample) = (Action::Stop, false);
    let other = [
        Wanted {
            action: stop,
            ..wanted(100, 9)
        },
        Wanted {
            short: ample,
            ..wanted(100, 9)
        },
    ];
    for wanted in other {
        assert_eq!(reliefs.frees_within(wanted, now), None, "{wanted:?}");
    }
    let later = UnixTime::from_seconds(now.seconds() + 7 * 24 * 3600);
    assert_eq!(reliefs.frees_within(wanted(100, 9), later), None);
}

#[test]
fn the_worst_of_the_latest_measurements_decides() {
    let now = NOW;
    let mut reliefs = Reliefs::default();
    reliefs.count(pause(now, 100, 10, 1000));
    (1..KEPT).for_each(|_| reliefs.count(pause(now, 100, 90, 1000)));
    let spread = |reliefs: &Reliefs| reliefs.spread(wanted(100, 9), now).unwrap();
    let (least, most) = (10 * MIB, 90 * MIB);
    assert_eq!(spread(&reliefs), Spread { least, most });
    reliefs.count(pause(now, 100, 90, 1000));
    assert_eq!(spread(&reliefs).least, most, "the oldest gave way");
}

proptest! {
    /// More time or memory never predicts less, and no action frees more than
    /// the work holds.
    #[test]
    fn predictions_grow_with_time_and_never_pass_what_is_held(
        measured in prop::collection::vec((1..4096u64, 0..4096u64, 0..60_000u64, any::<bool>()), 3..12),
        held in 0..8192u64,
        seconds in 0..120u64,
    ) {
        let now = NOW;
        let mut reliefs = thrice(pause(now, 1, 1, 0));
        for (held, freed, millis, finished) in measured {
            reliefs.count(Relief {
                finished,
                ..pause(now, held, freed.min(held), millis)
            });
        }
        let frees = |held, seconds| reliefs.frees_within(wanted(held, seconds), now).unwrap();
        prop_assert!(frees(held, seconds) <= held * MIB);
        prop_assert!(frees(held, seconds) <= frees(held, seconds + 1));
        prop_assert!(frees(held, seconds) <= frees(held + 1, seconds));
    }
}
