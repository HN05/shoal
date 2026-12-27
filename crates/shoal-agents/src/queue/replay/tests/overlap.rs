//! Builds that share memory through swap. Each replay runs beside one of a
//! daemon that does not judge whether that helps, as before.
use super::*;

/// Two builds of a command that ended after five minutes so far, on sixteen
/// cores and 20 GiB of RAM. Protection acts past 18 GiB.
struct Shared {
    load: Load,
    /// What each holds in GiB, and the cores it uses, a minute each.
    minutes: Vec<(u64, u32)>,
    /// The share of what they hold that they keep using.
    used_percent: u8,
    disk: u64,
    reaction: Reaction,
}

/// 6 GiB for four minutes, then `gib` for `lasts`, on four cores throughout.
fn growing_to(gib: u64, lasts: usize) -> Vec<(u64, u32)> {
    let mut held = vec![(6, 4); 4];
    held.extend(vec![(gib, 4); lasts]);
    held
}

impl Shared {
    fn recording(&self, judges_overlap: bool) -> Recording {
        let key = RunKey::Command(CommandKey::Named("test".into()));
        let mut history = RunHistory::default();
        for run in 0..3 {
            let usage = RunUsage {
                duration: minutes(5),
                ..whole(run, 7 * GIB)
            };
            history.record(&key, &usage);
        }
        let memory: Vec<u64> = self.minutes.iter().map(|(gib, _)| gib * GIB).collect();
        let millicores = (self.minutes.iter())
            .map(|(_, cores)| cores * 1000)
            .collect();
        let curve = RunCurve::of_memory(minutes(1), memory.clone()).using(millicores);
        let of_test = |space: &str| Arrival {
            run: Some(RunOf {
                repository: "repo".into(),
                key: key.clone(),
                arguments: None,
            }),
            curve: Some(curve.clone()),
            peak: memory.iter().copied().max().unwrap_or(0),
            runs_for: Some(minutes(self.minutes.len() as u64)),
            ..build(space, 0, 7, minutes(5))
        };
        let recording = Recording {
            load: self.load,
            history: HashMap::from([("repo".into(), history)]),
            reaction: self.reaction,
            ..on_cores(16, vec![of_test("a"), of_test("b")])
        };
        Recording {
            memory: Memory {
                work: 18 * GIB,
                critical: 18 * GIB,
                swap: Some(Swap {
                    ram: 20 * GIB,
                    disk: self.disk * GIB,
                    used_percent: self.used_percent,
                    judges_overlap,
                }),
            },
            ..recording
        }
    }

    fn replayed(&self, judges_overlap: bool) -> Report {
        replay(
            &self.recording(judges_overlap),
            HORIZON,
            Estimates::Recorded,
        )
    }

    /// What came of it, with and without judging the overlap.
    fn both(&self) -> (Report, Report) {
        (self.replayed(true), self.replayed(false))
    }
}

const COLD: Shared = Shared {
    load: Load::Full,
    minutes: Vec::new(),
    used_percent: 60,
    disk: 32,
    reaction: Reaction {
        delay: Duration::ZERO,
        paging: None,
        pause_frees: 1.0,
        tokens: false,
    },
};

#[test]
fn builds_that_outlast_their_prediction_go_on_together_while_that_helps() {
    let shared = Shared {
        minutes: growing_to(12, 3),
        ..COLD
    };
    let (judged, before) = shared.both();

    assert_eq!(answered(&judged), 0, "{}", judged.render());
    assert!(answered(&before) > 0, "{}", before.render());
    assert!(
        judged.seconds < before.seconds,
        "{} {}",
        judged.render(),
        before.render()
    );
    assert_eq!(judged.oom_kills, 0, "{}", judged.render());
}

#[test]
fn builds_that_thrash_are_stopped_as_soon_as_before() {
    let shared = Shared {
        minutes: growing_to(14, 6),
        used_percent: 100,
        ..COLD
    };
    let (judged, before) = shared.both();

    assert!(answered(&judged) > 0, "{}", judged.render());
    assert_eq!(answered(&judged), answered(&before));
    assert!(judged.seconds <= before.seconds, "{}", judged.render());
}

#[test]
fn light_and_balanced_answer_such_builds_as_before() {
    for load in [Load::Light, Load::Balanced] {
        for lasts in [2, 30] {
            let shared = Shared {
                load,
                minutes: growing_to(12, lasts),
                ..COLD
            };
            let (judged, before) = shared.both();
            assert!(answered(&judged) > 0, "{load:?} {}", judged.render());
            assert_eq!(judged.seconds, before.seconds, "{load:?} {lasts}");
            assert_eq!(judged.lost_seconds, before.lost_seconds, "{load:?} {lasts}");
        }
    }
}

/// Their pace then tells of the phase, not of swap: fewer cores read as pace
/// lost, and more as pace kept.
#[test]
fn a_new_phase_neither_ends_nor_extends_an_overlap_alone() {
    let phase = |cores, used_percent| {
        let mut held = growing_to(12, 30);
        held[4..].iter_mut().for_each(|(_, uses)| *uses = cores);
        Shared {
            minutes: held,
            used_percent,
            ..COLD
        }
    };
    for (shared, case) in [
        (phase(1, 60), "links while its pages are cold"),
        (phase(8, 100), "compiles while its pages come back"),
    ] {
        let (judged, before) = shared.both();
        assert!(answered(&judged) > 0, "{case} {}", judged.render());
        assert_eq!(judged.seconds, before.seconds, "{case}");
    }
}

/// However fast the machine reacts and pages, and whatever swap and pauses
/// give, builds end no later than before and none is killed. Those that go on
/// for long are stopped after all, once their calm minutes before no longer
/// tell their pace and the allowance's time is up, and lose that much more.
#[test]
fn judging_an_overlap_saves_time_or_loses_a_bounded_amount_of_work() {
    let mebibytes = |rate: u64| Some(rate << 20);
    let longer = minutes(4 + 10).as_secs();
    let mut sooner = 0;
    for (lasts, disk, used_percent) in cases() {
        for (delay, paging, pause_frees) in [
            (0, None, 1.0),
            (15, mebibytes(150), 0.5),
            (30, mebibytes(20), 0.0),
        ] {
            let shared = Shared {
                minutes: growing_to(12, lasts),
                used_percent,
                disk,
                reaction: Reaction {
                    delay: Duration::from_secs(delay),
                    paging,
                    pause_frees,
                    tokens: false,
                },
                ..COLD
            };
            let (judged, before) = shared.both();
            let case = format!("{lasts} {delay} {disk} {used_percent}");
            assert_eq!(judged.finished, 2, "{case}");
            assert_eq!(judged.oom_kills, before.oom_kills, "{case}");
            assert!(judged.seconds <= before.seconds, "{case}");
            assert!(
                judged.lost_seconds <= before.lost_seconds + longer,
                "{case}"
            );
            if used_percent == 100 {
                assert_eq!(judged.lost_seconds, before.lost_seconds, "{case}");
            }
            sooner += u32::from(judged.seconds < before.seconds);
        }
    }
    // With swap for them, unless they went on for long.
    assert_eq!(sooner, 12);
}

/// How many minutes builds hold the most, the GiB of swap, and the share of
/// their memory they keep using.
fn cases() -> impl Iterator<Item = (usize, u64, u8)> {
    [2, 6, 18].into_iter().flat_map(|lasts| {
        let disks = [0, 5, 12, 32].into_iter();
        disks.flat_map(move |disk| [60, 100].map(|used| (lasts, disk, used)))
    })
}
