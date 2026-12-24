use proptest::prelude::*;

use super::*;

const SECOND: Duration = Duration::from_secs(1);

/// A reading `seconds` into the run of `memory` bytes, with `cpu`.
fn read(seconds: u64, memory: u64, cpu: Option<Cpu>) -> Reading {
    Reading {
        at: Duration::from_secs(seconds),
        memory,
        cpu,
        concurrency: None,
        programs: Programs::new(),
        fifo: FifoUse::Unknown,
    }
}

/// A reading `seconds` into the run of `concurrency` jobs, running
/// `programs`.
fn running(seconds: u64, concurrency: Option<u32>, programs: &[(&str, u32)]) -> Reading {
    let programs = (programs.iter()).map(|(name, count)| (name.to_string(), *count));
    Reading {
        concurrency,
        programs: programs.collect(),
        ..read(seconds, 0, None)
    }
}

/// What `keep` takes of each step, `None` for a step without a reading.
/// The CPU a counter counted, `used` seconds of it over `over` seconds.
fn counted(used: u64, over: u64) -> Option<Cpu> {
    Some(Cpu::Counted {
        used: SECOND * u32::try_from(used).unwrap(),
        over: SECOND * u32::try_from(over).unwrap(),
    })
}

fn each_step<T>(curve: &Curve, keep: impl Fn(&Step) -> T) -> Vec<Option<T>> {
    (curve.steps().iter())
        .map(|step| step.as_ref().map(&keep))
        .collect()
}

/// Each step's memory, `None` for a step without a reading.
fn memories(curve: &Curve) -> Vec<Option<u64>> {
    each_step(curve, |step| step.memory)
}

#[test]
fn a_step_keeps_the_highest_memory_and_the_mean_cpu_of_its_reads() {
    let mut recording = Recording::new(READ_STEP);
    let mut counter = CpuCounter::default();
    // A second of CPU time each second, then three seconds in one.
    for (second, memory, total) in [(1, 10, 1), (2, 40, 2), (3, 20, 3), (4, 30, 6)] {
        let cpu = counter.used(Duration::from_secs(second), SECOND * total);
        recording.record(read(second, memory, cpu));
    }
    let curve = recording.curve();
    assert_eq!(curve.step(), READ_STEP);
    assert_eq!(
        curve.steps(),
        [Some(Step {
            memory: 40,
            millicores: Some(1500),
            concurrency: None,
            programs: Programs::new(),
            fifo: FifoUse::Unknown,
        })]
    );
}

#[test]
fn a_step_ignores_the_fifo_only_where_each_of_its_reads_did() {
    let mut recording = Recording::new(READ_STEP);
    let reads = [
        (1, FifoUse::Ignored),
        (2, FifoUse::Ignored),
        (6, FifoUse::Ignored),
    ];
    let more = [
        (7, FifoUse::Unknown),
        (11, FifoUse::Ignored),
        (12, FifoUse::Read),
    ];
    for (second, fifo) in reads.into_iter().chain(more) {
        recording.record(Reading {
            fifo,
            ..read(second, 0, None)
        });
    }
    let fifo = each_step(&recording.curve(), |step| step.fifo);
    let expected = [FifoUse::Ignored, FifoUse::Unknown, FifoUse::Read];
    assert_eq!(fifo, expected.map(Some));
}

#[test]
fn a_step_without_a_reading_holds_none() {
    let mut recording = Recording::new(READ_STEP);
    recording.record(read(1, 10, None));
    recording.record(read(12, 30, None));
    assert_eq!(memories(&recording.curve()), [Some(10), None, Some(30)]);
}

#[test]
fn cpu_counts_over_the_time_since_the_previous_reading() {
    let mut recording = Recording::new(READ_STEP);
    // A core for the 10 seconds before the reading, the step's only one.
    recording.record(read(10, 10, counted(10, 10)));
    // Half a core since then.
    recording.record(read(20, 10, Some(Cpu::Cores(0.5))));
    let cores = each_step(&recording.curve(), |step| step.millicores);
    assert_eq!(cores, [None, None, Some(Some(1000)), None, Some(Some(500))]);
}

#[test]
fn skipped_time_holds_no_reading_and_counts_no_cpu() {
    let mut recording = Recording::new(READ_STEP);
    recording.record(read(1, 10, Some(Cpu::Cores(1.0))));
    // Paused from the 2nd second to the 20th.
    recording.skip(SECOND * 20);
    recording.record(read(21, 10, counted(1, 1)));
    let steps = each_step(&recording.curve(), |step| step.millicores);
    assert_eq!(
        steps,
        [Some(Some(1000)), None, None, None, Some(Some(1000))]
    );
}

