use super::*;
use shoal_protocol::runs::Margin;

#[test]
fn a_command_waiting_for_memory_names_its_estimate() {
    let margin = Margin {
        memory: 1 << 30,
        errors: EstimateSource::Own,
    };
    let estimate = Estimate {
        memory: 4 << 30,
        source: EstimateSource::Family,
        margin: Some(margin),
        duration: None,
    };
    let memory = HeldBy::Memory {
        needed: 4 << 30,
        left: 1 << 30,
        whole_machine: false,
    };
    assert_eq!(
        command_held_label(&memory, Some(&estimate)),
        "memory: needs 4.0 GiB, 1.0 GiB left; estimate 4.0 GiB: 3.0 GiB from its family's runs, 1.0 GiB margin from its own errors"
    );
    assert_eq!(
        command_held_label(&memory, None),
        "memory: needs 4.0 GiB, 1.0 GiB left"
    );
    assert_eq!(
        command_held_label(&HeldBy::Disk, Some(&estimate)),
        "low disk space"
    );
}

#[test]
fn a_reading_hold_names_the_missing_reading() {
    let held = |reading| HeldBy::Reading { reading };
    assert_eq!(
        held_by_label(&held(MissingReading::Cpu)),
        "no reading of the CPU"
    );
    let machine = HoldCause::Reading {
        reading: MissingReading::WorkMemory,
    };
    assert_eq!(
        machine_hold_label(&machine, 1),
        "admission held: no reading of the work's memory, 1 entry waiting"
    );
}

#[test]
fn a_build_counted_at_the_whole_machine_says_so_beside_its_estimate() {
    let margin = Margin {
        memory: 108 << 30,
        errors: EstimateSource::Family,
    };
    let estimate = Estimate {
        memory: 122 << 30,
        source: EstimateSource::Own,
        margin: Some(margin),
        duration: None,
    };
    let memory = HeldBy::Memory {
        needed: 51 << 30,
        left: 8 << 30,
        whole_machine: true,
    };
    assert_eq!(
        command_held_label(&memory, Some(&estimate)),
        "memory: needs 51.0 GiB, the whole machine, 8.0 GiB left; estimate 122.0 GiB: 14.0 GiB from its own runs, 108.0 GiB margin from its family's errors"
    );
}

#[test]
fn an_estimate_without_a_margin_names_its_runs_alone() {
    let estimate = Estimate {
        memory: 3 << 30,
        source: EstimateSource::Repository,
        margin: None,
        duration: None,
    };
    assert_eq!(
        estimate_label(&estimate),
        "3.0 GiB from the repository's commands"
    );
}

#[test]
fn an_upstream_limit_names_its_model_and_upstream_when_it_knows_them() {
    let until = shoal_protocol::time::UnixTime::from_seconds(1_700_000_000);
    let limit = |model: Option<&str>, upstream: Option<&str>| HeldBy::UpstreamLimit {
        limit: ServiceLimit::RateLimited,
        until,
        model: model.map(str::to_owned),
        upstream: upstream.map(str::to_owned),
        reported_by: None,
        next_probe: None,
    };
    let at = until.local_minutes();
    assert_eq!(
        held_by_label(&limit(Some("glm-5.3"), Some("https://gateway"))),
        format!("upstream rate limited on glm-5.3 at https://gateway until {at}")
    );
    assert_eq!(
        held_by_label(&limit(Some("opus"), None)),
        format!("upstream rate limited on opus until {at}")
    );
}

#[test]
fn an_upstream_limit_names_the_machine_that_reported_it_and_its_next_probe() {
    let until = shoal_protocol::time::UnixTime::from_seconds(1_700_000_000);
    let next_probe = shoal_protocol::time::UnixTime::from_seconds(1_699_990_000);
    let limit = HeldBy::UpstreamLimit {
        limit: ServiceLimit::Exhausted,
        until,
        model: None,
        upstream: None,
        reported_by: Some("fedora".into()),
        next_probe: Some(next_probe),
    };
    assert_eq!(
        held_by_label(&limit),
        format!(
            "upstream out of quota until {}, reported by fedora, next probe at {}",
            until.local_minutes(),
            next_probe.local_minutes()
        )
    );
}

#[test]
fn an_oom_backoff_names_its_kills_and_when_it_ends() {
    let until = shoal_protocol::time::UnixTime::from_seconds(1_700_000_000);
    let backoff = HeldBy::OomBackoff { kills: 3, until };
    let label = held_by_label(&backoff);
    assert!(
        label.contains("3 OOM kills") && label.ends_with(&until.local_minutes()),
        "{label}"
    );
}

fn waiting(blockers: &[&str]) -> QueueEntry {
    let mut entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "q1",
        "kind": "launch",
        "repository_id": "repo",
        "name": "ui",
        "agent": "claude",
        "issue_title": null,
        "state": "queued",
        "position": 15,
        "created_at": 0,
        "space_id": "ui",
    }))
    .unwrap();
    entry.blockers = blockers.iter().map(|&blocker| blocker.to_owned()).collect();
    entry
}

#[test]
fn a_queued_agent_names_its_space_only_when_asked_and_joins_its_blockers() {
    let blocked = waiting(&["its setup", "the hub's pool"]);
    assert_eq!(
        queued_in(None, &blocked),
        "Queued claude at position 15, blocked by its setup and the hub's pool"
    );
    assert_eq!(
        queued_in(Some("ui"), &waiting(&[])),
        "Queued claude in ui at position 15"
    );
}

