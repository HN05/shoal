use std::time::Duration;

use shoal_protocol::time::UnixTime;

use super::{
    CiJob, SLEEP_HOLD, ci_run_end, holds_sleep, queued_command_end, queued_job_start,
    running_command_end,
};
use crate::model::{EntryWait, HeldBy};
use crate::state::QueueState;

const NOW: UnixTime = UnixTime::from_seconds(10_000);

fn minutes(count: u64) -> Duration {
    Duration::from_secs(count * 60)
}

fn booked(at: Option<UnixTime>) -> EntryWait {
    EntryWait::Held {
        held_by: HeldBy::Booked {
            needed: 1,
            left: 0,
            at,
            beside: 0,
            whole_machine: false,
        },
        machine: None,
    }
}

#[test]
fn an_update_due_within_the_hold_keeps_the_agent_running() {
    assert!(holds_sleep(false, &[Some(NOW + minutes(4))], NOW));
    assert!(holds_sleep(false, &[Some(NOW + SLEEP_HOLD)], NOW));
}

#[test]
fn an_unknown_later_or_past_update_holds_nothing() {
    let arrivals = [None, Some(NOW + minutes(6)), Some(NOW - minutes(1))];
    assert!(!holds_sleep(false, &arrivals, NOW));
    assert!(!holds_sleep(false, &[], NOW));
}

#[test]
fn one_update_due_soon_holds_beside_unknown_ones() {
    let arrivals = [None, Some(NOW + minutes(30)), Some(NOW + minutes(2))];
    assert!(holds_sleep(false, &arrivals, NOW));
}

#[test]
fn an_agent_that_asked_to_sleep_sleeps_whatever_is_due() {
    assert!(!holds_sleep(true, &[Some(NOW + minutes(1))], NOW));
}

#[test]
fn a_running_command_ends_once_its_expected_duration_has_passed() {
    let end = running_command_end(NOW, minutes(3), Some(minutes(5)), false);
    assert_eq!(end, Some(NOW + minutes(2)));
}

#[test]
fn a_running_command_past_its_estimate_paused_or_unmeasured_has_no_end() {
    assert_eq!(
        running_command_end(NOW, minutes(6), Some(minutes(5)), false),
        None
    );
    assert_eq!(
        running_command_end(NOW, minutes(1), Some(minutes(5)), true),
        None
    );
    assert_eq!(running_command_end(NOW, minutes(1), None, false), None);
}

#[test]
fn a_booked_command_ends_its_duration_after_its_booking() {
    let wait = booked(Some(NOW + minutes(1)));
    let end = queued_command_end(NOW, Some(&wait), Some(minutes(2)));
    assert_eq!(end, Some(NOW + minutes(3)));
}

#[test]
fn a_command_booked_in_the_past_or_next_to_start_counts_from_now() {
    let wait = booked(Some(NOW - minutes(1)));
    let end = queued_command_end(NOW, Some(&wait), Some(minutes(2)));
    assert_eq!(end, Some(NOW + minutes(2)));
    let end = queued_command_end(NOW, Some(&EntryWait::Next), Some(minutes(2)));
    assert_eq!(end, Some(NOW + minutes(2)));
}

#[test]
fn a_queued_command_without_a_booking_or_estimate_has_no_end() {
    let memory = EntryWait::Held {
        held_by: HeldBy::Memory {
            needed: 1,
            left: 0,
            whole_machine: false,
        },
        machine: None,
    };
    let runs_for = Some(minutes(2));
    for wait in [
        Some(memory),
        Some(booked(None)),
        Some(EntryWait::Blocked),
        None,
    ] {
        let end = queued_command_end(NOW, wait.as_ref(), runs_for);
        assert_eq!(end, None, "{wait:?}");
    }
    let wait = booked(Some(NOW));
    assert_eq!(queued_command_end(NOW, Some(&wait), None), None);
}

#[test]
fn a_ci_run_ends_with_its_latest_job() {
    let jobs = [
        CiJob {
            starts: Some(NOW - minutes(4)),
            runs_for: Some(minutes(5)),
        },
        CiJob {
            starts: Some(NOW),
            runs_for: Some(minutes(3)),
        },
        CiJob {
            starts: Some(NOW + minutes(1)),
            runs_for: Some(minutes(1)),
        },
    ];
    assert_eq!(ci_run_end(NOW, &jobs), Some(NOW + minutes(3)));
}

#[test]
fn a_ci_job_booked_later_ends_its_duration_after_its_booking() {
    let jobs = [CiJob {
        starts: Some(NOW + minutes(2)),
        runs_for: Some(minutes(3)),
    }];
    assert_eq!(ci_run_end(NOW, &jobs), Some(NOW + minutes(5)));
}

#[test]
fn a_ci_run_with_an_unknown_start_unmeasured_or_overrunning_job_has_no_end() {
    let measured = CiJob {
        starts: Some(NOW),
        runs_for: Some(minutes(3)),
    };
    let unbooked = CiJob {
        starts: None,
        runs_for: Some(minutes(3)),
    };
    let unmeasured = CiJob {
        starts: Some(NOW),
        runs_for: None,
    };
    let overrunning = CiJob {
        starts: Some(NOW - minutes(6)),
        runs_for: Some(minutes(5)),
    };
    for other in [unbooked, unmeasured, overrunning] {
        assert_eq!(ci_run_end(NOW, &[measured, other]), None, "{other:?}");
    }
}

#[test]
fn a_queued_ci_job_starts_at_its_booking_and_an_admitted_one_now() {
    let wait = booked(Some(NOW + minutes(2)));
    let start = queued_job_start(NOW, QueueState::Queued, Some(&wait));
    assert_eq!(start, Some(NOW + minutes(2)));
    assert_eq!(queued_job_start(NOW, QueueState::Starting, None), Some(NOW));
}

#[test]
fn a_queued_ci_job_without_a_booking_has_no_start() {
    let held = EntryWait::Held {
        held_by: HeldBy::MaxJobs,
        machine: None,
    };
    for wait in [Some(&held), None] {
        let start = queued_job_start(NOW, QueueState::Queued, wait);
        assert_eq!(start, None, "{wait:?}");
    }
}
