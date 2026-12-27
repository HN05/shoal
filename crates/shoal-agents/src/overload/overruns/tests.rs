use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_schedule::overlap::{self, Flows, Observer, Run, Spent};
use shoal_schedule::pressure::Flow;

use super::*;

const GIB: u64 = 1 << 30;

fn margin(gib: u64, seconds: u64) -> Margin {
    Margin {
        bytes: gib * GIB,
        lasts: Duration::from_secs(seconds),
    }
}

fn allowance(margin: Margin, extends_while_it_helps: bool) -> Allowance {
    Allowance {
        margin,
        extends_while_it_helps,
    }
}

fn seen(overlap: Overlap) -> Option<Seen> {
    Some(Seen {
        overlap,
        pace: Some(0.7),
        reads_back: Some(overlap == Overlap::Hurts),
        runs: 2,
    })
}

/// Memory `gib` GiB past the plan and past its stop level, with `swap` GiB
/// of swap in use.
fn past(gib: u64, swap: u64) -> Sample {
    Sample {
        past_stop: true,
        throttled: false,
        keeps_free: GIB,
        stalled: false,
        over: gib * GIB,
        stall: Some(1.0),
        swap_used: Some(swap * GIB),
        overlap: None,
    }
}

/// Follows samples every `step` seconds from one start.
struct Following {
    overruns: Overruns,
    extends: bool,
    start: Instant,
    seconds: u64,
}

impl Following {
    fn new() -> Self {
        Self {
            overruns: Overruns::default(),
            extends: false,
            start: Instant::now(),
            seconds: 0,
        }
    }

    /// Follow `sample` `after` seconds past the previous one, with `margin`
    /// for a new overrun, the running work freeing enough as `rides` says.
    fn follow(&mut self, after: u64, sample: Sample, margin: Margin, rides: bool) -> Followed {
        self.follow_reading(after, Some(sample), margin, rides)
    }

    /// Follow a reading `after` seconds past the previous one, none where
    /// it failed.
    fn follow_reading(
        &mut self,
        after: u64,
        sample: Option<Sample>,
        margin: Margin,
        rides: bool,
    ) -> Followed {
        self.seconds += after;
        let now = self.start + Duration::from_secs(self.seconds);
        let at = UnixTime::from_seconds(1_797_000_000 + self.seconds as i64);
        let allowance = || (8 << 30, allowance(margin, self.extends));
        (self.overruns).follow((now, at), sample.as_ref(), allowance, |_, _| rides)
    }
}

#[test]
fn an_overrun_rides_out_while_the_work_frees_enough_and_records_its_recovery() {
    let mut following = Following::new();

    assert!(following.follow(0, past(2, 1), margin(4, 120), true).riding);
    assert!(following.follow(2, past(3, 2), margin(4, 120), true).riding);
    let ended = following.follow(2, Sample::default(), margin(4, 120), true);

    assert!(!ended.riding);
    let record = ended.ended.expect("the overrun ended");
    assert_eq!(record.ride, RideEnd::Recovered);
    assert_eq!((record.seconds, record.peak_over), (4, 3 * GIB));
    assert_eq!(record.swap_filled, GIB);
}

#[test]
fn without_a_margin_nothing_rides_out() {
    let mut following = Following::new();

    let followed = following.follow(0, past(2, 1), Margin::NONE, true);

    assert!(!followed.riding);
    assert_eq!(followed.left, Margin::NONE);
}

#[test]
fn stall_past_its_stop_level_ends_the_ride_out_and_the_margin() {
    let mut following = Following::new();
    following.follow(0, past(2, 1), margin(4, 120), true);

    let stalled = Sample {
        stalled: true,
        ..past(2, 1)
    };
    let followed = following.follow(2, stalled, margin(4, 120), true);

    assert!(!followed.riding);
    assert_eq!(followed.left, Margin::NONE);
}

#[test]
fn swap_filling_the_margin_ends_the_ride_out() {
    let mut following = Following::new();
    following.follow(0, past(2, 1), margin(4, 120), true);

    let followed = following.follow(2, past(2, 5), margin(4, 120), true);

    assert!(!followed.riding);
}

#[test]
fn the_margins_time_ends_the_ride_out() {
    let mut following = Following::new();
    following.follow(0, past(2, 1), margin(4, 120), true);

    assert!(
        following
            .follow(119, past(2, 1), margin(4, 120), true)
            .riding
    );
    assert!(!following.follow(1, past(2, 1), margin(4, 120), true).riding);
}

