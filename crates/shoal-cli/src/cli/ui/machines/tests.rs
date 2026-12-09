use serde_json::json;

use super::*;

/// A member `id` named `name` of `kind`, connected or last seen at `seen`.
fn member(id: &str, name: &str, kind: &str, seen: Option<i64>) -> serde_json::Value {
    let number: u32 = id.parse().unwrap_or(0) + 10;
    json!({
        "id": id, "number": number, "kind": kind, "name": name, "joined_at": 0,
        "last_seen": seen, "connected": seen.is_none(), "hub": false,
    })
}

/// The hub's view from the machine `here`, with `machines`.
fn view(machines: Vec<serde_json::Value>) -> HubView {
    serde_json::from_value(json!({"machine": "here", "machines": machines, "spaces": []})).unwrap()
}

#[test]
fn the_other_machines_online_are_picked_by_name_and_the_offline_ones_listed() {
    let view = view(vec![
        member("here", "laptop", "machine", None),
        member("3", "server", "machine", None),
        member("2", "desk", "machine", None),
        member("4", "phone", "device", None),
        member("5", "old", "machine", Some(0)),
    ]);
    let (online, offline) = other_machines(&view);
    let names = |machines: &[&Member]| -> Vec<String> {
        machines
            .iter()
            .map(|machine| machine.name.clone())
            .collect()
    };
    assert_eq!(names(&online), ["desk", "server"]);
    assert!(can_pick_machine(&view));
    assert_eq!(names(&offline), ["old"]);
    let header = offline_header(&offline, UnixTime::from_seconds(0)).unwrap();
    assert!(header.contains("old (seen"), "{header}");
    assert_eq!(offline_header(&[], UnixTime::from_seconds(0)), None);
}

#[test]
fn a_machine_is_shown_by_its_number_and_picked_by_its_id() {
    let view = view(vec![
        member("1", "desk", "machine", None),
        member("2", "desk", "machine", None),
    ]);
    let (online, _) = other_machines(&view);
    assert_eq!(
        entries(&online),
        [
            ("1".into(), "m11 desk".into()),
            ("2".into(), "m12 desk".into())
        ]
    );
}

#[test]
fn no_machine_is_offered_while_every_other_one_is_offline() {
    let view = view(vec![
        member("here", "laptop", "machine", None),
        member("5", "old", "machine", Some(0)),
    ]);
    assert!(!can_pick_machine(&view));
}
