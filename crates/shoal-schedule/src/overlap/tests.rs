use super::*;

const MIB: u64 = 1 << 20;

/// One second of the runs `runs`, in which they spent `user` and `system`
/// seconds and the kernel evicted and read back so many MiB.
struct Second {
    runs: &'static [u64],
    user: f64,
    system: f64,
    evicted: u64,
    returned: u64,
    short: Option<bool>,
}

const AMPLE: Second = Second {
    runs: &[1, 2],
    user: 2.0,
    system: 0.5,
    evicted: 0,
    returned: 0,
    short: Some(false),
};

const SHORT: Second = Second {
    short: Some(true),
    evicted: 100,
    ..AMPLE
};

struct Replay {
    observer: Observer,
    at: Instant,
    user: Duration,
    system: Duration,
    /// The runs' readings are taken only every so many seconds.
    reads_every: u64,
    seconds: u64,
    read: Option<Spent>,
    /// The cores earlier runs foretell for each run.
    expected: Option<f64>,
    flow: Flow,
    measures: bool,
}

impl Replay {
    fn new() -> Self {
        Self {
            observer: Observer::default(),
            at: Instant::now(),
            user: Duration::ZERO,
            system: Duration::ZERO,
            reads_every: 1,
            seconds: 0,
            read: None,
            expected: None,
            flow: Flow::default(),
            measures: true,
        }
    }

    fn seconds(&mut self, count: u32, second: &Second) -> Option<Seen> {
        (0..count).map(|_| self.second(second)).last().flatten()
    }

    fn second(&mut self, second: &Second) -> Option<Seen> {
        self.at += Duration::from_secs(1);
        let each = |seconds: f64| Duration::from_secs_f64(seconds / second.runs.len() as f64);
        self.user += each(second.user);
        self.system += each(second.system);
        self.seconds += 1;
        if self.seconds.is_multiple_of(self.reads_every) {
            self.read = Some(Spent {
                at: self.at,
                user: self.user,
                total: self.user + self.system,
            });
        }
        self.flow.evictions += second.evicted;
        self.flow.reclaimed += second.evicted * MIB;
        self.flow.reclaimed_in_all += second.evicted * MIB;
        self.flow.returned += second.returned * MIB;
        self.observer.observe(Sample {
            at: self.at,
            runs: (second.runs.iter())
                .map(|id| {
                    let run = Run {
                        spent: self.read,
                        expected: self.expected,
                    };
                    (QueueEntryId::from(id.to_string()), run)
                })
                .collect(),
            cores: 8.0,
            flows: self.measures.then_some(Flows {
                host: self.flow,
                work: None,
            }),
            short: second.short,
        })
    }
}

fn overlap(seen: Option<Seen>) -> Option<Overlap> {
    seen.map(|seen| seen.overlap)
}

#[test]
fn runs_that_keep_their_pace_while_cold_pages_stay_out_are_helped() {
    let mut replay = Replay::new();
    assert_eq!(replay.seconds(60, &AMPLE), None);
    let seen = replay.seconds(11, &Second { user: 1.4, ..SHORT });
    assert_eq!(overlap(seen), Some(Overlap::Helps));
    assert!((seen.unwrap().pace.unwrap() - 0.7).abs() < 1e-6);
}

#[test]
fn runs_that_lose_their_pace_to_pages_that_come_back_are_hurt() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    let thrashes = Second {
        user: 0.4,
        returned: 80,
        ..SHORT
    };
    assert_eq!(overlap(replay.seconds(11, &thrashes)), Some(Overlap::Hurts));
}

#[test]
fn pace_counts_against_one_run_fewer() {
    for (runs, pace, helps) in [
        (1, 0.01, true),
        (2, 0.51, true),
        (2, 0.49, false),
        (4, 0.76, true),
        (4, 0.74, false),
    ] {
        let overlap = judge(runs, Some(pace), Some(!helps));
        let expected = match helps {
            true => Overlap::Helps,
            false => Overlap::Hurts,
        };
        assert_eq!(overlap, expected, "{runs} runs at {pace}");
    }
}

#[test]
fn time_spent_compressing_pages_is_no_pace() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    let compresses = Second {
        user: 0.4,
        system: 7.0,
        returned: 80,
        ..SHORT
    };
    let seen = replay.seconds(11, &compresses).unwrap();
    assert_eq!(seen.overlap, Overlap::Hurts);
    assert!((seen.pace.unwrap() - 0.2).abs() < 1e-6, "{seen:?}");
}

#[test]
fn a_run_that_enters_another_phase_decides_nothing_alone() {
    let disagree = Some(Overlap::Unknown(Unclear::Disagree));
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    let links = Second { user: 0.2, ..SHORT };
    assert_eq!(overlap(replay.seconds(11, &links)), disagree);

    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    let compiles = Second {
        user: 8.0,
        returned: 80,
        ..SHORT
    };
    assert_eq!(overlap(replay.seconds(11, &compiles)), disagree);
}

#[test]
fn an_answer_flips_with_what_the_window_shows() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    assert_eq!(overlap(replay.seconds(11, &SHORT)), Some(Overlap::Helps));
    let thrashes = Second {
        user: 0.2,
        returned: 90,
        ..SHORT
    };
    assert_eq!(overlap(replay.seconds(11, &thrashes)), Some(Overlap::Hurts));
    assert_eq!(overlap(replay.seconds(11, &SHORT)), Some(Overlap::Helps));
}

#[test]
fn nothing_is_known_before_a_whole_window() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    let seen = replay.seconds(10, &SHORT).unwrap();
    assert_eq!(seen.overlap, Overlap::Unknown(Unclear::Pace));
    assert_eq!(seen.reads_back, None);
}

