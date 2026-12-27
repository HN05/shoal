use serde_json::json;
use shoal_protocol::sections::SpaceLeases;

use super::*;

fn plain() -> Palette {
    Palette::stdout(true)
}

fn leases(value: serde_json::Value) -> Leases {
    serde_json::from_value(value).unwrap()
}

fn port(name: &str, port: u16) -> serde_json::Value {
    json!({"workspace_id": "w1", "name": name, "port": port, "env_var": "WEB_PORT",
        "reason": null})
}

fn space() -> Option<Selector> {
    Some(Selector::parse("s12").unwrap())
}

#[test]
fn each_line_starts_with_the_path_of_its_lease() {
    let held = leases(json!({
        "ports": [port("web", 3001), port("admin", 3002)],
        "requests": [{"kind": "secrets", "name": "deploy", "request": "s12/ap4",
            "status": "pending", "reason": "Release"}],
    }));
    assert_eq!(
        lines(&held, space(), plain()),
        [
            "s12/ports/web       3001  WEB_PORT",
            "s12/ports/admin     3002  WEB_PORT",
            "s12/secrets/deploy  request s12/ap4 pending  (Release)",
        ]
    );
}

#[test]
fn a_project_lists_its_services_below_its_path() {
    let held = leases(json!({"containers": {
        "workspace_id": "w1", "project": "shoal-w1", "runtime": "docker",
        "compose": "compose.yaml", "state": "running", "acquirer": {"kind": "user"},
        "reason": null, "error": null,
        "services": [{"service": "db", "state": "running", "ports": [
            {"target": 5432, "published": 40001, "protocol": "tcp"}]}],
    }}));
    let lines = lines(&held, space(), plain());
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("s12/containers  running  compose.yaml with "));
    assert_eq!(lines[1], "  db  running  40001 -> 5432/tcp");
}

#[test]
fn a_machine_starts_each_line_with_the_space_that_holds_the_lease() {
    let held = |number: u16| SpaceLeases {
        space: Selector::parse(&format!("s{number}")).unwrap(),
        id: format!("w{number}").into(),
        name: serde_json::from_value(json!("Work")).unwrap(),
        leases: leases(json!({"ports": [port("web", 3000 + number)]})),
    };
    let machine = MachineLeases {
        spaces: vec![held(1), held(12)],
        ..MachineLeases::default()
    };
    assert_eq!(
        machine_lines(&machine, plain()),
        [
            "s1/ports/web   3001  WEB_PORT",
            "s12/ports/web  3012  WEB_PORT"
        ]
    );
}
