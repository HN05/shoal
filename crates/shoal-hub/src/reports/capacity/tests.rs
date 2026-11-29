use shoal_schedule::placement::snapshot::{Demand, Registered};

use super::*;

/// A capacity whose one repository kept the machine busy for `seconds`.
fn busy(seconds: u64) -> Capacity {
    let demand = Demand {
        busy_seconds: seconds,
        heavy_waiting: 0,
    };
    Capacity {
        repositories: vec![Registered {
            origin: "example.com/owner/repo".into(),
            agents: Vec::new(),
            demand,
        }],
        ..Capacity::default()
    }
}

#[test]
fn a_report_goes_once_a_repository_s_busy_time_moves_by_a_step() {
    let step = BUSY_STEP.as_secs();
    assert!(!moved(&busy(step), &busy(2 * step - 1)));
    assert!(moved(&busy(step), &busy(2 * step)));
}

#[test]
fn a_report_goes_at_once_as_memory_turns_unhealthy_within_a_memory_step() {
    let roomy = Capacity {
        heavy_free: 1,
        light_free: true,
        memory_free: Some(MEMORY_STEP + 1),
        ..Capacity::default()
    };
    let held = Capacity {
        heavy_free: 0,
        light_free: false,
        memory_free: Some(MEMORY_STEP),
        ..Capacity::default()
    };
    assert!(moved(&roomy, &held));
    assert!(moved(&held, &roomy));
}

/// A measurement of `capacity`, or of none when it failed.
fn measured(capacity: Result<Capacity>) -> Measurement {
    Measurement {
        capacity,
        medians: None,
        power: None,
    }
}

#[test]
fn a_failed_measurement_says_why_until_the_machine_has_a_capacity() {
    let mut current = Measured::default();
    let failed = || measured(Err(anyhow::anyhow!("the queue is unreadable")));
    assert!(current.take(failed()));
    let unmeasured = current.unmeasured.clone().unwrap();
    assert_eq!(unmeasured.failed, Unreportable::Measure);
    assert_eq!(unmeasured.error, "the queue is unreadable");
    assert!(!current.take(failed()));
    assert!(current.take(measured(Ok(busy(0)))));
    assert_eq!(current.unmeasured, None);
    // The capacity it measured before still places it.
    assert!(!current.take(failed()));
    assert_eq!(current.unmeasured, None);
}
