use std::fs;

use serde_json::Value;

use super::{
    directory::{give_origin, hub_machine, join, workspace},
    routing::{ready_at, scope_of},
    support::{
        fixture::{Base, home},
        git, git_with_identity, install_test_script, printed,
        wait::wait_for,
        zmx,
    },
};

const AGENT: &str = "[agents.profiles.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

const NIGHTLY: &str = "[triggers.nightly]\non = 'webhook'\nagent = 'pi'\nbranch = 'nightly'\n";

struct Machines {
    hub: Base,
    origin: String,
    server: Base,
    server_id: String,
    coordinator: String,
}

/// A workspace on the hub, which runs no heavy agent, so its agent starts
/// in a light mode.
fn hub_workspace(hub: &Base, name: &str) -> String {
    let repo = hub.repo.to_str().unwrap().to_owned();
    hub.started(&[&repo, "--branch", name, "--mode", "stub"]);
    hub.id(name)
}

fn machines() -> Machines {
    machines_with(None)
}

fn machines_with(setup: Option<&str>) -> Machines {
    let hub = Base::start(
        home(),
        &format!(
            "machine.availability = \"always_on\"\nmachine.max_heavy_agents = 0\n{AGENT}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n[modes.stub]\nworktree = true\nweight = \"light\"\n"
        ),
        "app",
        &[],
    );
    let mut tracked = NIGHTLY.to_owned();
    if let Some(setup) = setup {
        install_test_script(hub.repo.join("setup.sh"), setup);
        tracked.insert_str(0, "setup.command = 'setup.sh'\n");
    }
    fs::write(hub.repo.join(".shoal.toml"), tracked).unwrap();
    git(&hub.repo, &["add", "."]);
    git_with_identity(&hub.repo, &["commit", "-q", "-m", "config"]);
    let origin = give_origin(&hub);
    let (server, server_id) = joined(&hub, &origin, ("server", 1));
    let coordinator = hub_workspace(&hub, "coordinator");
    ready_at(&server, &coordinator, &hub_machine(&hub));
    let machines = Machines {
        hub,
        origin,
        server,
        server_id,
        coordinator,
    };
    heavy_free(&machines, 1);
    machines
}

/// A machine named `name` that runs `max_heavy_agents`, with a clone of
/// `origin`, joined to `hub`, with its member ID.
fn joined(hub: &Base, origin: &str, (name, max_heavy_agents): (&str, u32)) -> (Base, String) {
    let machine = Base::start(
        home(),
        &format!(
            "machine.availability = \"always_on\"\nmachine.max_heavy_agents = {max_heavy_agents}\n{AGENT}"
        ),
        "notes",
        &[],
    );
    let there = machine.root.path();
    install_test_script(there.join("bin/zmx"), zmx::terminal_zmx());
    crate::support::zmx::prepare_ownership_lock(there);
    git(there, &["clone", "-q", origin, "clone"]);
    machine.ok(&["repo", "add", there.join("clone").to_str().unwrap()]);
    let id = join(&machine, hub, name);
    (machine, id)
}

fn heavy_free(machines: &Machines, free: u64) {
    reported_free(&machines.hub, &machines.server_id, free);
}

/// Wait until the hub reads that the machine `id` has `free` heavy slots
/// and the repository.
fn reported_free(hub: &Base, id: &str, free: u64) {
    wait_for("the machine's room", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let server = (members.as_array().unwrap().iter())
            .find(|member| member["id"] == id)
            .cloned()?;
        let capacity = &server["capacity"];
        let repositories = capacity["repositories"].as_array()?;
        let reported = !repositories.is_empty() && capacity["heavy_free"] == free;
        reported.then_some(())
    });
}

fn started(machines: &Machines, args: &[&str]) -> Vec<Value> {
    let repo = machines.hub.repo.to_str().unwrap();
    started_in_coordinator(machines, &[&[repo][..], args].concat())
}

/// What `shoal start` with `args` shows, run in the coordinator's scope.
fn started_in_coordinator(machines: &Machines, args: &[&str]) -> Vec<Value> {
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut command = machines.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    command
        .args(["start", "--agent", "pi", "--json"])
        .args(args);
    let started = machines.hub.output(&mut command);
    assert!(started.status.success(), "{}", printed(&started));
    let shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    shown.map(Result::unwrap).collect()
}

