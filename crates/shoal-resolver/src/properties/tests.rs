use serde_json::json;
use shoal_protocol::status_lines::Line;

use super::*;

fn line(json: serde_json::Value) -> Held {
    Held::Line(serde_json::from_value::<Line>(json).unwrap())
}

#[test]
fn a_machine_line_holds_its_memory_only_where_the_machine_reported_it() {
    let reported = line(json!({
        "kind": "machine", "name": "desk", "online": true, "agents": 2, "memory_free": 1024,
    }));
    assert_eq!(
        reported.value(Property::MemoryFree),
        Some(Value::Bytes(1024))
    );
    assert_eq!(
        reported.value(Property::State),
        Some(Value::Text("online".into()))
    );
    assert_eq!(reported.value(Property::Agents), Some(Value::Number(2)));
    let silent = line(json!({"kind": "machine", "name": "desk", "online": false, "agents": 0}));
    assert_eq!(silent.value(Property::MemoryFree), None);
}

#[test]
fn a_pr_line_holds_its_title_checks_and_conflicts() {
    let pr = line(json!({
        "kind": "pr", "title": "Fix login",
        "state": {"state": "open", "checks": {"state": "failed", "names": ["lint"]}, "conflicts": true},
    }));
    assert_eq!(
        pr.value(Property::Title),
        Some(Value::Text("Fix login".into()))
    );
    assert_eq!(
        pr.value(Property::Checks),
        Some(Value::Text("failed".into()))
    );
    assert_eq!(pr.value(Property::Conflicted), Some(Value::Bool(true)));
    assert_eq!(pr.value(Property::Decision), None);
}

#[test]
fn a_repository_holds_its_name_alone() {
    let repository = Held::Repository {
        name: "shoal".into(),
    };
    assert_eq!(
        repository.value(Property::Name),
        Some(Value::Text("shoal".into()))
    );
    assert_eq!(repository.value(Property::State), None);
}