#[test]
fn reloaded_settings_tighten_the_margin_underway_but_never_widen_it() {
    let mut following = Following::new();
    following.follow(0, past(2, 1), margin(4, 120), true);

    following.overruns.reload(|swap_free| {
        assert_eq!(swap_free, 8 << 30);
        allowance(margin(16, 600), true)
    });
    let kept = following.follow(2, past(2, 1), margin(4, 120), true);
    following.overruns.reload(|_| Allowance::NONE);
    let disabled = following.follow(2, past(2, 1), margin(4, 120), true);

    assert_eq!(kept.left, margin(4, 118));
    assert!(!disabled.riding, "{disabled:?}");
}

#[test]
fn a_failed_reading_neither_ends_the_overrun_nor_starts_it_anew() {
    let mut following = Following::new();
    following.follow(0, past(2, 1), margin(4, 120), true);

    let failed = following.follow_reading(2, None, margin(4, 120), true);
    let later = following.follow(2, past(2, 1), margin(4, 120), true);

    assert_eq!(failed.ended, None);
    assert_eq!(later.left, margin(4, 116), "the overrun keeps its margin");
}

#[test]
fn a_ride_out_that_ended_does_not_start_again_within_the_overrun() {
    let mut following = Following::new();
    following.follow(0, past(2, 1), margin(4, 120), true);
    let unpredicted = following.follow(2, past(2, 1), margin(4, 120), false);

    let later = following.follow(2, past(2, 1), margin(4, 120), true);

    assert!(!unpredicted.riding && !later.riding);
    assert_eq!(later.left, margin(4, 116), "unpredicted leaves the margin");
}

#[test]
fn a_sample_reads_how_far_memory_runs_past_the_plan_and_its_harmless_stall() {
    let reading = MemoryReading {
        memory: crate::process::load::Memory {
            total: 100 * GIB,
            available: 10 * GIB,
        },
        swap: Some(crate::process::load::Memory {
            total: 8 * GIB,
            available: 6 * GIB,
        }),
        stall: Some(crate::process::load::Stall {
            some_avg10: 9.0,
            some_avg60: 9.0,
            full_avg10: 8.0,
        }),
        swap_ins: None,
        flow: None,
        work: None,
        pressure: crate::process::load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: true,
            safe: false,
        },
        native: None,
    };

    let sample = Sample::of(&reading, reading.pressure, 85, 95);

    assert_eq!(sample.over, 5 * GIB);
    assert_eq!((sample.stalled, sample.stall), (false, Some(8.0)));
    assert_eq!(sample.swap_used, Some(2 * GIB));
}

#[test]
fn throttled_work_rides_out_the_margins_bytes_without_a_predicted_end_or_its_time() {
    let throttled = |swap| Sample {
        throttled: true,
        ..past(2, swap)
    };
    let rides = |following: &mut Following, after, sample| {
        following
            .follow(after, sample, margin(4, 120), false)
            .riding
    };

    let mut following = Following::new();
    assert!(rides(&mut following, 0, throttled(1)));
    assert!(rides(&mut following, 1800, throttled(4)));
    assert!(
        !rides(&mut following, 2, throttled(5)),
        "swap filled the bytes"
    );

    let mut following = Following::new();
    assert!(rides(&mut following, 0, throttled(1)));
    let stalled = Sample {
        stalled: true,
        ..throttled(1)
    };
    assert!(!rides(&mut following, 2, stalled));

    let mut following = Following::new();
    assert!(rides(&mut following, 0, throttled(1)));
    assert!(
        !rides(&mut following, 2, past(2, 1)),
        "the machine overruns too"
    );

    let mut following = Following::new();
    let none = following.follow(0, throttled(1), Margin::NONE, false);
    assert!(!none.riding);
}

#[test]
fn a_sample_is_throttled_only_where_the_throttled_work_alone_passed_its_stop_level() {
    use crate::process::load::{Memory, MemoryPressure, WorkMemory};
    let in_use = |of| PressureReading::InUse {
        of,
        value: Percent::try_from(96.0).unwrap(),
        threshold: 95,
    };
    let reading = |critical, throttled| MemoryReading {
        memory: Memory {
            total: 100 * GIB,
            available: 10 * GIB,
        },
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work: Some(WorkMemory::Read {
            memory: Memory {
                total: 50 * GIB,
                available: 2 * GIB,
            },
            in_use: Some(48 * GIB),
            stall: None,
            throttled,
            flow: None,
        }),
        pressure: MemoryPressure {
            critical,
            stalled: None,
            warning: true,
            safe: false,
        },
        native: None,
    };

    let sample = |critical, throttled| {
        let reading = reading(critical, throttled);
        let sample = Sample::of(&reading, reading.pressure, 85, 95);
        (sample.throttled, sample.keeps_free)
    };
    // The stop level keeps 5% of the work's 50 GiB limit free, or of the
    // machine's 100 GiB.
    let (of_work, of_machine) = (50 * GIB * 5 / 100, 5 * GIB);
    let work = Some(in_use(Measured::Work));
    assert_eq!(sample(work, true), (true, of_work));
    assert_eq!(sample(work, false), (false, of_machine));
    let machine = Some(in_use(Measured::Machine));
    assert_eq!(sample(machine, true), (false, of_machine));
    assert_eq!(sample(None, true), (false, of_machine));
}

