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

fn shared_file(machine: &Base, repo: &str) -> std::path::PathBuf {
    let config = machine.ok(&["repo", "config", repo]);
    Path::new(config["path"].as_str().unwrap()).with_file_name("shared.toml")
}

#[test]
fn shared_edits_leave_each_machine_its_local_settings() {
    let hub = machine(true, "app");
    let desk = machine(false, "app");
    join(&desk, &hub, "desk");
    let origin = give_origin(&desk);
    let repo = desk.repo.to_str().unwrap();
    desk.ok(&["repo", "share", repo]);
    let cloned = registration(&hub, &origin, true);
    let cloned = cloned["path"].as_str().unwrap();
    wait_for_clone_agreement(&hub, &origin);
    let shared = shared_file(&hub, cloned);
    hub.ok(&["config", "set", "--repo", cloned, "runner.enabled", "true"]);
    desk.ok(&[
        "config",
        "set",
        "--repo",
        repo,
        "--shared",
        "runner.enabled",
        "false",
    ]);
    wait_for("shared runner setting", || {
        fs::read_to_string(&shared)
            .ok()
            .filter(|text| text.contains("false"))
    });
    let runner = |machine: &Base, repo: &str| {
        let report = machine.ok(&["config", "show", "--repo", repo]);
        report
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["key"] == "runner.enabled")
            .unwrap()
            .clone()
    };
    let local = runner(&hub, cloned);
    assert_eq!(local["value"], true, "{local}");
    assert_eq!(local["layer"], "local_config", "{local}");
    let shared_setting = runner(&desk, repo);
    assert_eq!(shared_setting["value"], false, "{shared_setting}");
    assert_eq!(
        shared_setting["layer"], "shared_repository",
        "{shared_setting}"
    );
    hub.ok(&["config", "unset", "--repo", cloned, "runner.enabled"]);
    assert_eq!(runner(&hub, cloned), shared_setting);
    desk.ok(&[
        "config",
        "unset",
        "--repo",
        repo,
        "--shared",
        "runner.enabled",
    ]);
    wait_for("shared runner setting removed", || {
        fs::read_to_string(&shared)
            .ok()
            .filter(|text| !text.contains("enabled"))
    });
    assert_eq!(runner(&hub, cloned)["layer"], "built_in_default");
}