#[test]
fn a_changed_set_of_runs_has_no_baseline() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    let joined = Second {
        runs: &[1, 2, 3],
        ..SHORT
    };
    assert_eq!(
        overlap(replay.seconds(30, &joined)),
        Some(Overlap::Unknown(Unclear::Pace))
    );
}

#[test]
fn memory_read_back_shows_however_runs_come_and_go() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    let thrashes = Second {
        returned: 90,
        ..SHORT
    };
    replay.seconds(11, &thrashes);
    let joined = Second {
        runs: &[1, 2, 3],
        ..thrashes
    };
    let seen = replay.second(&joined).unwrap();
    assert_eq!(seen.overlap, Overlap::Unknown(Unclear::Pace));
    assert_eq!(seen.reads_back, Some(true));
    assert!(!may_plan(Some(seen), &[]));
}

#[test]
fn a_baseline_stands_as_long_as_it_was_measured_over() {
    let mut replay = Replay::new();
    replay.seconds(31, &AMPLE);
    assert_eq!(overlap(replay.seconds(30, &SHORT)), Some(Overlap::Helps));
    assert_eq!(
        overlap(replay.seconds(1, &SHORT)),
        Some(Overlap::Unknown(Unclear::Pace))
    );
}

#[test]
fn a_moment_to_spare_leaves_the_baseline_before_it() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    replay.seconds(5, &SHORT);
    replay.seconds(2, &Second { user: 0.1, ..AMPLE });
    assert_eq!(overlap(replay.seconds(11, &SHORT)), Some(Overlap::Helps));
}

#[test]
fn missing_counts_are_unknown() {
    let mut replay = Replay::new();
    replay.measures = false;
    replay.seconds(60, &AMPLE);
    assert_eq!(
        overlap(replay.seconds(11, &SHORT)),
        Some(Overlap::Unknown(Unclear::Paging))
    );
}

#[test]
fn an_unknown_shortage_ends_what_was_followed() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    replay.seconds(9, &SHORT);
    let unread = Second {
        short: None,
        ..SHORT
    };
    assert_eq!(replay.second(&unread), None);
    let seen = replay.seconds(5, &SHORT).unwrap();
    assert_eq!(seen.overlap, Overlap::Unknown(Unclear::Pace));
}

#[test]
fn work_is_planned_into_swap_unless_that_hurts() {
    let seen = |reads_back| {
        Some(Seen {
            overlap: Overlap::Unknown(Unclear::Pace),
            pace: None,
            reads_back,
            runs: 2,
        })
    };
    assert!(may_plan(None, &[]));
    assert!(may_plan(seen(None), &[]));
    assert!(may_plan(seen(Some(false)), &[false]));
    assert!(!may_plan(seen(Some(true)), &[false, false, false]));
    assert!(!may_plan(None, &[true]));
    assert!(!may_plan(None, &[true, false]));
    assert!(may_plan(None, &[false, true, false]));
    assert!(!may_plan(None, &[true, false, true]));
}

#[test]
fn readings_seconds_apart_give_the_same_pace() {
    let mut replay = Replay::new();
    replay.reads_every = 5;
    replay.seconds(63, &AMPLE);
    let slower = Second { user: 1.4, ..SHORT };
    for _ in 0..8 {
        if let Some(pace) = replay.seconds(1, &slower).unwrap().pace {
            assert!(pace <= 1.0 + 1e-6);
        }
    }
    for _ in 0..12 {
        replay.seconds(1, &slower);
    }
    let pace = replay.seconds(1, &slower).unwrap().pace.unwrap();
    assert!((pace - 0.7).abs() < 1e-6, "{pace}");
}

#[test]
fn a_run_without_a_reading_leaves_the_pace_unknown() {
    let mut replay = Replay::new();
    replay.reads_every = 1000;
    replay.seconds(60, &AMPLE);
    let seen = replay.seconds(11, &SHORT).unwrap();
    assert_eq!(seen.overlap, Overlap::Unknown(Unclear::Pace));
    assert_eq!(seen.reads_back, Some(false));
}

#[test]
fn earlier_runs_tell_a_new_phase_from_lost_pace() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    // The runs were foretold to use less from here on, and do.
    replay.expected = Some(0.25);
    let links = Second { user: 0.4, ..SHORT };
    let seen = replay.seconds(11, &links).unwrap();
    assert_eq!(seen.overlap, Overlap::Helps);
    assert!((seen.pace.unwrap() - 1.0).abs() < 1e-6, "{seen:?}");
}

#[test]
fn earlier_runs_serve_once_the_set_of_runs_changed() {
    let mut replay = Replay::new();
    replay.expected = Some(1.25);
    replay.seconds(60, &AMPLE);
    let one_left = Second {
        runs: &[2],
        user: 0.5,
        ..SHORT
    };
    let pace = replay.seconds(11, &one_left).unwrap().pace.unwrap();
    assert!((pace - 0.5).abs() < 1e-6, "{pace}");
    let joined = Second {
        runs: &[2, 3],
        ..SHORT
    };
    let seen = replay.seconds(11, &joined).unwrap();
    assert_eq!(seen.pace, None, "nothing tells the new run's user share");
}

#[test]
fn runs_foretold_more_than_the_cores_share_them() {
    let mut replay = Replay::new();
    replay.seconds(60, &AMPLE);
    replay.expected = Some(8.0);
    // Two runs foretold eight cores each get eight, four fifths in user mode.
    let seen = replay.seconds(11, &Second { user: 6.4, ..SHORT });
    assert!((seen.unwrap().pace.unwrap() - 1.0).abs() < 1e-6, "{seen:?}");
}
