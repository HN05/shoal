use serde_json::json;

use super::*;

fn listed(id: &str, number: u32, machine: &str) -> serde_json::Value {
    json!({
        "machine": machine,
        "id": id,
        "number": number,
        "name": id,
        "status": "queued",
        "reported_at": 0,
    })
}

#[test]
fn the_directory_lists_the_starts_waiting_in_the_hubs_pool_as_spaces() {
    let view: HubView = serde_json::from_value(json!({
        "machine": "laptop",
        "machines": [],
        "spaces": [listed("desk-work", 4, "desk")],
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
