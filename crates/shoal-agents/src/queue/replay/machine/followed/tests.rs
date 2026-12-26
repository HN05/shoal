use shoal_curves::{Cpu, FifoUse, Programs};

use super::*;

const GIB: u64 = 1 << 30;

/// The readings of a run that holds 8 GiB for its first tenth and 1 GiB
/// after, at a core, over `minutes`.
fn opening_peak(minutes: u32) -> Vec<Reading> {
    let steps = minutes * 12;
    (1..=steps)
        .map(|step| Reading {
            at: READ_STEP * step,
            memory: if step <= steps / 10 { 8 * GIB } else { GIB },
            cpu: Some(Cpu::Cores(1.0)),
            concurrency: None,
            programs: Programs::new(),
            fifo: FifoUse::Unknown,
        })
        .collect()
}

fn curve(readings: Vec<Reading>) -> Curve {
    let mut recording = Recording::new(READ_STEP);
    for reading in readings {
        recording.record(reading);
    }
    recording.curve()
}

#[test]
fn a_run_slowed_to_twice_its_earlier_runs_keeps_the_curve_read_as_it_ran() {
    let earlier: Vec<Curve> = (0..3).map(|_| curve(opening_peak(20))).collect();
    let mut followed = Followed::new(Some(Forecast::new(&earlier, None, Default::default())));

    for reading in opening_peak(40) {
        followed.record(reading);
    }
    let run = followed.end(Duration::from_secs(40 * 60));

    let shortfall = run.shortfall.expect("a forecast that predicted the run");
    assert!(shortfall < GIB, "{} GiB", shortfall / GIB);
    assert_eq!(run.curve, curve(opening_peak(40)));
}
