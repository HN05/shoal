use std::{fs, path::Path};

use serde_json::Value;
use shoal_protocol::hub::directory::Keeps;

use super::support::{
    fixture::{Base, home},
    git, git_with_identity,
    home::Home,
    install_test_script, shoal_binary,
    wait::wait_for,
};

pub(super) fn machine(hub: bool, repository: &str) -> Base {
    start(home(), hub, repository)
}

fn start(root: Home, hub: bool, repository: &str) -> Base {
    let config = match hub {
        true => "[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n",
        false => "",
    };
    Base::start(root, config, repository, &[])
}

pub(super) fn join(machine: &Base, hub: &Base, name: &str) -> String {
    let connect = format!(
        "{} --state-dir {} daemon connect",
        shoal_binary(),
        hub.root.path().join("state").display()
    );
    let membership = machine.ok(&["network", "join", "--connect", &connect, "--name", name]);
    wait_for("the link to the hub", || {
        hub_connected(machine)?.then_some(())
    });
    // Until the answer to its first report brings the hub's spares, a new
    // space takes the smallest number free on the machine, which the hub
    // may renumber after the hub lists it.
    wait_for("the hub's spare numbers", || {
        numbers_from_hub(machine).then_some(())
    });
    origins_recorded(machine);
    origins_recorded(hub);
    membership["member"].as_str().unwrap().to_owned()
}

/// Wait until `machine` records the origin of each of its checkouts that
/// has an origin remote, as it reads them again once a link opens.
pub(super) fn origins_recorded(machine: &Base) {
    wait_for("the checkouts' origins", || {
        let listed = machine.ok(&["repo", "ls"]);
        let unread = (listed.as_array().unwrap().iter()).any(|repository| {
            let checkout = repository["path"].as_str();
            checkout.is_some_and(has_origin) && repository["origin"].is_null()
        });
        (!unread).then_some(())
    });
}

fn has_origin(checkout: &str) -> bool {
    let read = std::process::Command::new("git")
        .args(["-C", checkout, "remote", "get-url", "origin"])
        .output()
        .unwrap();
    read.status.success()
}

/// Whether `machine`'s link to the hub is up, or none while its daemon
/// does not answer `status` in time.
pub(super) fn hub_connected(machine: &Base) -> Option<bool> {
    let status = super::answered_status(&machine.run(&["--json", "status"]))?;
    Some(status["daemon"]["hub"]["connected"] == true)
}

fn numbers_from_hub(machine: &Base) -> bool {
    let numbering = shoal_store::test_support::kept_keys(&machine.database(), "hub_numbering");
    !numbering.unwrap().is_empty()
}

pub(super) fn hub_machine(hub: &Base) -> String {
    let members = hub.ok(&["network", "ls"])["members"].clone();
    let own = (members.as_array().unwrap().iter()).find(|member| member["hub"] == true);
    own.unwrap()["id"].as_str().unwrap().to_owned()
}

/// A mode whose stub agent takes no heavy slot, for a machine that runs no
/// heavy agent.
pub(super) const LIGHT_STUB_MODE: &str = "\n[modes.stub]\nworktree = true\nweight = \"light\"\n";

/// A workspace on `machine` whose stub agent starts in the mode
/// [`LIGHT_STUB_MODE`] adds to the machine's config.
pub(super) fn light_workspace(machine: &Base, name: &str) -> String {
    let repo = machine.repo.to_str().unwrap();
    machine.started(&[repo, "--branch", name, "--mode", "stub"]);
    machine.id(name)
}

pub(super) fn workspace(machine: &Base, name: &str) -> String {
    let repo = machine.repo.to_str().unwrap();
    machine.started(&[repo, "--branch", name]);
    machine.id(name)
}

pub(super) fn listed(machine: &Base, id: &str, of: &str) -> Value {
    wait_for("the other machine's space", || {
        let listed = machine.ok(&["list"]);
        (listed.as_array().unwrap().iter())
            .find(|space| space["id"] == id && space["machine"] == of)
            .cloned()
    })
}

