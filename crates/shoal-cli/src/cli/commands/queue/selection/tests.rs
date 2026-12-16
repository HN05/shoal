use super::*;

fn listed(id: &str, kind: &str, space: &str, here: bool) -> MachineEntry {
    serde_json::from_value(serde_json::json!({
        "machine": {"id": "fedora", "name": "fedora"},
        "here": here,
        "entry": {
            "id": id,
            "kind": kind,
            "repository_id": "repo",
            "name": space,
            "agent": "claude",
            "issue_title": null,
            "state": "queued",
            "position": 1,
            "created_at": 0,
            "space_id": space,
        },
    }))
    .unwrap()
}

fn pooled(space: &str) -> PooledEntry {
    serde_json::from_value(serde_json::json!({"id": space, "number": 5, "name": "docs"})).unwrap()
}

#[test]
fn what_waits_is_each_queued_entry_then_each_pooled_start() {
    let mut starting = listed("starting", "launch", "near", true);
    starting.entry.state = QueueState::Starting;
    let queues = Queues {
        entries: vec![listed("launch", "launch", "near", true), starting],
        pooled: vec![pooled("pooled")],
        ..Queues::default()
    };
    let names: Vec<String> = (Waiting::in_queues(queues).iter())
        .map(|waiting| waiting.name().to_string())
        .collect();
    assert_eq!(names, ["near", "docs"]);
}

#[test]
fn the_picker_labels_entries_and_pooled_starts_by_their_rows() {
    let waiting = [
        Waiting::Entry(Box::new(listed("launch", "launch", "near", true))),
        Waiting::Pooled(pooled("pooled")),
        Waiting::Entry(Box::new(listed("tests", "command", "away", false))),
    ];
    let entry_rows = vec!["3 near".into(), "7 away".into()];
    let labels = labelled(&waiting, entry_rows, vec!["5 docs".into()]);
    assert_eq!(
        labels,
        [
            ("0".into(), "3 near".into()),
            ("1".into(), "5 docs".into()),
            ("2".into(), "7 away".into()),
        ]
    );
}

#[test]
fn a_picked_pooled_start_stays_a_pooled_target() {
    // Named again by its space, a start a machine claimed meanwhile would
    // resolve to that machine's queue entry.
    let target = QueueTarget::from(Waiting::Pooled(pooled("pooled")));
    assert!(matches!(target, QueueTarget::Pooled(space) if space.id == "pooled"));
    let target = QueueTarget::from(Waiting::Entry(Box::new(listed(
        "launch", "launch", "near", true,
    ))));
    assert!(matches!(target, QueueTarget::Entry(listed) if listed.entry.id == "launch"));
}
