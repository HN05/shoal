use serde_json::json;
use shoal_protocol::{hub::repository_listing::RepositoryElsewhere, model::Repository};

use super::*;

fn local(shared: bool) -> Repository {
    serde_json::from_value(json!({
        "id": "web-here", "path": "/web", "source": "https://forge.test/team/web",
        "last_used": 0, "name": "web", "workspaces_dir": "/shoal/web",
        "shared_url": shared.then_some("https://forge.test/team/web"),
    }))
    .unwrap()
}

fn other(machine: &str, shared: bool) -> RepositoryElsewhere {
    serde_json::from_value(json!({
        "machine": machine, "machine_id": machine, "id": format!("{machine}-web"),
        "name": "web", "origin": "forge.test/team/web",
        "url": "https://forge.test/team/web", "shared": shared,
    }))
    .unwrap()
}

fn shown(entry: Entry) -> String {
    row(&entry, "fedora", Palette::stdout(true))
}

#[test]
fn a_repository_several_machines_register_names_them_this_machine_first() {
    let entry = Entry {
        here: Some(local(true)),
        elsewhere: vec![other("desk", true), other("laptop", false)],
    };
    assert_eq!(
        shown(entry),
        "web  https://forge.test/team/web  on fedora, desk, laptop  shared"
    );
}

#[test]
fn a_repository_only_this_machine_registers_names_no_machine() {
    let entry = Entry {
        here: Some(local(false)),
        elsewhere: Vec::new(),
    };
    assert_eq!(shown(entry), "web  https://forge.test/team/web");
}

#[test]
fn a_repository_only_other_machines_register_names_those_machines() {
    let entry = Entry {
        here: None,
        elsewhere: vec![other("desk", false), other("laptop", true)],
    };
    assert_eq!(
        shown(entry),
        "web  https://forge.test/team/web  on desk, laptop  shared"
    );
}