/// The space of a start that `shown` says waits in the hub's pool, which
/// skips the hub's own machine, since it runs no heavy agents.
fn pooled_start(shown: &[Value]) -> Value {
    let pooled = &shown[0];
    assert!(pooled["placement"]["machine"].is_null(), "{pooled}");
    let skipped = pooled["placement"]["skipped"].as_array().unwrap();
    assert!(
        (skipped.iter()).any(|skipped| skipped["why"] == "no_heavy_agents"),
        "{pooled}"
    );
    pooled["space"].clone()
}

fn listed_on(machines: &Machines, name: &str, machine: &str) -> Value {
    let own = hub_machine(&machines.hub) == machine;
    wait_for("the space on its machine", || {
        let listed = machines.hub.ok(&["list"]);
        (listed.as_array().unwrap().iter())
            .find(|space| {
                let on = match own {
                    true => space["machine"].is_null(),
                    false => space["machine"] == machine,
                };
                space["name"] == name && on
            })
            .cloned()
    })
}

fn listed_pooled(machines: &Machines, name: &str) -> Value {
    wait_for("the space in the pool", || {
        let listed = machines.hub.ok(&["list"]);
        (listed.as_array().unwrap().iter())
            .find(|space| space["name"] == name && space["pooled"] == true)
            .cloned()
    })
}

fn running_on_server(machines: &Machines, name: &str) -> String {
    wait_for("the agent running on the server", || {
        let listed = machines.server.ok(&["list"]);
        let space = (listed.as_array().unwrap().iter()).find(|space| space["name"] == name)?;
        let id = space["id"].as_str()?.to_owned();
        let usage = machines.server.section_here(&id, "usage")?;
        let runs = usage["executions"].as_array()?;
        runs.iter().any(|run| run["agent"] == "pi").then_some(id)
    })
}

fn full(machines: &Machines) -> String {
    started(machines, &["--branch", "held"]);
    let held = running_on_server(machines, "held");
    heavy_free(machines, 0);
    held
}

fn run_nightly(machines: &Machines) {
    let repo = machines.hub.repo.to_str().unwrap();
    machines
        .hub
        .ok(&["trigger", "run", "nightly", "--repo", repo]);
}

fn start_source(machines: &Machines, id: &str) -> Value {
    wait_for("the agent's start in the server's log", || {
        let log = machines.server.run(&["--json", "log", id]);
        assert!(log.status.success(), "{}", printed(&log));
        let text = String::from_utf8_lossy(&log.stdout);
        let mut entries = (text.lines()).map(|line| serde_json::from_str::<Value>(line).unwrap());
        let started = entries.find(|entry| entry["kind"] == "agent_started")?;
        Some(started["agent"]["source"].clone())
    })
}

/// Check that `source` names the trigger `nightly` and a firing of it.
fn assert_trigger_source(source: &serde_json::Value) {
    assert_eq!(source["kind"], "trigger", "{source}");
    assert_eq!(source["name"], "nightly", "{source}");
    assert!(source["firing"].is_string(), "{source}");
}

pub(super) fn pooled(hub: &Base) -> usize {
    let database = hub.database();
    shoal_store::test_support::kept_keys(&database, "hub_pool")
        .unwrap()
        .len()
}

#[test]
fn a_heavy_start_waits_in_the_pool_while_a_machine_has_room_which_claims_it() {
    let machines = machines();
    let shown = started(&machines, &["--branch", "child"]);
    let waiting = pooled_start(&shown);
    let claimed = listed_on(&machines, "child", &machines.server_id);
    assert_eq!(claimed["number"], waiting["number"], "{claimed}");
    running_on_server(&machines, "child");
    wait_for("the start out of the pool", || {
        (pooled(&machines.hub) == 0).then_some(())
    });
}

/// The spaces named `names` that the machine `machine` runs, as the hub
/// lists them.
fn on_machine(machines: &Machines, names: &[&str], machine: &str) -> usize {
    let listed = machines.hub.ok(&["list"]);
    (listed.as_array().unwrap().iter())
        .filter(|space| {
            names.iter().any(|name| space["name"] == *name) && space["machine"] == machine
        })
        .count()
}

