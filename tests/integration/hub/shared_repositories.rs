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

fn common_repository_selector(
    hub: &Base,
    desk: &Base,
    hub_repo: &Value,
    desk_repo: &Value,
) -> String {
    wait_for("both registrations to hold the origin's hub number", || {
        let on_hub = hub.ok(&["repo", "ls"]);
        let local = on_hub
            .as_array()?
            .iter()
            .find(|row| row["id"] == hub_repo["id"])?;
        let elsewhere = local["elsewhere"].as_array()?;
        elsewhere.iter().find(|row| row["id"] == desk_repo["id"])?;
        let on_desk = desk.ok(&["repo", "ls"]);
        let source = on_desk
            .as_array()?
            .iter()
            .find(|row| row["id"] == desk_repo["id"])?;
        (source["number"] == local["number"]).then(|| format!("r{}", local["number"]))
    })
}

#[test]
fn labels_follow_an_unshared_origin_without_registering_it_elsewhere() {
    let hub = machine(true, "tools");
    let desk = machine(false, "app");
    let laptop = machine(false, "other");
    let origin = give_origin(&desk);
    let desk_repo = desk.ok(&["repo", "ls"])[0].clone();
    let hub_repo = hub.ok(&["repo", "add", &origin]);
    join(&desk, &hub, "desk");
    join(&laptop, &hub, "laptop");
    let target = common_repository_selector(&hub, &desk, &hub_repo, &desk_repo);
    let labels = format!("{target}/labels");
    let checkout = hub_repo["path"].as_str().unwrap();
    hub.ok(&["config", "set", "--repo", checkout, "labels", "['mobile']"]);
    desk.ok(&[
        "set",
        &target,
        "--add-label",
        "ios",
        "--add-label",
        "mobile",
        "--add-label",
        "ios",
    ]);
    let shared = shared_file(&hub, checkout);
    wait_for("the hub to write the shared labels", || {
        fs::read_to_string(&shared)
            .ok()
            .filter(|text| text.contains("ios"))
    });
    let report = hub.ok(&["view", &labels]);
    let sources = &report["entities"][0]["labels"];
    assert!(sources["ios"].is_array(), "{report}");
    assert_eq!(
        sources["mobile"].as_array().map(Vec::len),
        Some(2),
        "{report}"
    );
    desk.ok(&[
        "set",
        &target,
        "--remove-label",
        "ios",
        "--remove-label",
        "mobile",
    ]);
    wait_for("the local label alone to remain", || {
        let report = hub.ok(&["view", &labels]);
        let sources = &report["entities"][0]["labels"];
        (sources["ios"].is_null() && sources["mobile"].as_array()?.len() == 1).then_some(())
    });
    let third = laptop.ok(&["repo", "ls"]);
    let paths: Vec<_> = third
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .collect();
    assert_eq!(paths, [laptop.repo.to_str().unwrap()], "{third}");
    for path in [desk.repo.as_path(), Path::new(checkout)] {
        assert!(!path.join(".shoal.toml").exists(), "{}", path.display());
        assert!(!path.join(".shoal").exists(), "{}", path.display());
    }
}
