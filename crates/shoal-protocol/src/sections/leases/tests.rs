use serde_json::json;

use super::*;
use crate::approvals::SecretSpecification;
use crate::config::repo::Lifetime;
use crate::item_numbers::ItemNumber;
use crate::resources::{LockMode, Scope};
use crate::time::UnixTime;

const SECRET_SOURCE: &str = "op://vault/deploy/token";

fn permit(pool: &str, name: &str) -> ResourceLease {
    ResourceLease {
        repository: None,
        mode: LockMode::Permit,
        id: format!("{pool}-{name}"),
        workspace_id: "w1".into(),
        scope: Scope::Global,
        pool: pool.into(),
        name: name.into(),
        resource: "alpha".into(),
        reason: None,
        created_at: UnixTime::from_seconds(0),
        acquirer: crate::acquirers::Acquirer::User,
    }
}

fn port(name: &str, port: u16) -> PortReservation {
    PortReservation {
        workspace_id: "w1".into(),
        name: name.into(),
        port,
        env_var: format!("{}_PORT", name.to_uppercase()),
        reason: None,
    }
}

fn simulator(name: &str) -> Simulator {
    serde_json::from_value(json!({
        "id": "sim", "udid": null, "device": "iPhone", "runtime": "iOS", "workspace_id": "w1",
        "last_workspace_id": null, "lease_name": name, "reason": null, "state": "leased",
        "last_used": 0, "error": null, "acquirer": {"kind": "user"},
    }))
    .unwrap()
}

fn held() -> Leases {
    Leases {
        ports: vec![port("web", 3001), port("api", 3002)],
        simulators: vec![simulator("web")],
        resources: vec![
            permit("devices", "tests"),
            permit("devices", "default"),
            permit("licences", "tests"),
        ],
        ..Leases::default()
    }
}

fn request(target: Target, name: &str) -> ApprovalRequest {
    let secret = SecretSpecification {
        value: serde_json::from_value(json!(SECRET_SOURCE)).unwrap(),
        tools: vec!["fj".into()],
    };
    ApprovalRequest {
        number: ItemNumber::default(),
        key: String::new(),
        space_id: "w1".into(),
        space: None,
        space_removed: false,
        repository_id: None,
        target,
        name: name.into(),
        specification: Specification::Secret(secret),
        lifetime: Lifetime::Workspace,
        reason: "Release checks".into(),
        status: DecisionStatus::Pending,
        created_at: UnixTime::from_seconds(0),
        decided_at: None,
        active: true,
        order: 0,
        passage: Default::default(),
        routed: false,
        decider: None,
        decidable: false,
        url: None,
        warnings: Vec::new(),
        operation: None,
        gate: None,
    }
}

fn paths(leases: &Leases) -> Vec<String> {
    leases.each().map(Lease::path).collect()
}

#[test]
fn a_kind_keeps_its_own_leases_where_another_kind_shares_a_name() {
    let ports = held().of_kind(LeaseKind::Ports);
    assert_eq!(paths(&ports), ["ports/web", "ports/api"]);
    assert_eq!(ports.only, Some(LeaseKind::Ports));
    assert_eq!(paths(&held().of_kind(LeaseKind::Sims)), ["sims/web"]);
}

#[test]
fn a_pool_names_each_lease_in_it_and_a_lease_name_only_its_own() {
    let resources = || held().of_kind(LeaseKind::Resources);
    assert_eq!(
        paths(&resources().named("devices")),
        ["resources/devices/tests", "resources/devices/default"]
    );
    assert_eq!(
        paths(&resources().named("licences/tests")),
        ["resources/licences/tests"]
    );
    // A lease name shared by two pools never stands for a pool.
    assert_eq!(resources().named("tests").each().count(), 0);
    assert_eq!(resources().named("devic").each().count(), 0);
}

#[test]
fn every_path_parses_back_to_the_lease_it_came_from() {
    let leases = held();
    for lease in leases.each() {
        let text = format!("s12/{}", lease.path());
        let parsed = shoal_selectors::Path::parse_all(&text).unwrap();
        let [path] = parsed.as_slice() else {
            panic!("{text}: {parsed:?}");
        };
        assert_eq!(path.to_string(), text);
    }
}

#[test]
fn requests_for_held_leases_and_released_grants_are_left_out() {
    let resource = |pool: &str| Target::Resource {
        scope: Scope::Global,
        pool: pool.into(),
    };
    let released = ApprovalRequest {
        active: false,
        ..request(Target::Port("old".into()), "old")
    };
    let asked = [
        request(Target::Port("web".into()), "web"),
        request(Target::Port("admin".into()), "admin"),
        request(resource("devices"), "tests"),
        request(resource("devices"), "more"),
        request(Target::Merge, "branch"),
        released,
    ];
    let leases = held().with_requests(&asked);
    let requested: Vec<_> = (leases.requests.iter())
        .map(|asked| (asked.kind, asked.name.as_str()))
        .collect();
    assert_eq!(
        requested,
        [
            (LeaseKind::Ports, "admin"),
            (LeaseKind::Resources, "devices/more")
        ]
    );
    assert_eq!((leases.held(), leases.pending()), (6, 2));
}

#[test]
fn a_secret_shows_its_name_and_never_its_source() {
    let asked = request(Target::Secret("deploy".into()), "deploy");
    let recorded = serde_json::to_string(&asked).unwrap();
    assert!(recorded.contains(SECRET_SOURCE), "{recorded}");
    let leases = Leases::default().with_requests([&asked]);
    assert_eq!(paths(&leases), ["secrets/deploy"]);
    let shown = serde_json::to_string(&leases).unwrap();
    assert!(!shown.contains(SECRET_SOURCE), "{shown}");
}

#[test]
fn a_lease_gives_the_values_its_kind_records() {
    let leases = held();
    let web = leases.ports.first().map(Lease::Port).unwrap();
    assert_eq!(web.value(LeaseField::Number), Some(Value::Number(3001)));
    assert_eq!(
        web.value(LeaseField::Env),
        Some(Value::Text("WEB_PORT".into()))
    );
    assert_eq!(web.value(LeaseField::Reason), None);
    let asked = request(Target::Port("admin".into()), "admin");
    let asked = LeaseRequest::of(&asked).unwrap();
    assert_eq!(Lease::Request(&asked).value(LeaseField::Number), None);
}

#[test]
fn a_machine_names_a_lease_in_each_space_that_holds_it() {
    let space = |number: u32, leases| SpaceLeases {
        space: Selector::parse(&format!("s{number}")).unwrap(),
        id: format!("w{number}").into(),
        name: serde_json::from_value(json!(format!("Space {number}"))).unwrap(),
        leases,
    };
    let ports = |ports| Leases {
        ports,
        ..Leases::default()
    };
    let machine = || MachineLeases {
        only: Some(LeaseKind::Ports),
        spaces: vec![
            space(1, ports(vec![port("web", 3001)])),
            space(2, ports(vec![port("web", 3002), port("api", 3003)])),
            space(3, ports(vec![port("api", 3004)])),
        ],
        unleased_simulators: Vec::new(),
    };
    let web = machine().named("web");
    let held: Vec<_> = (web.spaces.iter())
        .map(|held| (held.space.to_string(), paths(&held.leases)))
        .collect();
    let path = || vec!["ports/web".to_owned()];
    assert_eq!(held, [("s1".to_owned(), path()), ("s2".to_owned(), path())]);
    assert!(machine().named("db").spaces.is_empty());
    assert_eq!(machine().names(), ["api", "web"]);
}