#[test]
fn a_step_whose_reads_had_no_cpu_holds_none() {
    let mut recording = Recording::new(READ_STEP);
    recording.record(read(1, 10, None));
    assert_eq!(
        each_step(&recording.curve(), |step| step.millicores),
        [Some(None)]
    );
}

#[test]
fn a_step_keeps_the_highest_concurrency_and_most_of_each_program_its_reads_found() {
    let mut recording = Recording::new(READ_STEP);
    recording.record(running(1, Some(4), &[("cargo", 1), ("rustc", 3)]));
    recording.record(running(
        2,
        Some(2),
        &[("cargo", 1), ("rustc", 1), ("cc", 2)],
    ));
    recording.record(running(3, None, &[]));
    let curve = recording.curve();
    let kept = each_step(&curve, |step| (step.concurrency, step.programs.clone()));
    let programs = [("cargo", 1), ("cc", 2), ("rustc", 3)];
    let programs = programs
        .map(|(name, count)| (name.to_owned(), count))
        .into();
    assert_eq!(kept, [Some((Some(4), programs))]);
}

#[test]
fn a_reading_past_the_last_step_doubles_the_step() {
    let mut recording = Recording::new(READ_STEP);
    recording.record(read(0, 10, None));
    recording.record(read(5, 20, None));
    recording.record(read(MAX_STEPS as u64 * 5, 30, None));
    let curve = recording.curve();
    assert_eq!(curve.step(), READ_STEP * 2);
    assert_eq!(curve.steps().len(), MAX_STEPS / 2 + 1);
    assert_eq!(memories(&curve)[0], Some(20));
    assert_eq!(memories(&curve)[MAX_STEPS / 2], Some(30));
}

#[test]
fn a_recording_tells_when_its_latest_reading_was() {
    let mut recording = Recording::new(READ_STEP);
    assert_eq!(recording.latest(), None);
    recording.record(read(12, 10, None));
    assert_eq!(recording.latest(), Some(SECOND * 12));
}

#[test]
fn a_counter_counts_none_of_the_time_it_skipped() {
    let mut counter = CpuCounter::default();
    counter.used(SECOND, SECOND);
    counter.skip(SECOND * 9, SECOND * 4);
    assert_eq!(counter.used(SECOND * 10, SECOND * 5), counted(1, 1));
}

#[test]
fn a_counter_of_later_processes_counts_from_their_start() {
    let mut counter = CpuCounter::starting(SECOND * 60);
    assert_eq!(counter.used(SECOND * 61, SECOND), counted(1, 1));
}

#[test]
fn a_counter_counts_nothing_until_it_passes_its_highest_total() {
    let mut counter = CpuCounter::default();
    counter.used(SECOND, SECOND * 5);
    // A process left the tree with 3 seconds of its CPU time.
    assert_eq!(counter.used(SECOND * 2, SECOND * 2), None);
    assert_eq!(counter.used(SECOND * 3, SECOND * 4), None);
    assert_eq!(counter.used(SECOND * 4, SECOND * 8), counted(3, 3));
}

#[test]
fn a_counter_that_falls_for_one_read_counts_its_return_once() {
    let mut counter = CpuCounter::default();
    counter.used(SECOND, SECOND * 10);
    // A child reaped between its parent's read and its own.
    assert_eq!(counter.used(SECOND * 2, SECOND * 4), None);
    assert_eq!(counter.used(SECOND * 3, SECOND * 10), counted(0, 2));
    assert_eq!(counter.used(SECOND * 4, SECOND * 11), counted(1, 1));
}

#[test]
fn a_counter_that_falls_through_a_chain_of_reaps_counts_its_return_once() {
    let mut counter = CpuCounter::default();
    counter.used(SECOND, SECOND * 30);
    // A child reaped mid-read, then its parent, reaped mid-read the next.
    assert_eq!(counter.used(SECOND * 2, SECOND * 20), None);
    assert_eq!(counter.used(SECOND * 3, SECOND * 10), None);
    assert_eq!(counter.used(SECOND * 4, SECOND * 30), counted(0, 3));
}

#[test]
fn a_skip_while_fallen_counts_none_of_the_return() {
    let mut counter = CpuCounter::default();
    counter.used(SECOND, SECOND * 10);
    counter.skip(SECOND * 5, SECOND * 4);
    assert_eq!(counter.used(SECOND * 6, SECOND * 11), counted(1, 1));
}

