use std::path::Path;

use serde_json::json;
use shoal_protocol::{
    hub::repository_listing::RepositoryElsewhere, model::Repository, test_support,
};

use super::*;

fn local(shared: bool) -> Repository {
    serde_json::from_value(json!({
        "id": "web-here", "number": 4, "path": "/web", "source": "https://forge.test/team/web",
        "last_used": 0, "name": "web", "workspaces_dir": "/shoal/web",
        "shared_url": shared.then_some("https://forge.test/team/web"),
    }))
    .unwrap()
}

fn other(machine: &str, shared: bool) -> RepositoryElsewhere {
    serde_json::from_value(json!({
        "machine": machine, "machine_id": machine, "id": format!("{machine}-web"),
        "number": 7, "name": "web", "origin": "forge.test/team/web",
        "url": "https://forge.test/team/web", "shared": shared,
    }))
    .unwrap()
}

fn shown(entry: Entry) -> String {
    rows(&[entry], "fedora", Palette::stdout(true)).remove(0)
}

fn here(repository: Repository) -> Entry {
    Entry {
        here: Some(repository),
        elsewhere: Vec::new(),
    }
}

#[test]
fn each_repository_here_leads_with_its_number() {
    let mut web = test_support::repository("web", Path::new("/src/web"));
    web.number = 12.into();
    let mut app = test_support::repository("app", Path::new("/src/app"));
    app.number = 3.into();
    app.shared_url = Some("https://example.test/app.git".into());

    let rows = rows(&[here(web), here(app)], "fedora", Palette::stdout(true));

    assert_eq!(rows, ["r12  web  /src/web", "r3   app  /src/app  shared"]);
}

#[test]
fn a_repository_several_machines_register_names_them_this_machine_first() {
    let entry = Entry {
        here: Some(local(true)),
        elsewhere: vec![other("desk", true), other("laptop", false)],
    };
    assert_eq!(
        shown(entry),
        "r4  web  https://forge.test/team/web  on fedora, desk, laptop  shared"
    );
}

#[test]
fn a_repository_only_this_machine_registers_names_no_machine() {
    assert_eq!(
        shown(here(local(false))),
        "r4  web  https://forge.test/team/web"
    );
}

#[test]
fn a_repository_only_other_machines_register_names_those_machines_and_its_hub_number() {
    let entry = Entry {
        here: None,
        elsewhere: vec![other("desk", false), other("laptop", true)],
    };
    assert_eq!(
        shown(entry),
        "r7  web  https://forge.test/team/web  on desk, laptop  shared"
    );
}
