use super::*;

const GIB: u64 = 1 << 30;

fn margin(gib: u64, seconds: u64) -> Margin {
    Margin {
        bytes: gib * GIB,
        lasts: Duration::from_secs(seconds),
    }
}

/// Memory `gib` GiB past the plan and past its stop level, with `swap` GiB
/// of swap in use.
fn past(gib: u64, swap: u64) -> Sample {
    Sample {
        past_stop: true,
        stalled: false,
        over: gib * GIB,
        stall: Some(1.0),
        swap_used: Some(swap * GIB),
    }
}

/// Follows samples every `step` seconds from one start.
struct Following {
    overruns: Overruns,
    start: Instant,
    seconds: u64,
}

impl Following {
    fn new() -> Self {
        Self {
            overruns: Overruns::default(),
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
        let margin = || (8 << 30, margin);
        (self.overruns).follow((now, at), sample.as_ref(), margin, |_, _| rides)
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
        margin(16, 600)
    });
    let kept = following.follow(2, past(2, 1), margin(4, 120), true);
    following.overruns.reload(|_| Margin::NONE);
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
fn a_sample_reads_how_far_memory_runs_past_the_plan() {
    let reading = MemoryReading {
        memory: crate::process::load::Memory {
            total: 100 * GIB,
            available: 10 * GIB,
        },
        swap: Some(crate::process::load::Memory {
            total: 8 * GIB,
            available: 6 * GIB,
        }),
        stall: None,
        swap_ins: None,
        work: None,
        pressure: crate::process::load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: true,
            safe: false,
        },
        native: None,
    };

    let sample = Sample::of(&reading, 85);

    assert_eq!(sample.over, 5 * GIB);
    assert_eq!(sample.swap_used, Some(2 * GIB));
}