#[test]
fn a_counter_s_cpu_counts_over_its_own_time_past_a_reading_without_cpu() {
    let mut recording = Recording::new(READ_STEP);
    let mut counter = CpuCounter::default();
    recording.record(read(1, 10, counter.used(SECOND, SECOND)));
    recording.record(read(2, 10, None));
    // Six seconds of CPU time over the three since the counter last read.
    recording.record(read(4, 10, counter.used(SECOND * 4, SECOND * 7)));
    let cores = each_step(&recording.curve(), |step| step.millicores);
    assert_eq!(cores, [Some(Some(1750))]);
}

#[test]
fn a_fall_s_step_and_the_next_keep_the_cpu_the_run_used() {
    let mut recording = Recording::new(READ_STEP);
    let mut counter = CpuCounter::default();
    // A core throughout, with the counter falling for the read at 4s.
    for (second, total) in [(3, 3), (4, 1), (5, 5)] {
        let cpu = counter.used(Duration::from_secs(second), SECOND * total);
        recording.record(read(second, 10, cpu));
    }
    let cores = each_step(&recording.curve(), |step| step.millicores);
    assert_eq!(cores, [Some(Some(1000)), Some(Some(1000))]);
}

#[test]
fn a_reading_whose_cpu_did_not_read_leaves_the_cpu_around_it_as_it_was() {
    let mut recording = Recording::new(READ_STEP);
    let mut counter = CpuCounter::default();
    recording.record(read(1, 10, counter.used(SECOND, SECOND)));
    recording.record(read(6, 10, None));
    // A core over the six seconds since the counter last read.
    recording.record(read(7, 10, counter.used(SECOND * 7, SECOND * 7)));
    let cores = each_step(&recording.curve(), |step| step.millicores);
    assert_eq!(cores, [Some(Some(1000)), Some(Some(1000))]);
}

#[test]
fn a_recording_sent_whole_arrives_as_it_was() {
    let mut recording = Recording::new(READ_STEP);
    recording.record(running(3, Some(2), &[("rustc", 4)]));
    recording.record(read(7, 5, None));
    assert_eq!(sent(&recording).unwrap(), recording);
}

