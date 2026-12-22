use super::*;
use crate::capacity::Activity;
use std::time::Duration;

/// A queued entry of `kind`.
fn entry(id: &str, kind: QueueKind) -> QueuedRow {
    QueuedRow {
        id: QueueEntryId::from(id.to_owned()),
        repository: None,
        kind,
        execution: None,
        workspace: None,
        started_here: true,
        automatic: false,
        by_user: false,
        job: None,
        mode: None,
        agent: "claude".into(),
        model: None,
        moving: false,
        blocked: false,
        at_once: false,
        queued_at: crate::time::UnixTime::from_seconds(0),
    }
}

#[test]
fn a_launch_in_a_moving_space_waits_for_no_room() {
    let queued = [
        entry("launch", QueueKind::Launch),
        QueuedRow {
            moving: true,
            ..entry("moving", QueueKind::Launch)
        },
    ];
    let light = Light::default();
    let heavy: Vec<String> = (heavy_entries(&queued, &light))
        .map(|row| row.id.to_string())
        .collect();
    assert_eq!(heavy, ["launch"]);
}

#[test]
fn a_launch_blocked_by_other_work_or_a_claim_waits_for_no_room() {
    let queued = [
        entry("launch", QueueKind::Launch),
        QueuedRow {
            blocked: true,
            ..entry("blocked", QueueKind::Launch)
        },
    ];
    let light = Light::default();
    let heavy: Vec<String> = (heavy_entries(&queued, &light))
        .map(|row| row.id.to_string())
        .collect();
    assert_eq!(heavy, ["launch"]);
}

#[test]
fn a_job_starts_no_heavy_agent() {
    let queued = [
        entry("launch", QueueKind::Launch),
        entry("restore", QueueKind::Restore),
        entry("job", QueueKind::Job),
    ];
    let light = Light::default();
    let heavy: Vec<String> = (heavy_entries(&queued, &light))
        .map(|row| row.id.to_string())
        .collect();
    assert_eq!(heavy, ["launch", "restore"]);
}

#[test]
fn a_restore_waits_for_room_unless_its_update_has_not_come() {
    assert!(waits_for_room(Wake::Slot));
    assert!(waits_for_room(Wake::Recovery { keeps_slot: true }));
    assert!(waits_for_room(Wake::Update { due: true }));
    assert!(!waits_for_room(Wake::Update { due: false }));
}

#[test]
fn a_machine_held_by_memory_stall_reports_no_room() {
    // Memory in use leaves room, but stall has yet to settle.
    let stalled = HostSample {
        memory: MemoryState::Unhealthy,
        memory_room: Some(32 << 30),
        disk: None,
        outside_room: None,
        reserve_short: 0,
        lent: crate::capacity::Lent::default(),
    };
    let running = Activity::Running {
        age: Duration::from_secs(3600),
        memory: Some(4 << 30),
    };
    let agents = crate::capacity::Agents::count([running]);
    let room = crate::capacity::room(&stalled, agents, &Default::default());
    let dynamic = Limits::new(room.clone(), room);
    assert_eq!(free(stalled.memory, &[None], &dynamic), (0, false));
    // A count with slots to spare starts one heavy agent a pass, where
    // memory leaves room.
    let fixed = |room| Limits {
        global: Some(4),
        ..Limits::new(room, Room::Idle { beside: None })
    };
    let ample = Room::Free {
        memory: 32 << 30,
        deficit: 0,
        agent: 2 << 30,
    };
    assert_eq!(
        free(stalled.memory, &[None], &fixed(ample.clone())),
        (0, false)
    );
    assert_eq!(
        free(MemoryState::Healthy, &[None], &fixed(ample)),
        (1, true)
    );
    let no_memory = Room::Free {
        memory: 0,
        deficit: 0,
        agent: 2 << 30,
    };
    assert_eq!(
        free(MemoryState::Healthy, &[None], &fixed(no_memory)),
        (0, true)
    );
}

#[test]
fn a_machine_without_memory_readings_reports_each_start_its_count_leaves() {
    // A pass without memory readings starts every launch the count allows.
    let unpaced = Limits {
        global: Some(4),
        paced: false,
        ..Limits::new(
            Room::Free {
                memory: u64::MAX,
                deficit: 0,
                agent: 2 << 30,
            },
            Room::Idle { beside: None },
        )
    };
    assert_eq!(free(MemoryState::Healthy, &[None], &unpaced), (3, true));
    // Low disk on an idle machine lets one start through.
    let low_disk = Limits {
        room: Room::Idle { beside: None },
        ..unpaced
    };
    assert_eq!(free(MemoryState::Healthy, &[], &low_disk), (1, true));
}