#[test]
fn a_throttled_ride_keeps_swap_free_where_its_margin_takes_all_of_it() {
    // The margin takes all 8 GiB of swap on disk free as the overrun began.
    let throttled = |swap| Sample {
        throttled: true,
        ..past(2, swap)
    };
    let mut following = Following::new();

    assert!(
        following
            .follow(0, throttled(1), margin(8, 120), false)
            .riding
    );
    assert!(
        following
            .follow(2, throttled(7), margin(8, 120), false)
            .riding
    );
    let short = following.follow(2, throttled(8), margin(8, 120), false);

    assert!(!short.riding);
    assert_eq!(short.left, Margin::NONE);
    let ended = following.follow(2, Sample::default(), margin(8, 120), false);
    assert_eq!(ended.ended.expect("the overrun ended").ride, RideEnd::Swap);
}

/// Follow an overrun every ten seconds for as long as `answers` gives one,
/// under a margin of 8 GiB and 120 seconds, returning after how many seconds
/// it stopped riding out, and its end.
fn ridden(
    extends: bool,
    rides: bool,
    swap: u64,
    answers: impl IntoIterator<Item = Overlap>,
) -> Option<(u64, RideEnd)> {
    let mut following = Following::new();
    following.extends = extends;
    let mut after = 0;
    for overlap in answers {
        let sample = Sample {
            overlap: seen(overlap),
            ..past(2, swap)
        };
        let first = Sample {
            swap_used: Some(0),
            ..sample
        };
        let sample = if after == 0 { first } else { sample };
        let followed = following.follow(after, sample, margin(8, 120), rides);
        if !followed.riding {
            let seconds = following.seconds;
            let ended = following.follow(1, Sample::default(), margin(8, 120), rides);
            return Some((seconds, ended.ended.unwrap().ride));
        }
        after = 10;
    }
    None
}

const HELPS: Overlap = Overlap::Helps;
const UNKNOWN: Overlap = Overlap::Unknown(shoal_schedule::overlap::Unclear::Disagree);

#[test]
fn an_extending_allowance_rides_out_as_long_as_sharing_memory_helps() {
    let hour = 360;
    assert_eq!(ridden(true, false, 4, vec![HELPS; hour]), None);
    // Past the margin's time it keeps free what a throttled ride keeps.
    let nearly_full = ridden(true, false, 7, vec![HELPS; hour]);
    assert_eq!(nearly_full, Some((120, RideEnd::Swap)));
}

#[test]
fn an_unclear_or_harmful_overlap_gets_the_margins_time_and_no_more() {
    for extends in [false, true] {
        for overlap in [UNKNOWN, Overlap::Hurts] {
            let predicted = ridden(extends, true, 4, vec![overlap; 360]);
            assert_eq!(predicted, Some((120, RideEnd::Time)));
            let unpredicted = ridden(extends, false, 4, vec![overlap; 360]);
            assert_eq!(unpredicted, Some((0, RideEnd::Unpredicted)));
        }
    }
}

#[test]
fn an_allowance_that_does_not_extend_ends_on_time_however_much_sharing_helps() {
    let predicted = ridden(false, true, 4, vec![HELPS; 360]);
    assert_eq!(predicted, Some((120, RideEnd::Time)));
}

#[test]
fn time_without_help_adds_up_however_the_answer_flips() {
    let flips = (0..360).map(|index| if index % 2 == 0 { HELPS } else { UNKNOWN });
    // Half of the time counts, so the margin's 120 seconds last twice that.
    assert_eq!(ridden(true, true, 4, flips), Some((230, RideEnd::Time)));
}

#[test]
fn an_unclear_answer_after_help_uses_up_the_margins_time() {
    let answers = |then| [vec![HELPS; 3], vec![then; 360]].concat();
    let unclear = ridden(true, false, 4, answers(UNKNOWN));
    assert_eq!(unclear, Some((140, RideEnd::Time)));
    let hurts = ridden(true, false, 4, answers(Overlap::Hurts));
    assert_eq!(hurts, Some((30, RideEnd::Unpredicted)));
}