pub(super) fn wait_for_keeper(hub: &Base, space: &str, keeps: Keeps) {
    let here = hub_machine(hub);
    wait_for("the hub to record what the other machine kept", || {
        let kept =
            shoal_store::test_support::kept_records(&hub.database(), "hub_kept_removed").unwrap();
        kept.iter()
            .any(|(_, row)| {
                row["space_id"] == space
                    && row["keeps"] == keeps.as_str()
                    && row["member_id"] != here
            })
            .then_some(())
    });
}

fn copied(machine: &Base) -> Home {
    let copy = home();
    fs::create_dir_all(copy.path().join("state")).unwrap();
    let copied = copy.path().join("state/state.db");
    machine.copy_store(&copied);
    let copied = shoal_store::test_support::open_database(Path::new(&copied)).unwrap();
    shoal_store::test_support::remove_kept(&copied, "hub_membership", "membership").unwrap();
    copy
}

pub(super) fn give_origin(machine: &Base) -> String {
    let root = machine.root.path();
    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    let origin = format!(
        "file://{}",
        fs::canonicalize(root.join("origin.git")).unwrap().display()
    );
    git(&machine.repo, &["remote", "add", "origin", &origin]);
    git(&machine.repo, &["push", "-q", "-u", "origin", "HEAD:main"]);
    git(&machine.repo, &["remote", "set-head", "origin", "main"]);
    // A sync records the origin even when its fetch fails.
    machine.run(&["repo", "sync", machine.repo.to_str().unwrap()]);
    origins_recorded(machine);
    origin
}

pub(super) fn registered_with_origin(machine: &Base, name: &str) -> String {
    let root = machine.root.path();
    git(root, &["init", "-q", "-b", "main", name]);
    let repo = root.join(name);
    git_with_identity(&repo, &["commit", "-q", "--allow-empty", "-m", "Start"]);
    let bare = format!("{name}.git");
    git(root, &["init", "-q", "--bare", "-b", "main", &bare]);
    let origin = format!(
        "file://{}",
        fs::canonicalize(root.join(&bare)).unwrap().display()
    );
    git(&repo, &["remote", "add", "origin", &origin]);
    git(&repo, &["push", "-q", "-u", "origin", "HEAD:main"]);
    machine.ok(&["repo", "add", repo.to_str().unwrap()]);
    origin
}

pub(super) fn reach(machine: &Base, other: &Base) {
    let root = machine.root.path();
    let origin = give_origin(machine);
    let there = other.root.path();
    git(there, &["clone", "-q", &origin, "clone"]);
    other.ok(&["repo", "add", there.join("clone").to_str().unwrap()]);
    let there = there.display();
    install_test_script(
        root.join("bin/ssh"),
        format!(
            "#!/bin/sh\n\
             while [ \"$1\" = -o ]; do shift 2; done\n\
             [ \"$1\" = -- ] && shift\n\
             shift\n\
             cd '{there}' || exit 255\n\
             export HOME='{there}' SHOAL_STATE_DIR='{there}/state' ZMX_DIR='{there}/zmx'\n\
             exec sh -c \"$*\"\n"
        ),
    );
}

