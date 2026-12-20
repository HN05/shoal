use rustix::process::{Pid, Signal};

use serde_json::{Value, json};

use super::directory::{give_origin, hub_machine, join, listed};
use super::pool::pooled;
use super::support::{
    fixture::{Base, home},
    install_test_script, printed,
    wait::wait_for,
    zmx::terminal_zmx,
};

const AGENT: &str = "machine.max_heavy_agents = 4\n\
    [agents.profiles.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

const LAPTOP: &str = "machine.availability = 'intermittent'\n";

pub(super) fn hosting(machine: Base) -> Base {
    let root = machine.root.path();
    install_test_script(root.join("bin/zmx"), terminal_zmx());
    crate::support::zmx::prepare_ownership_lock(root);
    machine
}

fn own(machine: &Base, id: &str) -> Option<Value> {
    let listed = machine.ok(&["list"]);
    (listed.as_array().unwrap().iter())
        .find(|space| space["id"] == id && space["machine"].is_null())
        .cloned()
}

pub(super) fn runs_agent(machine: &Base, id: &str) -> bool {
    let space = machine.space(id);
    let chat = space["workdir"]["kind"] != "worktree";
    let usage = machine.section_here(id, "usage").unwrap_or_default();
    let executions = usage["executions"].as_array();
    (chat && super::support::runs(&space))
        || executions.is_some_and(|runs| runs.iter().any(|run| run["agent"] == "pi"))
}