#[test]
fn a_burst_while_a_machine_is_dark_waits_in_the_pool_for_it_to_return() {
    let machines = machines();
    let (mut desk, desk_id) = joined(&machines.hub, &machines.origin, ("desk", 2));
    reported_free(&machines.hub, &desk_id, 2);
    let names = ["one", "two", "three"];
    desk.restart_after(|| {
        wait_for("the desk dark", || {
            let members = machines.hub.ok(&["network", "ls"])["members"].clone();
            let desk = (members.as_array().unwrap().iter())
                .find(|member| member["id"] == desk_id.as_str())?;
            (desk["connected"] == false).then_some(())
        });
        for name in names {
            pooled_start(&started(&machines, &["--branch", name]));
        }
        wait_for("the server's claim of one", || {
            (on_machine(&machines, &names, &machines.server_id) == 1).then_some(())
        });
        // The hub lists the claimed space before its grant takes the start
        // out of the pool.
        wait_for("the rest still in the pool", || {
            (pooled(&machines.hub) == 2).then_some(())
        });
    });
    wait_for("the desk's claims of the rest", || {
        (on_machine(&machines, &names, &desk_id) == 2).then_some(())
    });
    wait_for("the starts out of the pool", || {
        (pooled(&machines.hub) == 0).then_some(())
    });
}

#[test]
fn a_start_waits_unplaced_until_a_machine_frees_a_slot_and_claims_it() {
    let machines = machines();
    let held = full(&machines);
    let shown = started(&machines, &["--branch", "child"]);
    pooled_start(&shown);
    let waiting = listed_pooled(&machines, "child");
    assert_eq!(pooled(&machines.hub), 1);
    machines.server.ok(&["stop", &held]);
    let claimed = listed_on(&machines, "child", &machines.server_id);
    assert_eq!(claimed["number"], waiting["number"], "{claimed}");
    running_on_server(&machines, "child");
    wait_for("the start out of the pool", || {
        (pooled(&machines.hub) == 0).then_some(())
    });
    let listed = machines.hub.ok(&["list"]);
    let children = (listed.as_array().unwrap().iter()).filter(|space| space["name"] == "child");
    assert_eq!(children.count(), 1, "{listed}");
}

#[test]
fn a_trigger_s_start_placed_on_another_machine_keeps_its_source_there() {
    let machines = machines();
    run_nightly(&machines);
    let started = running_on_server(&machines, "nightly");
    let source = start_source(&machines, &started);
    assert_trigger_source(&source);
}

#[test]
fn a_trigger_s_start_a_machine_claims_from_the_pool_keeps_its_source() {
    let machines = machines();
    let held = full(&machines);
    run_nightly(&machines);
    listed_pooled(&machines, "nightly");
    machines.server.ok(&["stop", &held]);
    let claimed = running_on_server(&machines, "nightly");
    let source = start_source(&machines, &claimed);
    assert_trigger_source(&source);
}

#[test]
fn an_unplaced_start_survives_a_hub_restart_and_queue_cancel_takes_it_out() {
    let mut machines = machines();
    full(&machines);
    let shown = started(&machines, &["--branch", "child"]);
    pooled_start(&shown);
    let waiting = listed_pooled(&machines, "child");
    machines.hub.restart();
    assert_eq!(pooled(&machines.hub), 1);
    let queue = machines.hub.ok(&["queue"]);
    let id = waiting["id"].as_str().unwrap();
    let listed = (queue["pooled"].as_array().unwrap().iter()).any(|space| space["id"] == id);
    assert!(listed, "{queue}");
    let number = waiting["number"].to_string();
    machines.hub.ok(&["queue", "cancel", &number]);
    wait_for("the cancelled start out of the pool", || {
        (pooled(&machines.hub) == 0).then_some(())
    });
}

#[test]
fn a_start_goes_on_on_the_callers_machine_while_its_hub_does_not_answer() {
    let Machines { hub, server, .. } = machines();
    drop(hub);
    let clone = server.root.path().join("clone");
    let mut command = server.command();
    command.args(["start", clone.to_str().unwrap(), "--agent", "pi"]);
    let started = server.output(command.args(["--branch", "alone", "--json"]));
    assert!(started.status.success(), "{}", printed(&started));
    let listed = server.ok(&["list"]);
    let alone = (listed.as_array().unwrap().iter()).find(|space| space["name"] == "alone");
    assert!(alone.is_some(), "{listed}");
}

#[test]
fn a_pooled_start_blocked_on_a_space_of_a_machine_without_heavy_agents_is_claimed_once_it_is_done()
{
    let machines = machines();
    let blocker = ["--branch", "child", "--add-blocker", &machines.coordinator];
    pooled_start(&started(&machines, &blocker));
    listed_pooled(&machines, "child");
    machines.hub.ok(&["done", &machines.coordinator]);
    let claimed = running_on_server(&machines, "child");
    let status = machines.server.space(&claimed);
    assert_eq!(status["state"], "ready", "{status}");
}

