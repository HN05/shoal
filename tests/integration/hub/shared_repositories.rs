use std::{fs, path::Path};

use serde_json::Value;

use super::{
    directory::{give_origin, join, machine},
    support::{fixture::Base, wait::wait_for},
};

fn registration(machine: &Base, origin: &str, shared: bool) -> Value {
    wait_for(&format!("{origin} registered, shared: {shared}"), || {
        let repositories = machine.ok(&["repo", "ls"]);
        (repositories.as_array().unwrap().iter())
            .find(|repository| {
                repository["source"] == origin && repository["shared_url"].is_string() == shared
            })
            .cloned()
    })
}

#[test]
fn a_shared_repository_is_cloned_on_every_machine_and_unsharing_it_leaves_their_clones() {
    let hub = machine(true, "app");
    let desk = machine(false, "app");
    join(&desk, &hub, "desk");
    let origin = give_origin(&desk);
    let repo = desk.repo.to_str().unwrap();
    let shared = desk.ok(&["repo", "share", repo]);
    assert_eq!(shared["shared_url"], origin.as_str());
    let cloned = registration(&hub, &origin, true);
    assert_eq!(cloned["shared_url"], origin.as_str());
    let path = cloned["path"].as_str().unwrap();
    assert!(Path::new(path).join(".git").exists(), "{cloned}");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    let laptops = registration(&laptop, &origin, true);
    desk.ok(&["repo", "unshare", repo]);
    for (machine, registered) in [(&hub, &cloned), (&laptop, &laptops)] {
        let kept = registration(machine, &origin, false);
        assert_eq!(kept["id"], registered["id"]);
    }
}

fn wait_for_clone_agreement(hub: &Base, origin: &str) {
    wait_for(&format!("the hub to finish sharing {origin}"), || {
        let copies =
            shoal_store::test_support::kept_records(&hub.database(), "shared_items").unwrap();
        copies
            .iter()
            .any(|(_, row)| row["kind"] == "repository" && row["value"]["url"] == origin)
            .then_some(())
    });
}

fn local_config_reads(machine: &Base, path: &str, text: &str) {
    wait_for(
        &format!("the local config of {path} to read {text:?}"),
        || (machine.ok(&["repo", "config", path])["toml"] == text).then_some(()),
    );
}

const MAKE: &str = "[setup]\ncommand = \"make\"\n";

#[test]
fn an_edit_of_a_shared_repository_s_local_config_reaches_every_machine() {
    let hub = machine(true, "app");
    let desk = machine(false, "app");
    join(&desk, &hub, "desk");
    let origin = give_origin(&desk);
    let repo = desk.repo.to_str().unwrap();
    let desks = desk.ok(&["repo", "config", repo])["path"].clone();
    let desks = desks.as_str().unwrap();
    fs::create_dir_all(Path::new(desks).parent().unwrap()).unwrap();
    fs::write(desks, MAKE).unwrap();
    desk.ok(&["repo", "share", repo]);
    let cloned = registration(&hub, &origin, true);
    let cloned = cloned["path"].as_str().unwrap();
    wait_for_clone_agreement(&hub, &origin);
    local_config_reads(&hub, cloned, MAKE);
    hub.ok(&[
        "config",
        "set",
        "--repo",
        cloned,
        "setup.command",
        "make all",
    ]);
    let edited = hub.ok(&["repo", "config", cloned])["toml"].clone();
    let edited = edited.as_str().unwrap();
    local_config_reads(&desk, repo, edited);
    desk.ok(&["repo", "unshare", repo]);
    registration(&hub, &origin, false);
    fs::write(desks, MAKE).unwrap();
    desk.ok(&["repo", "share", repo]);
    local_config_reads(&desk, repo, edited);
    let backup = fs::read_to_string(format!("{desks}.backup")).unwrap();
    assert_eq!(backup, MAKE);
}