#[test]
fn an_estimate_names_how_long_its_build_takes_where_that_is_known() {
    let estimate = Estimate {
        memory: 3 << 30,
        source: EstimateSource::Repository,
        margin: None,
        duration: Some(shoal_protocol::runs::ExpectedDuration {
            seconds: 720,
            margin: 120,
            source: EstimateSource::Own,
            errors: EstimateSource::Family,
        }),
    };
    assert_eq!(
        estimate_label(&estimate),
        "3.0 GiB from the repository's commands; 12m 0s: 10m 0s from its own runs, 2m 0s margin from its family's errors"
    );
}

#[test]
fn the_highest_ranked_build_waiting_for_memory_names_its_booking() {
    let at = UnixTime::from_seconds(1_700_000_000);
    let booked = |at| HeldBy::Booked {
        needed: 4 << 30,
        left: 1 << 30,
        whole_machine: false,
        at,
    };
    assert_eq!(
        held_by_label(&booked(Some(at))),
        format!(
            "memory: needs 4.0 GiB, 1.0 GiB left; booked for {}",
            at.local_minutes()
        )
    );
    assert!(
        held_by_label(&booked(None)).ends_with("booked once a build of unknown length ends"),
        "{}",
        held_by_label(&booked(None))
    );
}

#[test]
fn a_build_behind_a_booking_names_when_it_would_end() {
    let booked = UnixTime::from_seconds(1_700_000_000);
    let ends = UnixTime::from_seconds(1_700_000_600);
    let behind = |ends| HeldBy::BehindBooking {
        booked: Some(booked),
        ends,
    };
    let label = held_by_label(&behind(Some(ends)));
    assert!(
        label.contains(&format!("booked for {}", booked.local_minutes()))
            && label.contains(&format!("would end at {}", ends.local_minutes())),
        "{label}"
    );
    let unknown = held_by_label(&behind(None));
    assert!(unknown.contains("has no predicted length"), "{unknown}");
    let unbooked = HeldBy::BehindBooking {
        booked: None,
        ends: Some(ends),
    };
    let label = held_by_label(&unbooked);
    assert!(label.contains("unknown length"), "{label}");
}

fn memory_hold(stall_percent: Option<u8>, full_stall_percent: Option<u8>) -> HoldCause {
    HoldCause::Memory {
        used_percent: 95,
        stall_percent,
        full_stall_percent,
        opens: shoal_protocol::model::OpenLevels {
            used_percent: 80,
            stall_percent: 5,
            full_stall_percent: 3,
        },
        stop: shoal_protocol::model::MemoryLevel {
            used_percent: 98,
            stall_percent: 40,
        },
    }
}

#[test]
fn a_memory_hold_names_its_reading_levels_and_entries() {
    assert_eq!(
        machine_hold_label(&memory_hold(Some(2), Some(1)), 18),
        "admission held: memory 95% in use (opens below 80%, stops work at 98%), 18 entries waiting"
    );
    let stalled = machine_hold_label(&memory_hold(Some(12), None), 1);
    assert!(
        stalled.contains("), tasks stalled 12% of the last minute (opens below 5%)")
            && stalled.ends_with("1 entry waiting"),
        "{stalled}"
    );
}

/// Every task's ten-second stall holds admission whatever the minute's
/// stall reads.
#[test]
fn a_memory_hold_names_every_tasks_stall_past_its_level() {
    let label = machine_hold_label(&memory_hold(Some(0), Some(4)), 2);
    assert!(
        label.contains("every task stalled 4% of the last 10 seconds (opens below 3%)")
            && !label.contains("tasks stalled 0%"),
        "{label}"
    );
}

#[test]
fn a_disk_hold_names_the_filesystem_what_is_free_and_where_it_opens() {
    let disk = HoldCause::Disk {
        path: "/home/user/workspaces".into(),
        free: 3 << 30,
        opens: 10 << 30,
    };
    assert_eq!(
        machine_hold_label(&disk, 2),
        "admission held: 3.0 GiB disk free at /home/user/workspaces (opens at 10.0 GiB), 2 entries waiting"
    );
}

#[test]
fn an_entry_the_shown_hold_holds_says_only_held() {
    let wait = EntryWait::Held {
        held_by: HeldBy::Disk,
        machine: Some(HoldCause::Disk {
            path: "/workspaces".into(),
            free: 1 << 30,
            opens: 10 << 30,
        }),
    };
    assert_eq!(wait_label(&wait, true).as_deref(), Some("held"));
    assert_eq!(
        wait_label(&wait, false).as_deref(),
        Some("held by low disk space")
    );
    let own = EntryWait::Held {
        held_by: HeldBy::MaxJobs,
        machine: None,
    };
    assert_eq!(
        wait_label(&own, true).as_deref(),
        Some("held by machine.max_jobs")
    );
}

#[test]
fn a_macos_memory_hold_names_its_level() {
    let native = HoldCause::NativeMemory {
        pressure: NativePressure::Critical,
    };
    let label = machine_hold_label(&native, 1);
    assert!(
        label.contains("memory pressure critical (opens at normal)"),
        "{label}"
    );
}