pub(super) fn running(machine: &Base, args: &[&str], name: &str) -> String {
    let started = machine.run(&[args, &["--agent", "pi", "--name", name, "--json"]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    // A heavy start in a network waits in the hub's pool until a machine
    // claims it.
    let id = wait_for("its space on the machine", || {
        let listed = machine.ok(&["list"]);
        let here = (listed.as_array()?.iter())
            .find(|space| space["name"] == name && space["machine"].is_null())?;
        here["id"].as_str().map(str::to_owned)
    });
    wait_for("its agent running", || {
        runs_agent(machine, &id).then_some(())
    });
    id
}

pub(super) fn machines() -> (Base, Base) {
    joined(&format!(
        "{AGENT}resume_command = ['sh', '-c', 'exec sleep 600']\n"
    ))
}

fn machines_with(laptop: &str) -> (Base, Base) {
    joined(&format!("{laptop}{AGENT}"))
}

fn joined(laptop: &str) -> (Base, Base) {
    // The hub checks the disk threshold for packages even with warnings off.
    let hub = format!(
        "machine.overload.warning.disk_free_gib = 1\n{AGENT}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n"
    );
    let hub = hosting(Base::start(home(), &hub, "app", &[]));
    let laptop = hosting(Base::start(home(), laptop, "app", &[]));
    give_origin(&laptop);
    join(&laptop, &hub, "laptop");
    (hub, laptop)
}

fn wait_for_starts(hub: &Base, laptop: &Base, spaces: &[&str]) {
    for id in spaces {
        wait_for("the laptop to record the agent's child process", || {
            let usage = laptop.section_here(id, "usage")?;
            let mut runs = usage["executions"].as_array()?.iter();
            runs.any(|run| run["agent"] == "pi" && run["child"].is_object())
                .then_some(())
        });
    }
    wait_for("the hub to remove the granted starts from its pool", || {
        (pooled(hub) == 0).then_some(())
    });
    wait_for_hub_to_list_running(hub, spaces);
}

/// The hub takes over a space its directory last listed as queued, and the
/// laptop's reports trail its own records.
fn wait_for_hub_to_list_running(hub: &Base, spaces: &[&str]) {
    for id in spaces {
        wait_for("the hub to list the agent running on the laptop", || {
            let listed = hub.ok(&["list"]);
            let space = (listed.as_array()?.iter())
                .find(|space| space["id"] == *id && !space["machine"].is_null())?;
            (space["space_state"]["agent"]["state"] == "running").then_some(())
        });
    }
}

fn assert_only_on_laptop(hub: &Base, laptop: &Base, id: &str, name: &str) {
    let on_laptop = own(laptop, id).is_some();
    let on_hub = own(hub, id).is_some();
    assert!(
        on_laptop && !on_hub,
        "ownership of {name} ({id}) on laptop={on_laptop}, on hub={on_hub}"
    );
}

fn shut_down(machine: &mut Base) {
    rustix::process::kill_process(Pid::from_child(&machine.daemon.child), Signal::TERM).unwrap();
    machine.daemon.child.wait().unwrap();
}

fn wait_for_laptop_offline(hub: &Base) {
    wait_for("the hub to see the laptop offline", || {
        let network = hub.ok(&["network", "ls"]);
        let members = network["members"].as_array().unwrap();
        let laptop = members.iter().find(|member| member["name"] == "laptop")?;
        (laptop["connected"] == false).then_some(())
    });
}

fn alert(machine: &Base, id: &str) {
    let to = json!({"space": {"space": id}});
    let sent =
        machine.request(json!({"send_alert": {"wake": true, "to": to, "message": "Continue"}}));
    assert_ne!(sent["type"], "error", "{sent}");
}

#[test]
fn a_machine_away_past_its_wait_has_a_space_with_something_to_do_continue_elsewhere() {
    let laptop = format!("{LAPTOP}machine.takeover_after_minutes = 0\n");
    let (hub, mut laptop) = machines_with(&laptop);
    let repo = laptop.repo.to_str().unwrap().to_owned();
    let work = running(&laptop, &["start", &repo, "--branch", "work"], "work");
    let idle = running(&laptop, &["start", &repo, "--branch", "idle"], "idle");

    wait_for_starts(&hub, &laptop, &[&work, &idle]);
    shut_down(&mut laptop);
    wait_for_laptop_offline(&hub);
    alert(&hub, &work);

    wait_for("the space's agent running on the hub", || {
        (own(&hub, &work).is_some() && runs_agent(&hub, &work)).then_some(())
    });
    laptop.restart();
    wait_for("the laptop's copy retired", || {
        own(&laptop, &work).is_none().then_some(())
    });
    assert_only_on_laptop(&hub, &laptop, &idle, "idle");
}

#[test]
fn a_machine_back_within_its_wait_keeps_every_space() {
    let (hub, mut laptop) = machines_with(LAPTOP);
    let repo = laptop.repo.to_str().unwrap().to_owned();
    let work = running(&laptop, &["start", &repo, "--branch", "work"], "work");

    wait_for_starts(&hub, &laptop, &[&work]);
    shut_down(&mut laptop);
    wait_for_laptop_offline(&hub);
    alert(&hub, &work);
    laptop.restart();

    wait_for("the held alert delivered", || {
        let alerts = laptop.ok(&["alert", "list", "--space", &work]);
        let mut alerts = alerts.as_array().unwrap().iter();
        alerts
            .any(|alert| alert["message"] == "Continue")
            .then_some(())
    });
    assert_only_on_laptop(&hub, &laptop, &work, "work");
}

#[test]
fn batch_restore_checks_an_offline_space_against_the_local_repository() {
    let (hub, mut laptop) = machines_with(LAPTOP);
    let repo = laptop.repo.to_str().unwrap();
    let work = running(&laptop, &["start", repo, "--branch", "work"], "work");
    wait_for_starts(&hub, &laptop, &[&work]);
    let origin = super::support::git(&laptop.repo, &["remote", "get-url", "origin"]);
    hub.ok(&["repo", "add", origin.trim(), "--name", "shared"]);
    let parent = hub.ok(&["create", "shared", "--branch", "parent"]);
    let local = hub.ok(&["create", "shared", "--branch", "local"]);
    let parent = parent["id"].as_str().unwrap();
    let local = local["id"].as_str().unwrap();
    hub.ok(&["rm", "--wait", local, "--yes"]);
    shut_down(&mut laptop);
    wait_for_laptop_offline(&hub);

    let restored = hub.ok(&["restore", local, &work, "--parent", parent, "--no-resume"]);
    let reopened = restored["reopened"].as_array().unwrap();
    assert_eq!(reopened.len(), 2, "{restored}");
    for opened in reopened {
        assert_eq!(opened["space"]["parent"]["id"], parent, "{opened}");
    }
}

fn keeps_package(hub: &Base, id: &str) -> bool {
    let package = format!("state/hub/packages/{id}.shoal");
    hub.root.path().join(package).exists()
}

#[test]
fn the_hub_takes_over_a_space_whose_first_package_went_as_soon_as_it_started() {
    let laptop = format!("{LAPTOP}machine.takeover_after_minutes = 0\n");
    let (hub, mut laptop) = machines_with(&laptop);
    let repo = laptop.repo.to_str().unwrap().to_owned();
    let chat = running(&laptop, &["start", &repo, "--mode", "chat"], "plan");

    wait_for("the hub to keep the chat's package", || {
        keeps_package(&hub, &chat).then_some(())
    });
    shut_down(&mut laptop);
    wait_for_laptop_offline(&hub);
    alert(&hub, &chat);

    wait_for("the hub to take the chat over", || {
        own(&hub, &chat).is_some().then_some(())
    });
}

fn keeps_removed(machine: &Base, id: &str) -> bool {
    let removed = machine.ok(&["restore"])["removed"].clone();
    (removed.as_array().unwrap().iter()).any(|record| record["workspace_id"] == id)
}

/// A chat that the hub took over while the laptop was offline, and whose
/// copy the laptop then retired, keeping its removal record.
fn chat_taken_over() -> (Base, Base, String) {
    let laptop = format!("{LAPTOP}machine.takeover_after_minutes = 0\n");
    let (hub, mut laptop) = machines_with(&laptop);
    let repo = laptop.repo.to_str().unwrap().to_owned();
    let chat = running(&laptop, &["start", &repo, "--mode", "chat"], "plan");
    shut_down(&mut laptop);
    wait_for_laptop_offline(&hub);
    alert(&hub, &chat);
    wait_for("the hub to take the chat over", || {
        own(&hub, &chat).is_some().then_some(())
    });
    laptop.restart();
    wait_for("the laptop's copy retired", || {
        (own(&laptop, &chat).is_none() && keeps_removed(&laptop, &chat)).then_some(())
    });
    listed(&laptop, &chat, &hub_machine(&hub));
    (hub, laptop, chat)
}

fn moves_back_to_the_laptop(destination: &[&str]) {
    let (hub, laptop, chat) = chat_taken_over();

    let moved = laptop.ok(&[&["move", &chat, "--yes"], destination].concat());

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(own(&laptop, &chat).is_some(), "{moved}");
    assert!(own(&hub, &chat).is_none(), "{moved}");
    let again = laptop.run(&[&["move", &chat, "--yes", "--json"], destination].concat());
    let refusal = printed(&again).to_string();
    assert!(!again.status.success(), "{refusal}");
    assert!(refusal.contains("name another machine"), "{refusal}");
}

#[test]
fn a_bare_machine_moves_a_chat_taken_over_back_past_the_laptop_s_removal_record() {
    moves_back_to_the_laptop(&["--machine"]);
}

#[test]
fn a_move_names_the_laptop_to_take_back_a_chat_the_hub_took_over() {
    moves_back_to_the_laptop(&["--machine", "laptop"]);
}

#[test]
fn a_move_to_a_file_on_the_laptop_takes_the_chat_the_hub_took_over() {
    let (hub, laptop, chat) = chat_taken_over();
    let file = laptop.root.path().join("plan.shoal");

    let moved = laptop.ok(&["move", &chat, "--yes", "-o", file.to_str().unwrap()]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(own(&hub, &chat).is_none(), "{moved}");
    assert!(file.exists(), "{moved}");
}

#[test]
fn a_move_to_standard_output_on_the_laptop_takes_the_chat_the_hub_took_over() {
    let (hub, laptop, chat) = chat_taken_over();

    let moved = laptop.output(laptop.command().args(["move", &chat, "--yes", "-o", "-"]));

    assert!(moved.status.success(), "{}", printed(&moved));
    assert!(!moved.stdout.is_empty(), "{}", printed(&moved));
    assert!(own(&hub, &chat).is_none(), "{}", printed(&moved));
}
