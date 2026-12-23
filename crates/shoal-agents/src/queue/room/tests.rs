use super::*;
use crate::capacity::AgentRoom;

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

/// Limits whose readings let an agent start, with `count` heavy slots.
fn open(count: Option<u32>) -> Limits {
    Limits {
        global: count,
        ..Limits::new(AgentRoom::Open, Room::Idle { beside: None })
    }
}

/// Placement sends new work to a machine whose memory reads healthy, though
/// admission starts an agent here too.
#[test]
fn a_machine_past_a_memory_warning_reports_no_room() {
    assert_eq!(
        free(MemoryState::Unhealthy, &[None], &open(None)),
        (0, false)
    );
}

#[test]
fn a_machine_reports_the_start_a_pass_makes_whatever_memory_is_left() {
    let no_memory = Limits {
        measured: Room::Free {
            memory: 0,
            deficit: 0,
            unestimated: 2 << 30,
        },
        ..open(Some(4))
    };
    assert_eq!(free(MemoryState::Healthy, &[None], &no_memory), (1, true));
    let full = [None, None, None, None];
    assert_eq!(free(MemoryState::Healthy, &full, &no_memory), (0, true));
}

#[test]
fn a_machine_without_memory_readings_reports_each_start_its_count_leaves() {
    // A pass without memory readings starts every launch the count allows.
    let unpaced = Limits {
        paced: false,
        ..open(Some(4))
    };
    assert_eq!(free(MemoryState::Healthy, &[None], &unpaced), (3, true));
    // Low disk on an idle machine lets one start through.
    let low_disk = Limits {
        room: AgentRoom::OneOnly,
        ..unpaced
    };
    assert_eq!(free(MemoryState::Healthy, &[], &low_disk), (1, true));
}
