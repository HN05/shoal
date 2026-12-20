use std::time::Duration;

use shoal_curves::{Cpu, FifoUse, READ_STEP, Reading, Recording};

use super::CpuCurve;

/// A curve read at each of `cores`, one reading a step, `None` for a step
/// whose reading had no CPU.
fn curve(cores: &[Option<f64>]) -> shoal_curves::Curve {
    let mut recording = Recording::new(READ_STEP);
    for (index, cores) in cores.iter().enumerate() {
        recording.record(Reading {
            at: READ_STEP * (index as u32 + 1),
            memory: 1,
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
    let cpu = CpuCurve::of(&curve(&[Some(4.0), None, Some(2.0)])).expect("a curve with CPU");
    let step = |index: u32| cpu.at(READ_STEP * index + Duration::from_secs(1));

    assert_eq!(cpu.mean(), 3000);
    assert_eq!(
        (step(1), step(2), step(3), step(9)),
        (4000, 3000, 2000, 3000)
    );
}

#[test]
fn a_curve_that_read_no_cpu_gives_none() {
    assert_eq!(CpuCurve::of(&curve(&[None, None])), None);
    assert_eq!(CpuCurve::of(&shoal_curves::Curve::default()), None);
}

#[test]
fn a_shorter_run_skips_its_curve_s_start_and_a_longer_one_repeats_its_first_step() {
    let step = Duration::from_secs(60);
    let cpu = CpuCurve::of_steps(step, vec![8000, 8000, 1000]);
    let steps = |cpu: &CpuCurve, count: u32| -> Vec<u32> {
        (0..count).map(|index| cpu.at(step * index)).collect()
    };

    let shorter = cpu.ending_alike(step * 3, step);
    let longer = cpu.ending_alike(step * 3, step * 4);

    assert_eq!(steps(&shorter, 1), [1000]);
    assert_eq!(steps(&longer, 4), [8000, 8000, 8000, 1000]);
}
