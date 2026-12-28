use shoal_protocol::model::PooledEntry;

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

fn pooled(space: &str, number: u32) -> PooledEntry {
    serde_json::from_value(serde_json::json!({"id": space, "number": number, "name": space}))
        .unwrap()
}

fn queues(entries: Vec<MachineEntry>) -> Queues {
    Queues {
        entries,
        ..Queues::default()
    }
}

fn entry_of(queues: &Queues, space: &str) -> Result<Option<String>> {
    let entry = space_entry(queues, &space.into(), 3.into())?;
    Ok(entry.map(|listed| listed.entry.id.to_string()))
}

#[test]
fn a_space_names_its_agent_entry_before_its_commands_on_any_machine() {
    let queues = queues(vec![
        listed("tests", "command", "away", false),
        listed("restore", "restore", "away", false),
        listed("lint", "command", "near", true),
        listed("launch", "launch", "near", true),
    ]);
    assert_eq!(
        entry_of(&queues, "away").unwrap().as_deref(),
        Some("restore")
    );
    assert_eq!(
        entry_of(&queues, "near").unwrap().as_deref(),
        Some("launch")
    );
}

#[test]
fn a_space_names_its_only_entry_without_an_agent_entry() {
    let queues = queues(vec![listed("tests", "command", "near", true)]);
    assert_eq!(entry_of(&queues, "near").unwrap().as_deref(), Some("tests"));
}

#[test]
fn a_space_with_several_entries_without_an_agent_entry_is_ambiguous() {
    let queues = queues(vec![
        listed("tests", "command", "away", false),
        listed("lint", "command", "away", false),
    ]);
    let refused = entry_of(&queues, "away").unwrap_err().to_string();
    assert!(
        refused.contains("space s3 has several entries"),
        "{refused}"
    );
}

#[test]
fn a_space_without_entries_names_none() {
    let queues = queues(vec![listed("launch", "launch", "near", true)]);
    assert_eq!(entry_of(&queues, "away").unwrap(), None);
}

#[test]
fn a_selector_names_a_pooled_start_by_its_space_else_an_entry_by_its_id() {
    let pooled_id = "0b5c3d64-8f53-4ad9-9a3c-2f3e7c1f8a01";
    let queues = Queues {
        pooled: vec![pooled(pooled_id, 5)],
        ..queues(vec![listed("tests", "command", "away", false)])
    };
    let target = |selector| listed_target(&queues, selector).unwrap();
    assert!(matches!(target("s5"), Some(QueueTarget::Pooled(space)) if space.id == pooled_id));
    assert!(matches!(target(pooled_id), Some(QueueTarget::Pooled(_))));
    let Some(QueueTarget::Entry(entry)) = target("tests") else {
        panic!("the entry is not named by its ID");
    };
    assert_eq!(
        entry.elsewhere().map(|machine| machine.name.as_str()),
        Some("fedora")
    );
    assert_eq!(target("gone"), None);
}

#[test]
fn a_duplicate_entry_id_is_ambiguous_even_with_a_local_match() {
    let queues = queues(vec![
        listed("same", "command", "near", true),
        listed("same", "command", "away", false),
    ]);
    let error = listed_target(&queues, "same").unwrap_err();
    assert!(error.to_string().contains("ambiguous"), "{error}");
}