#[test]
fn an_overruns_record_keeps_the_last_clear_answer() {
    let mut following = Following::new();
    for overlap in [Overlap::Hurts, HELPS, UNKNOWN] {
        let sample = Sample {
            overlap: seen(overlap),
            ..past(2, 1)
        };
        following.follow(10, sample, margin(4, 120), true);
    }
    let ended = following.follow(10, Sample::default(), margin(4, 120), true);
    let record = ended.ended.unwrap();
    assert_eq!(record.overlap, Some(OverlapSeen::Helped));
    assert_eq!(record.pace, Some(Percent::for_test(70.0)));
}

#[test]
fn a_run_alone_rides_out_without_counting_as_an_overlap() {
    let mut following = Following::new();
    following.extends = true;
    let with = |overlap, runs| Sample {
        overlap: Some(Seen {
            runs,
            ..seen(overlap).unwrap()
        }),
        ..past(2, 1)
    };
    following.follow(10, with(Overlap::Hurts, 2), margin(4, 120), true);
    following.follow(10, with(HELPS, 1), margin(4, 120), true);
    let ended = following.follow(10, Sample::default(), margin(4, 120), true);
    assert_eq!(ended.ended.unwrap().overlap, Some(OverlapSeen::Hurt));

    let alone = following.follow(10, with(HELPS, 1), margin(4, 120), false);
    assert!(alone.riding);
    let ended = following.follow(10, Sample::default(), margin(4, 120), true);
    assert_eq!(ended.ended.unwrap().overlap, None);
}

/// How the answer turns unclear while two builds gain from sharing memory.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Turns {
    AnotherStarts,
    BaselineAges,
    CountsMissing,
}

/// Replay two builds second by second through the observer and the overrun:
/// memory to spare first, then short while what is evicted stays out. Their
/// predicted end passes once the overlap has helped for some seconds, and
/// `turns` comes ten seconds later. Returns how many seconds of the overrun
/// it rode out, and its end.
fn turned(turns: Turns, extends_while_it_helps: bool) -> (u64, RideEnd) {
    let ample = if turns == Turns::BaselineAges {
        30
    } else {
        600
    };
    let start = std::time::Instant::now();
    let mut observer = Observer::default();
    let mut overruns = Overruns::default();
    for second in 0.. {
        let at = start + Duration::from_secs(second);
        let over = second.checked_sub(ample);
        let turned = over.is_some_and(|over| over >= 30);
        let runs = if turned && turns == Turns::AnotherStarts {
            3
        } else {
            2
        };
        let spent = Spent {
            at,
            user: Duration::from_secs(second),
            total: Duration::from_secs(second),
        };
        let run = Run {
            spent: Some(spent),
            expected: None,
        };
        let evicted = over.unwrap_or(0) << 20;
        let host = Flow {
            evictions: evicted,
            reclaimed: evicted,
            reclaimed_in_all: evicted,
            ..Flow::default()
        };
        let missing = turned && turns == Turns::CountsMissing;
        let overlap = observer.observe(overlap::Sample {
            at,
            runs: (0..runs)
                .map(|run| QueueEntryId::from(run.to_string()))
                .map(|id| (id, run))
                .collect(),
            cores: 8.0,
            flows: (!missing).then_some(Flows { host, work: None }),
            short: Some(over.is_some()),
        });
        let Some(over) = over else { continue };
        let sample = Sample {
            overlap,
            ..past(2, 1)
        };
        let now = (Instant::from_std(at), UnixTime::from_seconds(second as i64));
        let allowance = || (8 << 30, allowance(margin(4, 120), extends_while_it_helps));
        let followed = overruns.follow(now, Some(&sample), allowance, |_, _| over < 20);
        if !followed.riding {
            let ended = overruns.follow(now, Some(&Sample::default()), allowance, |_, _| false);
            return (over, ended.ended.unwrap().ride);
        }
    }
    unreachable!("the margin's time ends every ride")
}

#[test]
fn builds_that_helped_go_on_for_the_margins_time_however_the_answer_turns_unclear() {
    // Ten seconds pass before the first answer, and the rest of the margin's
    // 120 after the last.
    for turns in [
        Turns::AnotherStarts,
        Turns::BaselineAges,
        Turns::CountsMissing,
    ] {
        let (rode, end) = turned(turns, true);
        assert_eq!(end, RideEnd::Time, "{turns:?}");
        assert!((139..=142).contains(&rode), "{turns:?} rode {rode} seconds");
        assert_eq!(
            turned(turns, false),
            (20, RideEnd::Unpredicted),
            "{turns:?}"
        );
    }
}
