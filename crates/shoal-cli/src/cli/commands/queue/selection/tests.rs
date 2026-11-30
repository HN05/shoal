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

#[test]
fn a_space_selector_names_the_restore_of_its_space_on_any_machine() {
    let queues = Queues {
        entries: vec![
            listed("launch", "launch", "away", false),
            listed("restore", "restore", "away", false),
            listed("near", "restore", "near", true),
        ],
        ..Queues::default()
    };
    // `away` runs on fedora, which numbers it in the hub as 7.
    let spaces = [("near".into(), 3.into()), ("away".into(), 7.into())];
    let named = |selector: SpaceSelector| {
        restore_named(&queues, &spaces, &selector).map(|listed| listed.entry.id.to_string())
    };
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
        Some("near")
    );
    assert_eq!(named(SpaceSelector::Number(9.into())), None);
    let away = queues.find("restore").unwrap();
    assert_eq!(
        Selected::of(away).machine.as_ref().map(MemberId::as_str),
        Some("fedora")
    );
}
