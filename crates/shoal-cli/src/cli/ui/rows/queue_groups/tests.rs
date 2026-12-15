use super::*;
use crate::model::{HeldBy, MissingReading};

fn listed(name: &str, state: &str, wait: Option<EntryWait>, machine: Option<&str>) -> MachineEntry {
    let mut entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": name, "kind": "launch", "repository_id": "a", "name": name,
        "agent": "claude", "issue_title": null, "state": state,
        "position": null, "created_at": 0, "space_id": null,
    }))
    .expect("a queue entry");
    entry.wait = wait;
    MachineEntry {
        machine: machine.map(|name| shoal_protocol::hub::Machine {
            id: name.into(),
            name: name.into(),
        }),
        here: machine.is_none_or(|name| name == "laptop"),
        repository: None,
        entry,
    }
}

fn held(held_by: HeldBy, machine: Option<HoldCause>) -> Option<EntryWait> {
    Some(EntryWait::Held { held_by, machine })
}

fn disk() -> HoldCause {
    HoldCause::Disk {
        path: "/workspaces".into(),
        free: 1 << 30,
        opens: 2 << 30,
    }
}

#[test]
fn the_listing_groups_entries_by_state_keeping_their_order() {
    let mut queues = Queues {
        entries: vec![
            listed("blocked", "queued", Some(EntryWait::Blocked), None),
            listed("held", "queued", held(HeldBy::MaxJobs, None), None),
            listed("failed", "failed", None, None),
            listed("first", "queued", Some(EntryWait::Next), None),
            listed("asleep", "queued", Some(EntryWait::WaitsForUpdate), None),
            listed("second", "queued", Some(EntryWait::Next), None),
            listed("starting", "starting", None, None),
        ],
        ..Queues::default()
    };
    group_queue(&mut queues);
    let names: Vec<&str> = (queues.entries.iter())
        .map(|listed| listed.entry.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "starting", "first", "second", "held", "asleep", "blocked", "failed"
        ]
    );
    let rows = names.iter().map(|name| format!("row {name}")).collect();
    assert_eq!(
        queue_lines(&queues, rows),
        [
            "Starting",
            "row starting",
            "Next",
            "row first",
            "row second",
            "Held",
            "row held",
            "Waiting for an update",
            "row asleep",
            "Blocked",
            "row blocked",
            "Failed",
            "row failed",
        ]
    );
}

#[test]
fn a_machine_wide_hold_heads_the_listing_once_with_the_entries_it_holds() {
    let queues = Queues {
        entries: vec![
            listed("a", "queued", held(HeldBy::Disk, Some(disk())), None),
            listed("b", "queued", held(HeldBy::Recovery, Some(disk())), None),
            listed("c", "queued", held(HeldBy::MaxJobs, None), None),
        ],
        ..Queues::default()
    };
    let rows = vec!["a".into(), "b".into(), "c".into()];
    let lines = queue_lines(&queues, rows);
    assert_eq!(
        lines[..2],
        [
            "admission held: 1.0 GiB disk free at /workspaces (opens at 2.0 GiB), 2 entries waiting",
            "Held"
        ]
    );
}

#[test]
fn each_machines_hold_names_its_machine_where_several_are_listed() {
    let reading = MissingReading::Memory;
    let queues = Queues {
        entries: vec![
            listed(
                "a",
                "queued",
                held(HeldBy::Disk, Some(disk())),
                Some("laptop"),
            ),
            listed(
                "b",
                "queued",
                held(
                    HeldBy::Reading { reading },
                    Some(HoldCause::Reading { reading }),
                ),
                Some("fedora"),
            ),
        ],
        ..Queues::default()
    };
    let lines = queue_lines(&queues, vec!["a".into(), "b".into()]);
    assert!(
        lines[0].starts_with("laptop: admission held: 1.0 GiB"),
        "{lines:?}"
    );
    assert_eq!(
        lines[1],
        "fedora: admission held: no reading of the machine's memory, 1 entry waiting"
    );
}

#[test]
fn disk_shortfall_precedes_queue_entries_after_paging() {
    let queues = Queues {
        disk: Some(crate::model::DiskStatus {
            machine: "desktop".into(),
            path: "/home".into(),
            problem: crate::model::DiskProblem::LowSpace,
            free_bytes: Some(43 << 20),
            reopen_bytes: 5 << 30,
            cleanup_exhausted: true,
        }),
        entries: vec![listed("a", "queued", held(HeldBy::Disk, None), None)],
        ..Queues::default()
    };
    let queues = Queues::from_parts(queues.into_parts());
    let lines = queue_lines(&queues, vec!["a".into()]);
    for expected in [
        "/home",
        "desktop",
        "43 MiB free",
        "5.0 GiB required",
        "Free 5.0 GiB more",
    ] {
        assert!(lines[0].contains(expected), "{lines:?}");
    }
}
