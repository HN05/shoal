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

#[test]
fn a_space_without_a_task_has_no_task_facts() {
    let path = std::path::Path::new("/checkout");
    let chat = shoal_protocol::test_support::chat("chat", Some("repo"), "chat", path);
    assert_eq!(task_here(&chat, &[], &[]), None);
    let view: HubView = serde_json::from_value(json!({
        "machine": "laptop",
        "machines": [],
        "spaces": [listed("desk-work", 4, "desk")],
    }))
    .unwrap();
    assert_eq!(task_elsewhere(&view.directory.spaces[0]), None);
}

#[test]
fn a_space_elsewhere_keeps_its_reported_priority_else_the_default() {
    let mut urgent = listed("urgent", 4, "desk");
    urgent["priority"] = json!(90);
    let view: HubView = serde_json::from_value(json!({
        "machine": "laptop",
        "machines": [],
        "spaces": [urgent, listed("unset", 5, "desk")],
    }))
    .unwrap();
    let priorities: Vec<u8> = listed_facts(&view)
        .iter()
        .map(|space| space.priority.into())
        .collect();
    assert_eq!(
        priorities,
        [90, u8::from(shoal_protocol::priority::Priority::default())]
    );
}
