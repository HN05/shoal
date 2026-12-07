use serde_json::json;

use super::*;

fn space(machine: Option<&str>) -> TargetSpace {
    TargetSpace {
        id: "w1".into(),
        name: "fix".into(),
        machine: machine.map(str::to_owned),
    }
}

#[test]
fn an_agent_names_its_space() {
    let agent = space(None).agent("claude".parse().unwrap());
    assert_eq!(
        serde_json::to_value(agent).unwrap(),
        json!({"space": "fix", "agent": "claude"})
    );
    assert_eq!(space(None).described(), "fix");
}

#[test]
fn an_agent_on_another_machine_names_the_machine() {
    let agent = space(Some("fedora")).agent("claude".parse().unwrap());
    assert_eq!(
        serde_json::to_value(agent).unwrap(),
        json!({"space": "fix", "agent": "claude", "machine": "fedora"})
    );
    assert_eq!(space(Some("fedora")).described(), "fix on fedora");
}
