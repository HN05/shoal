use serde_json::json;

use super::*;

fn alert(id: i64, message: &str, machine: Option<&str>) -> Alert {
    let machine = machine.map(|name| json!({"id": name, "name": name}));
    serde_json::from_value(json!({
        "id": id, "seq": 1, "created_at": 0, "kind": "message", "sender": "user",
        "message": message, "read": true, "machine": machine,
    }))
    .unwrap()
}

#[test]
fn alerts_that_share_a_number_are_picked_apart() {
    let alerts = [
        alert(1, "on the desk", Some("desk")),
        alert(1, "on the laptop", Some("laptop")),
    ];
    let entries = entries(&alerts);
    let picked: Vec<&str> = (entries.iter())
        .map(|(key, _)| {
            let place: usize = key.parse().unwrap();
            alerts[place].message.as_str()
        })
        .collect();
    assert_eq!(picked, ["on the laptop", "on the desk"]);
}
