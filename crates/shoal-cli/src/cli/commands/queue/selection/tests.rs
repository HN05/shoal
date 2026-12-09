use super::*;

/// An entry of `kind` for the space `space`, on fedora unless `here`.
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

/// The ID of the entry `selector` names among `queues`, where `near` is
/// space 3 and `away`, which runs on fedora, is 7 in the hub.
fn named(queues: &Queues, selector: SpaceSelector) -> Result<Option<String>> {
    let numbers = ui::SpaceNumbers::from([("near".into(), 3.into()), ("away".into(), 7.into())]);
    let entry = space_entry(queues, &numbers, &selector)?;
    Ok(entry.map(|listed| listed.entry.id.to_string()))
}

#[test]
fn a_space_selector_names_the_agent_entry_of_its_space_on_any_machine() {
    let queues = Queues {
        entries: vec![
            listed("tests", "command", "away", false),
            listed("restore", "restore", "away", false),
            listed("launch", "launch", "near", true),
        ],
        ..Queues::default()
    };
    let named = |selector| named(&queues, selector).unwrap();
    assert_eq!(
        named(SpaceSelector::Number(7.into())).as_deref(),
        Some("restore")
    );
    assert_eq!(
        named(SpaceSelector::id(&"away".into())).as_deref(),
        Some("restore")
    );
    assert_eq!(
        named(SpaceSelector::Number(3.into())).as_deref(),
        Some("launch")
    );
    assert_eq!(named(SpaceSelector::Number(9.into())), None);
    let away = queues.find("restore").unwrap();
    assert_eq!(
        Selected::of(away).machine.as_ref().map(MemberId::as_str),
        Some("fedora")
    );
}

#[test]
fn a_space_selector_names_the_only_entry_of_a_space_without_an_agent_entry() {
    let queues = Queues {
        entries: vec![listed("tests", "command", "near", true)],
        ..Queues::default()
    };
    assert_eq!(
        named(&queues, SpaceSelector::Number(3.into()))
            .unwrap()
            .as_deref(),
        Some("tests")
    );
}

#[test]
fn a_space_selector_refuses_several_entries_without_an_agent_entry() {
    let queues = Queues {
        entries: vec![
            listed("tests", "command", "near", true),
            listed("lint", "command", "near", true),
        ],
        ..Queues::default()
    };
    let refused = named(&queues, SpaceSelector::Number(3.into())).unwrap_err();
    assert!(
        refused.to_string().contains("space s3 has several entries"),
        "{refused}"
    );
}

/// A start that waits in the hub's pool for the space `space`, number 5.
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
    let selectors: Vec<String> = (Waiting::in_queues(queues).iter())
        .map(Waiting::selector)
        .collect();
    assert_eq!(selectors, ["launch", "pooled"]);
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
    let target = Target::from(Waiting::Pooled(pooled("pooled")));
    assert!(matches!(target, Target::Pooled(space) if space.id == "pooled"));
    let target = Target::from(Waiting::Entry(Box::new(listed(
        "launch", "launch", "near", true,
    ))));
    assert!(matches!(target, Target::Entry(selected) if selected.id == "launch"));
}