#[test]
fn joined_machines_list_each_others_spaces_and_keep_an_offline_ones() {
    let hub = machine(true, "app");
    let mut laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let hub_id = hub_machine(&hub);
    let here = workspace(&hub, "on-hub");
    let there = workspace(&laptop, "on-laptop");
    let elsewhere = listed(&hub, &there, &laptop_id);
    assert_eq!(elsewhere["name"], "on-laptop");
    assert_eq!(elsewhere["repository"]["name"], "app");
    listed(&laptop, &here, &hub_id);
    let own = laptop.ok(&["list"]);
    let own = (own.as_array().unwrap().iter()).find(|space| space["id"] == there);
    assert!(own.is_some_and(|space| space["machine"].is_null() && space["path"].is_string()));
    let line = |machine: &Base| machine.ok(&["status", &there])["lines"][0].clone();
    let status = line(&hub);
    assert_eq!(
        status["selector"],
        format!("s{}", elsewhere["number"]),
        "{status}"
    );
    assert!(status["line"]["machine"].is_string(), "{status}");
    laptop.daemon.kill();
    let row = wait_for("the offline machine's row", || {
        let output = hub.run(&["list"]);
        let rows = String::from_utf8_lossy(&output.stdout).into_owned();
        rows.lines()
            .find(|row| row.contains("on-laptop") && row.contains("laptop, seen"))
            .map(str::to_owned)
    });
    assert!(row.contains("on-laptop"), "{row}");
    let reported = line(&hub);
    assert_eq!(reported["selector"], status["selector"], "{reported}");
    assert_eq!(
        reported["line"]["machine"], status["line"]["machine"],
        "{reported}"
    );
}

#[test]
fn a_second_machine_with_a_spaces_id_is_a_conflict_the_hub_lists_once() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let work = workspace(&laptop, "work");
    listed(&hub, &work, &laptop_id);
    let desk = start(copied(&laptop), false, "desk-app");
    join(&desk, &hub, "desk");
    let alert = wait_for("the conflict alert", || {
        let alerts = hub.ok(&["alert", "list", "--unread"]);
        (alerts.as_array().unwrap().iter())
            .find(|alert| alert["kind"] == "space_conflict")
            .cloned()
    });
    let message = alert["message"].as_str().unwrap();
    assert!(
        message.contains("desk") && message.contains(&work),
        "{message}"
    );
    assert!(message.contains(&format!("shoal rm {work}")), "{message}");
    let listed = hub.ok(&["list"]);
    let copies: Vec<&Value> = (listed.as_array().unwrap().iter())
        .filter(|space| space["id"] == work)
        .collect();
    assert_eq!(copies.len(), 1, "{listed}");
    assert_eq!(copies[0]["machine"], laptop_id.as_str());
}

#[test]
fn a_restore_of_a_space_another_machine_runs_is_refused() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let work = workspace(&laptop, "work");
    laptop.ok(&["rm", "--wait", &work, "--yes"]);
    let desk = start(copied(&laptop), false, "desk-app");
    join(&desk, &hub, "desk");
    laptop.ok(&["restore", &work]);
    listed(&hub, &work, &laptop_id);
    let refused = desk.run(&["restore", &work]);
    assert!(!refused.status.success());
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("runs on machine laptop"), "{error}");
}

#[test]
fn a_move_between_joined_machines_hands_the_space_over_with_its_number() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let desk = machine(false, "desk-app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let desk_id = join(&desk, &hub, "desk");
    reach(&laptop, &desk);
    let work = workspace(&laptop, "work");
    let number = listed(&hub, &work, &laptop_id)["number"].clone();
    let moved = laptop.ok(&["move", "--ssh", "desk", &work, "--shoal", shoal_binary()]);
    assert_eq!(moved["failed"], serde_json::json!([]), "{moved}");
    assert_eq!(listed(&hub, &work, &desk_id)["number"], number);
    let alerts = hub.ok(&["alert", "list", "--unread"]);
    let conflict =
        (alerts.as_array().unwrap().iter()).find(|alert| alert["kind"] == "space_conflict");
    assert!(conflict.is_none(), "{alerts}");
}

#[test]
fn a_move_from_another_machine_runs_on_the_machine_of_the_space() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let desk = machine(false, "desk-app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let desk_id = join(&desk, &hub, "desk");
    reach(&laptop, &desk);
    let work = workspace(&laptop, "work");
    listed(&hub, &work, &laptop_id);

    let moved = hub.ok(&["move", "--ssh", "desk", &work, "--shoal", shoal_binary()]);
    assert_eq!(moved["failed"], serde_json::json!([]), "{moved}");
    listed(&hub, &work, &desk_id);
}
