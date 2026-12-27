use std::{fs, path::PathBuf};

use serde_json::Value;

use super::{
    directory::{join, listed, machine, workspace},
    routing::{Tree, tree_across_machines},
    support::{
        fixture::{Base, home},
        git, git_with_identity, printed, shoal_binary,
    },
};

fn laptop_work(laptop: Base) -> (Base, Base, String, PathBuf) {
    let hub = machine(true, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let there = workspace(&laptop, "on-laptop");
    listed(&hub, &there, &laptop_id);
    let path = commit_in(&laptop, &there);
    (hub, laptop, there, path)
}

fn commit_in(machine: &Base, id: &str) -> PathBuf {
    let path: PathBuf = machine.space(id)["path"].as_str().unwrap().into();
    fs::write(path.join("notes"), "from the laptop\n").unwrap();
    git(&path, &["add", "notes"]);
    git_with_identity(&path, &["commit", "-q", "-m", "notes"]);
    path
}

#[test]
fn the_user_s_terminal_merges_and_unmerges_a_workspace_on_another_machine() {
    let (hub, laptop, there, path) = laptop_work(machine(false, "app"));
    let main = || git(&laptop.repo, &["rev-parse", "main"]);
    let (before, head) = (main(), git(&path, &["rev-parse", "HEAD"]));
    let merged = hub.ok(&["merge", "-s", &there]);
    assert_eq!(merged["updated"], true, "{merged}");
    assert_eq!(main(), head);
    assert_ne!(git(&hub.repo, &["rev-parse", "main"]), head);
    let unmerged = hub.ok(&["unmerge", "-s", &there]);
    assert_eq!(unmerged["commit"], before.trim(), "{unmerged}");
    assert_eq!(main(), before);
}

fn upstream(machine: &Base) -> PathBuf {
    let origin = machine.root.path().join("origin.git");
    let repo = &machine.repo;
    git(
        repo,
        &["clone", "-q", "--bare", ".", origin.to_str().unwrap()],
    );
    git(repo, &["remote", "add", "origin", origin.to_str().unwrap()]);
    git(repo, &["fetch", "-q", "origin"]);
    git(
        repo,
        &["branch", "-q", "--set-upstream-to=origin/main", "main"],
    );
    origin
}

#[test]
fn a_merge_on_another_machine_pushes_and_asks_as_that_machine_s_config_says() {
    let config = "[merge]\npush = true\nconfirm = false\n";
    let laptop = Base::start(home(), config, "app", &[]);
    let origin = upstream(&laptop);
    let (hub, _laptop, there, path) = laptop_work(laptop);
    let merged = hub.ok(&["merge", "-s", &there]);
    assert_eq!(merged["pushed_to"], "origin", "{merged}");
    assert_eq!(
        git(&origin, &["rev-parse", "main"]),
        git(&path, &["rev-parse", "HEAD"])
    );
}

#[test]
fn a_coordinator_merges_its_child_on_another_machine_once_approved() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    let path = commit_in(&laptop, &child);
    let head = git(&path, &["rev-parse", "HEAD"]);
    let merge = || {
        let mut command = hub.command();
        command.args(["run", "--workspace", &coordinator, "--", shoal_binary()]);
        hub.output(command.args(["--json", "merge", "-s", &child]))
    };
    let pending = merge();
    assert_eq!(pending.status.code(), Some(2), "{}", printed(&pending));
    let pending: Value = serde_json::from_slice(&pending.stdout).unwrap();
    assert_eq!(pending["request"]["target"], "merge", "{pending}");
    assert_eq!(pending["request"]["specification"]["head"], head.trim());
    let number = pending["request"]["selector"].as_str().unwrap();
    hub.ok(&["approvals", "--approve", number]);
    let merged = merge();
    assert!(merged.status.success(), "{}", printed(&merged));
    // The move cloned the child's repository on the laptop, whose refs its
    // worktree shares.
    assert_eq!(git(&path, &["rev-parse", "main"]), head);
}

#[test]
fn an_absorb_names_a_child_on_another_machine_and_changes_nothing() {
    let Tree {
        hub,
        laptop: _laptop,
        coordinator,
        ..
    } = tree_across_machines();
    let taker = workspace(&hub, "taker");
    let before = hub.space(&coordinator);

    let refused = hub.run(&["absorb", &coordinator, "--into", &taker, "--force"]);

    let printed = printed(&refused).to_string();
    assert!(!refused.status.success(), "{printed}");
    assert!(printed.contains("on other machines"), "{printed}");
    assert!(printed.contains(": child;"), "{printed}");
    let after = hub.space(&coordinator);
    assert_eq!(after["accesses"], before["accesses"]);
    assert_eq!(after["state"], before["state"]);
    let accesses = &hub.space(&taker)["accesses"];
    assert_eq!(accesses.as_array().map(Vec::len), Some(1), "{accesses}");
}
