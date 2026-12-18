use serde_json::json;

use super::*;

fn listed(id: &str, number: u32, machine: &str) -> serde_json::Value {
    json!({
        "machine": machine,
        "id": id,
        "number": number,
        "name": id,
        "status": "queued",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
    })
}

fn hidden(id: &str, number: u32, machine: &str) -> serde_json::Value {
    let mut space = listed(id, number, machine);
    space["hidden"] = json!(true);
    space
}

#[test]
fn the_directory_lists_pooled_starts_as_spaces_and_leaves_hidden_ones_out() {
    let view: HubView = serde_json::from_value(json!({
        "machine": "laptop",
        "machines": [],
        "spaces": [listed("desk-work", 4, "desk"), hidden("seed-build", 6, "desk")],
        "pooled": [listed("pooled-start", 9, "hub")],
    }))
    .unwrap();
    let numbers: Vec<u32> = listed_facts(&view)
        .iter()
        .map(|space| space.number.get())
        .collect();
    assert_eq!(numbers, [4, 9]);
}

fn listed_facts(view: &HubView) -> Vec<SpaceFacts> {
    super::listed(view)
}

fn seed_build() -> Space {
    let path = std::path::Path::new("/checkout");
    let mut space = shoal_protocol::test_support::chat("seed", Some("repo"), "chat", path);
    space.instead.task = Some(shoal_protocol::model::SpaceTask::SeedBuild);
    space
}

#[test]
fn a_task_shows_its_queued_entry_until_its_build_runs() {
    let queued: QueueEntry = serde_json::from_value(json!({
        "id": "entry", "kind": "seed_build", "repository_id": "repo", "name": "seed",
        "agent": "", "state": "queued", "created_at": 0, "space_id": "seed",
    }))
    .unwrap();
    let running: RunningBuild = serde_json::from_value(json!({
        "kind": "seed_build", "repository_id": "repo", "space_id": "seed", "name": "seed",
        "reservation": {"holds": 0, "reserves": 0},
    }))
    .unwrap();
    let status = |running: &[RunningBuild]| {
        let facts = task_here(&seed_build(), std::slice::from_ref(&queued), running);
        facts.map(|facts| facts.status)
    };
    assert_eq!(status(&[]), Some(ListStatus::Queued));
    assert_eq!(status(&[running]), Some(ListStatus::ProcessRunning));
}

#[test]
fn a_space_without_a_task_has_no_task_facts() {
    let mut space = seed_build();
    space.instead.task = None;
    assert_eq!(task_here(&space, &[], &[]), None);
    let view: HubView = serde_json::from_value(json!({
        "machine": "laptop",
        "machines": [],
        "spaces": [listed("desk-work", 4, "desk")],
    }))
    .unwrap();
    assert_eq!(task_elsewhere(&view.directory.spaces[0]), None);
}
