//! Repositories across the hub: each machine lists the other machines'
//! registrations after its own, one entry per origin, and removes one on
//! the machine that registers it.
use serde_json::Value;

use super::{
    directory::{give_origin, join, machine, workspace},
    support::{fixture::Base, git, shoal_binary, wait::wait_for},
};

/// The other machines' registrations among the entries `listed`.
pub(super) fn registrations_elsewhere(listed: &Value) -> Vec<Value> {
    (listed.as_array().unwrap().iter())
        .flat_map(|entry| entry["elsewhere"].as_array().cloned().unwrap_or_default())
        .collect()
}

/// The registration `machine` lists for the machine `on`, once it does.
fn listed_on(machine: &Base, on: &str) -> Value {
    wait_for(&format!("a repository of {on} listed"), || {
        let listed = machine.ok(&["repo", "ls"]);
        (registrations_elsewhere(&listed).into_iter())
            .find(|repository| repository["machine"] == on)
    })
}

#[test]
fn a_machine_lists_the_other_machines_repositories_after_its_own() {
    let hub = machine(true, "app");
    let desk = machine(false, "web");
    join(&desk, &hub, "desk");
    let desks = desk.ok(&["repo", "ls"])[0].clone();
    listed_on(&hub, "desk");
    let listed = hub.ok(&["repo", "ls"]);
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(listed[0]["elsewhere"].is_null(), "{listed:?}");
    assert!(listed[1]["id"].is_null(), "{listed:?}");
    assert_eq!(listed[1]["elsewhere"][0]["id"], desks["id"]);
    assert_eq!(listed[1]["elsewhere"][0]["name"], "web");
}

#[test]
fn a_repository_two_machines_register_is_listed_once_with_both() {
    let hub = machine(true, "app");
    let desk = machine(false, "web");
    let origin = give_origin(&hub);
    git(&desk.repo, &["remote", "add", "origin", &origin]);
    let hubs = hub.ok(&["repo", "ls"])[0].clone();
    let desks = desk.ok(&["repo", "ls"])[0].clone();
    join(&desk, &hub, "desk");
    listed_on(&hub, "desk");
    let listed = hub.ok(&["repo", "ls"]);
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["id"], hubs["id"]);
    assert_eq!(listed[0]["elsewhere"][0]["id"], desks["id"]);
}

#[test]
fn a_repository_registered_only_on_another_machine_is_removed_there() {
    let hub = machine(true, "app");
    let desk = machine(false, "web");
    join(&desk, &hub, "desk");
    let desks = desk.ok(&["repo", "ls"])[0].clone();
    listed_on(&hub, "desk");
    let removed = hub.ok(&["repo", "rm", "web", "--yes"]);
    assert_eq!(removed[0]["machine"], "desk");
    assert_eq!(removed[0]["repository_id"], desks["id"]);
    // Desk still lists the hub's repository, which is not its own.
    let left = desk.ok(&["repo", "ls"]);
    let left = left.as_array().unwrap();
    assert!(left.iter().all(|listed| listed["id"].is_null()), "{left:?}");
    assert!(!desk.repo.exists());
    // The hub's own repository stays.
    assert!(hub.repo.exists());
}

#[test]
fn a_space_lists_no_other_machine_s_repository_of_another_origin() {
    let hub = machine(true, "app");
    let desk = machine(false, "web");
    join(&desk, &hub, "desk");
    listed_on(&hub, "desk");
    let mine = workspace(&hub, "mine");
    let mut command = hub.command();
    command.args(["run", "--workspace", &mine, "--", shoal_binary()]);
    let listed = hub.ok_from(&mut command, &["repo", "ls"]);
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert!(listed[0]["elsewhere"].is_null(), "{listed:?}");
}
