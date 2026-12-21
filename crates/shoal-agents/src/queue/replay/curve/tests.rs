use std::time::Duration;

use shoal_curves::{Cpu, FifoUse, READ_STEP, Reading, Recording};

use super::RunCurve;

/// A curve read at each of `cores`, one reading a step, `None` for a step
/// whose reading had no CPU.
fn curve(cores: &[Option<f64>]) -> shoal_curves::Curve {
    let readings: Vec<_> = cores.iter().map(|cores| (1, *cores)).collect();
    curve_of(&readings)
}

/// A curve of one reading a step, each of its bytes and cores.
fn curve_of(readings: &[(u64, Option<f64>)]) -> shoal_curves::Curve {
    let mut recording = Recording::new(READ_STEP);
    for (index, (memory, cores)) in readings.iter().enumerate() {
        recording.record(Reading {
            at: READ_STEP * (index as u32 + 1),
            memory: *memory,
            cpu: cores.map(Cpu::Cores),
            concurrency: None,
            programs: Default::default(),
            fifo: FifoUse::Unknown,
        });
    }
    recording.curve()
}

#[test]
fn a_step_without_a_cpu_reading_and_the_time_past_the_curve_take_the_mean() {
    let cpu = RunCurve::of(&curve(&[Some(4.0), None, Some(2.0)])).expect("a curve");
    let step = |index: u32| cpu.cpu_at(READ_STEP * index + Duration::from_secs(1));

    assert_eq!(cpu.mean_cpu(), Some(3000));
    assert_eq!(
        (step(1), step(2), step(3), step(9)),
        (Some(4000), Some(3000), Some(2000), Some(3000))
    );
}

#[test]
fn a_curve_that_read_no_cpu_keeps_its_memory() {
    let curve = RunCurve::of(&curve_of(&[(3, None), (5, None)])).expect("a curve");

    assert_eq!(curve.cpu_at(Duration::ZERO), None);
    assert_eq!(curve.memory_at(READ_STEP * 2), Some(5));
    assert_eq!(RunCurve::of(&shoal_curves::Curve::default()), None);
}

#[test]
fn memory_follows_the_steps_and_the_most_so_far_keeps_their_peak() {
    let step = Duration::from_secs(60);
    let curve = RunCurve::of_memory(step, vec![2, 9, 4]);
    let at = |index: u32| step * index + Duration::from_secs(1);

    let held: Vec<_> = (0..4).map(|index| curve.memory_at(at(index))).collect();
    let most: Vec<_> = (0..4).map(|index| curve.most_until(at(index))).collect();

    assert_eq!(held, [Some(2), Some(9), Some(4), Some(4)]);
    assert_eq!(most, [Some(2), Some(9), Some(9), Some(9)]);
}

#[test]
fn a_shorter_run_skips_its_curve_s_start_and_a_longer_one_repeats_its_first_step() {
    let step = Duration::from_secs(60);
    let cpu = RunCurve::of_steps(step, vec![8000, 8000, 1000]);
    let steps = |cpu: &RunCurve, count: u32| -> Vec<Option<u32>> {
        (0..count).map(|index| cpu.cpu_at(step * index)).collect()
    };

    let shorter = cpu.ending_alike(step * 3, step);
    let longer = cpu.ending_alike(step * 3, step * 4);

    assert_eq!(steps(&shorter, 1), [Some(1000)]);
    assert_eq!(steps(&longer, 4), [8000, 8000, 8000, 1000].map(Some));
}
