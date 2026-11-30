use serde_json::json;

use super::*;

/// The hub's view from the machine `here`, numbered 1, beside `desk`,
/// numbered 2.
fn view() -> HubView {
    let member = |id: &str, number: u32| {
        json!({
            "id": id, "number": number, "kind": "machine", "name": id, "joined_at": 0,
            "last_seen": null, "connected": true, "hub": false,
        })
    };
    let machines = [member("here", 1), member("desk", 2)];
    serde_json::from_value(json!({"machine": "here", "machines": machines, "spaces": []}))
        .expect("a hub view")
}

/// The machine a launch naming `named` names once kept here where it names
/// this one, and whether it then needs this machine.
fn kept(named: &str) -> (Option<String>, bool) {
    let mut launch = Launch {
        machine: Some(named.to_owned()),
        ..Launch::default()
    };
    keep_here(&mut launch, &view());
    (launch.machine, launch.needs_this_machine)
}

#[test]
fn a_start_naming_this_machine_stays_here() {
    assert_eq!(kept("here"), (None, true));
    assert_eq!(kept("1"), (None, true));
}

#[test]
fn a_start_naming_another_or_no_known_machine_keeps_the_name() {
    assert_eq!(kept("desk"), (Some("desk".to_owned()), false));
    assert_eq!(kept("nowhere"), (Some("nowhere".to_owned()), false));
}