#[test]
fn a_pooled_start_blocked_on_spaces_of_two_machines_is_claimed_once_both_are_done() {
    let machines = machines();
    let far = workspace(&machines.server, "far");
    listed_on(&machines, "far", &machines.server_id);
    let blockers = [
        "--add-blocker",
        &machines.coordinator,
        "--add-blocker",
        &far,
    ];
    pooled_start(&started(
        &machines,
        &[&["--branch", "child"][..], &blockers].concat(),
    ));
    listed_pooled(&machines, "child");
    machines.hub.ok(&["done", &machines.coordinator]);
    listed_pooled(&machines, "child");
    machines.server.ok(&["done", &far]);
    let claimed = running_on_server(&machines, "child");
    let status = machines.server.space(&claimed);
    assert_eq!(status["state"], "ready", "{status}");
}

#[test]
fn a_pooled_start_waits_for_explicit_release_after_unfinished_removal() {
    let machines = machines();
    let sibling = hub_workspace(&machines.hub, "sibling");
    let blocker = ["--branch", "child", "--add-blocker", &sibling];
    pooled_start(&started(&machines, &blocker));
    let child = listed_pooled(&machines, "child");
    let id = child["id"].as_str().unwrap();
    machines.hub.ok(&["rm", &sibling, "--wait"]);
    let command = format!("shoal set s{} --remove-blocker {sibling}", child["number"]);
    wait_for("the hub to report the removed blocker", || {
        let progress = machines.hub.ok(&["progress", "--space", id]);
        let name = progress["blockers"][0]["name"].as_str()?;
        name.contains(&command).then_some(())
    });
    machines.hub.ok(&["set", id, "--remove-blocker", &sibling]);
    let claimed = running_on_server(&machines, "child");
    let status = machines.server.space(&claimed);
    assert_eq!(status["state"], "ready", "{status}");
}

#[test]
fn a_copy_of_a_pooled_workspace_waits_for_its_claim_then_goes_to_its_machine() {
    let machines = machines();
    let held = full(&machines);
    pooled_start(&started(&machines, &["--branch", "source"]));
    let source = listed_pooled(&machines, "source");
    let source = source["id"].as_str().unwrap();
    started_in_coordinator(&machines, &["--copy", source, "--name", "copy"]);
    listed_pooled(&machines, "copy");
    machines.server.ok(&["stop", &held]);
    let running = running_on_server(&machines, "source");
    machines.server.ok(&["stop", &running]);
    let copy = listed_on(&machines, "copy", &machines.server_id);
    assert_eq!(copy["worktree"]["branch"], "source-copy", "{copy}");
}

/// The space `name` of the server, by its ID, with its record there.
fn server_space(machines: &Machines, name: &str) -> (String, Value) {
    let id = wait_for("the space on the server", || {
        let listed = machines.server.ok(&["list"]);
        let space = (listed.as_array().unwrap().iter()).find(|space| space["name"] == name)?;
        Some(space["id"].as_str()?.to_owned())
    });
    let space = machines.server.space(&id);
    (id, space)
}

/// A workspace on the server whose preparation waits for the coordinator
/// on the hub's machine, and a copy of it, by their IDs, once the copy
/// waits for it.
fn copy_of_a_preparing_source(machines: &Machines) -> (String, String) {
    let blocked = ["--branch", "source", "--machine", "server"];
    started(
        machines,
        &[&blocked[..], &["--add-blocker", &machines.coordinator]].concat(),
    );
    let (source, _) = server_space(machines, "source");
    started_in_coordinator(machines, &["--copy", &source, "--name", "copy"]);
    let copy = wait_for("the copy waiting for its source", || {
        let (copy, space) = server_space(machines, "copy");
        let waits = &space["preparation_waits"]["for"];
        (waits == "copy").then_some(copy)
    });
    (source, copy)
}

#[test]
fn a_copy_of_a_workspace_still_preparing_waits_for_it() {
    let machines = machines();
    let (_, copy) = copy_of_a_preparing_source(&machines);
    machines.hub.ok(&["done", &machines.coordinator]);
    wait_for("the copy prepared", || {
        let status = machines.server.space(&copy);
        (status["state"] == "ready").then_some(())
    });
}

#[test]
fn a_copy_whose_source_is_removed_while_it_waits_fails() {
    let machines = machines();
    let (source, copy) = copy_of_a_preparing_source(&machines);
    machines.hub.ok(&["rm", &source]);
    wait_for("the copy failed", || {
        let status = machines.server.space(&copy);
        (status["state"] == "failed").then_some(())
    });
}