#[test]
fn a_recording_with_steps_no_recording_has_is_refused() {
    let without_length = r#"{"step_seconds":0,"steps":[],"read_ms":0}"#;
    assert!(serde_json::from_str::<Recording>(without_length).is_err());
    let steps = vec![serde_json::Value::Null; MAX_STEPS + 1];
    let too_long = serde_json::json!({"step_seconds": 5, "steps": steps, "read_ms": 0});
    assert!(serde_json::from_value::<Recording>(too_long).is_err());
    let longest = vec![serde_json::Value::Null; MAX_STEPS];
    let fits = serde_json::json!({"step_seconds": 5, "steps": longest, "read_ms": 0});
    assert!(serde_json::from_value::<Recording>(fits).is_ok());
    let endless = format!(r#"{{"step_seconds":{},"steps":[],"read_ms":0}}"#, u64::MAX);
    assert!(serde_json::from_str::<Recording>(&endless).is_err());
    let longest_step = format!(r#"{{"step_seconds":{LONGEST_SENT_STEP},"steps":[],"read_ms":0}}"#);
    assert!(serde_json::from_str::<Recording>(&longest_step).is_ok());
}

/// Sends `recording` and reads it back, as a daemon does.
fn sent(recording: &Recording) -> Result<Recording, serde_json::Error> {
    serde_json::from_str(&serde_json::to_string(recording).unwrap())
}

#[test]
fn a_recording_paused_past_its_steps_arrives_as_it_was() {
    let mut recording = Recording::new(READ_STEP);
    recording.record(read(3500, 5, None));
    // Paused past the hour its 720 steps of 5 seconds span.
    recording.skip(Duration::from_secs(3700));
    assert_eq!(sent(&recording).unwrap(), recording);
}

/// Readings of a run of up to a few days, each `(seconds, memory, cores)`.
fn readings() -> impl Strategy<Value = Vec<(u64, u64, Option<f64>)>> {
    let reading = (0..300_000u64, any::<u64>(), proptest::option::of(0.0..64.0));
    proptest::collection::vec(reading, 0..200)
}

/// A recording of `readings` in steps of `step` seconds, in time order.
fn recorded(step: u64, mut readings: Vec<(u64, u64, Option<f64>)>) -> Recording {
    readings.sort_by_key(|(at, ..)| *at);
    let mut recording = Recording::new(Duration::from_secs(step));
    for (at, memory, cores) in readings {
        recording.record(read(at, memory, cores.map(Cpu::Cores)));
    }
    recording
}

/// Readings of a run of up to a few days, each `(seconds, concurrency,
/// programs)`.
fn runnings() -> impl Strategy<Value = Vec<(u64, Option<u32>, Programs)>> {
    let programs = proptest::collection::btree_map("[a-j]", 1..5u32, 0..8);
    let reading = (0..300_000u64, proptest::option::of(1..64u32), programs);
    proptest::collection::vec(reading, 0..200)
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_step_keeps_the_highest_concurrency_and_most_numerous_programs_of_its_reads(
        step in 1..20u64,
        mut readings in runnings(),
    ) {
        readings.sort_by_key(|(at, ..)| *at);
        let mut recording = Recording::new(Duration::from_secs(step));
        for (at, concurrency, programs) in readings.clone() {
            recording.record(Reading { concurrency, programs, ..read(at, 0, None) });
        }
        let curve = recording.curve();
        let seconds = curve.step().as_secs();
        for (index, kept) in curve.steps().iter().enumerate() {
            let read: Vec<_> = (readings.iter())
                .filter(|(at, ..)| *at / seconds == index as u64)
                .collect();
            let Some(kept) = kept else {
                prop_assert!(read.is_empty(), "step {index} lost {read:?}");
                continue;
            };
            let concurrency = read.iter().filter_map(|(_, concurrency, _)| *concurrency).max();
            prop_assert_eq!(kept.concurrency, concurrency);
            let mut found = Programs::new();
            for (name, count) in read.iter().flat_map(|(_, _, programs)| programs) {
                let most = found.entry(name.clone()).or_default();
                *most = (*most).max(*count);
            }
            prop_assert_eq!(&kept.programs, &crate::programs::kept(found));
        }
    }

    #[test]
    fn every_recording_a_run_builds_arrives_as_it_was(
        step in 1..20u64,
        mut readings in readings(),
        skipped in proptest::collection::vec(any::<bool>(), 200),
    ) {
        readings.sort_by_key(|(at, ..)| *at);
        let mut recording = Recording::new(Duration::from_secs(step));
        for ((at, memory, cores), skipped) in readings.into_iter().zip(skipped) {
            match skipped {
                true => recording.skip(Duration::from_secs(at)),
                false => recording.record(read(at, memory, cores.map(Cpu::Cores))),
            }
        }
        prop_assert_eq!(sent(&recording).unwrap(), recording);
    }

    #[test]
    fn a_curve_holds_at_most_its_step_limit(step in 1..20u64, readings in readings()) {
        let curve = recorded(step, readings).curve();
        prop_assert!(curve.steps().len() <= MAX_STEPS);
    }

    #[test]
    fn each_reading_s_step_holds_at_least_its_memory(
        step in 1..20u64,
        readings in readings(),
    ) {
        let curve = recorded(step, readings.clone()).curve();
        for (at, memory, _) in readings {
            let index = (at / curve.step().as_secs()) as usize;
            let held = curve.steps()[index].as_ref().map(|step| step.memory);
            prop_assert!(held >= Some(memory), "{held:?} at {at}s is below {memory}");
        }
    }

    #[test]
    fn a_curve_keeps_the_run_s_peak(step in 1..20u64, readings in readings()) {
        let peak = readings.iter().map(|(_, memory, _)| *memory).max();
        let curve = recorded(step, readings).curve();
        let kept = curve.steps().iter().flatten().map(|step| step.memory).max();
        prop_assert_eq!(kept, peak);
    }

    #[test]
    fn a_step_s_cpu_lies_within_the_rates_read_in_it(
        step in 1..20u64,
        readings in readings(),
    ) {
        let curve = recorded(step, readings.clone()).curve();
        let seconds = curve.step().as_secs();
        for (index, kept) in curve.steps().iter().enumerate() {
            let Some(millicores) = kept.as_ref().and_then(|kept| kept.millicores) else {
                continue;
            };
            let rates = (readings.iter())
                .filter(|(at, ..)| *at / seconds == index as u64)
                .filter_map(|(_, _, cores)| *cores)
                .map(|cores| cores * 1000.0);
            let (low, high) = rates.fold((f64::MAX, f64::MIN), |(low, high), rate| {
                (low.min(rate), high.max(rate))
            });
            let mean = f64::from(millicores);
            // The step's mean rounds to whole milliseconds and millicores.
            prop_assert!(
                mean >= low.floor() - 1.0 && mean <= high.ceil() + 1.0,
                "{mean} lies outside {low}..{high}"
            );
        }
    }
}
