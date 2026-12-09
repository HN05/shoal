//! The pool: a heavy start that no machine starts now waits unplaced at the
//! hub, whose pool keeps its only record, and the first machine with room
//! claims it.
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

/// An agent that runs until its space stops it.
const AGENT: &str = "[agents.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

/// No disk reading holds a start back; the base config already turns memory
/// readings off.
const NO_DISK: &str = "machine.overload.disk.enabled = false\n";

/// A trigger of the repository, which fires only when run, whose agent works
/// on the branch `nightly`.
const NIGHTLY: &str = "[triggers.nightly]\non = 'webhook'\nagent = 'pi'\nbranch = 'nightly'\n";

/// A hub that runs no heavy agents, with a coordinator workspace in a
/// repository with an origin and the trigger [`NIGHTLY`], and an
/// `always_on` server joined to it that
/// registered a clone of that repository and runs one heavy agent at a time
/// in sessions of its zmx.
struct Machines {
    hub: Base,
    server: Base,
    server_id: String,
    coordinator: String,
}

fn machines() -> Machines {
    machines_with(None)
}

/// The [`machines`], whose repository sets workspaces up with `setup`, a
/// shell script, if any.
fn machines_with(setup: Option<&str>) -> Machines {
    let hub = Base::start(
        home(),
        &format!(
            "machine.availability = \"always_on\"\nmachine.max_heavy_agents = 0\n{NO_DISK}{AGENT}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n"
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
    let server = Base::start(
        home(),
        &format!(
            "machine.availability = \"always_on\"\nmachine.max_heavy_agents = 1\n{NO_DISK}{AGENT}"
        ),
        "notes",
        &[],
    );
    let there = server.root.path();
    install_test_script(there.join("bin/zmx"), zmx::terminal_zmx());
    // Debug builds only open an existing ownership lock of the host.
    fs::write(there.join("zmx.shoal-ownership.lock"), "").unwrap();
    git(there, &["clone", "-q", &origin, "clone"]);
    server.ok(&["repo", "add", there.join("clone").to_str().unwrap()]);
    let server_id = join(&server, &hub, "server");
    let coordinator = workspace(&hub, "coordinator");
    ready_at(&server, &coordinator, &hub_machine(&hub));
    let machines = Machines {
        hub,
        server,
        server_id,
        coordinator,
    };
    heavy_free(&machines, 1);
    machines
}

/// Wait until the hub has the server's report that its admission would
/// start `free` heavy agents.
fn heavy_free(machines: &Machines, free: u64) {
    wait_for("the server's room", || {
        let members = machines.hub.ok(&["network", "ls"])["members"].clone();
        let server = (members.as_array().unwrap().iter())
            .find(|member| member["id"] == machines.server_id.as_str())
            .cloned()?;
        let capacity = &server["capacity"];
        let repositories = capacity["repositories"].as_array()?;
        let reported = !repositories.is_empty() && capacity["heavy_free"] == free;
        reported.then_some(())
    });
}

/// The documents the start that `args` make in the coordinator print,
/// under its scope.
fn started(machines: &Machines, args: &[&str]) -> Vec<Value> {
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut command = machines.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let repo = machines.hub.repo.to_str().unwrap();
    command
        .args(["start", repo, "--agent", "pi", "--json"])
        .args(args);
    let started = machines.hub.output(&mut command);
    assert!(started.status.success(), "{}", printed(&started));
    let shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    shown.map(Result::unwrap).collect()
}

/// The placement a start printed: a chat's start carries it, and a
/// workspace's start prints it last.
fn placement(shown: &[Value]) -> Value {
    match &shown[0]["placement"] {
        Value::Null => shown.last().unwrap().clone(),
        placement => placement.clone(),
    }
}

/// The space `name` as the hub lists it, once `machine` has it; the hub
/// lists its own spaces without a machine.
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

/// The space `name` as the hub lists it while it waits in the pool, which
/// no machine records.
fn listed_pooled(machines: &Machines, name: &str) -> Value {
    wait_for("the space in the pool", || {
        let listed = machines.hub.ok(&["list"]);
        (listed.as_array().unwrap().iter())
            .find(|space| space["name"] == name && space["pooled"] == true)
            .cloned()
    })
}

/// The ID of the agent's space `name`, once its agent runs on the server.
fn running_on_server(machines: &Machines, name: &str) -> String {
    wait_for("the agent running on the server", || {
        let listed = machines.server.ok(&["list"]);
        let space = (listed.as_array().unwrap().iter()).find(|space| space["name"] == name)?;
        let id = space["id"].as_str()?.to_owned();
        let status = machines.server.ok(&["status", &id]);
        let runs = status["executions"].as_array()?;
        runs.iter().any(|run| run["agent"] == "pi").then_some(id)
    })
}

/// The server, full with the agent of its space `held`.
fn full(machines: &Machines) -> String {
    let shown = started(machines, &["--branch", "held"]);
    let placed = placement(&shown);
    assert_eq!(placed["machine"], machines.server_id.as_str(), "{placed}");
    let held = running_on_server(machines, "held");
    heavy_free(machines, 0);
    held
}

/// Fire the trigger `nightly` on the hub, whose failed run exits 1.
fn run_nightly(machines: &Machines) {
    let repo = machines.hub.repo.to_str().unwrap();
    machines
        .hub
        .ok(&["trigger", "run", "nightly", "--repo", repo]);
}

/// What made the start of the agent of the server's space `id`, as the
/// server's log records it.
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

/// The pooled tasks the hub's store keeps.
fn pooled(machines: &Machines) -> usize {
    let database = machines.hub.root.path().join("state/state.db");
    let database = shoal_store::test_support::open_database(&database).unwrap();
    shoal_store::test_support::kept_keys(&database, "hub_pool")
        .unwrap()
        .len()
}

#[test]
fn a_heavy_start_some_machine_starts_now_goes_there_at_once() {
    let machines = machines();
    let shown = started(&machines, &["--branch", "child"]);
    let placed = placement(&shown);
    assert_eq!(placed["machine"], machines.server_id.as_str(), "{placed}");
    assert!(placed["waits"].is_null(), "{placed}");
    listed_on(&machines, "child", &machines.server_id);
    assert_eq!(pooled(&machines), 0);
}

#[test]
fn a_start_waits_unplaced_until_a_machine_frees_a_slot_and_claims_it() {
    let machines = machines();
    let held = full(&machines);
    let shown = started(&machines, &["--branch", "child"]);
    assert_eq!(placement(&shown)["waits"], true, "{shown:?}");
    // No machine records it while it waits: the pool keeps its only record.
    let waiting = listed_pooled(&machines, "child");
    assert_eq!(pooled(&machines), 1);
    machines.server.ok(&["stop", &held]);
    let claimed = listed_on(&machines, "child", &machines.server_id);
    assert_eq!(claimed["number"], waiting["number"], "{claimed}");
    running_on_server(&machines, "child");
    wait_for("the start out of the pool", || {
        (pooled(&machines) == 0).then_some(())
    });
    // The hub's machine, full all along, keeps no record of it.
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
    assert_eq!(
        source,
        serde_json::json!({"kind": "trigger", "name": "nightly"})
    );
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
    assert_eq!(
        source,
        serde_json::json!({"kind": "trigger", "name": "nightly"})
    );
}

#[test]
fn an_unplaced_start_survives_a_hub_restart_and_queue_cancel_takes_it_out() {
    let mut machines = machines();
    full(&machines);
    let shown = started(&machines, &["--branch", "child"]);
    assert_eq!(placement(&shown)["waits"], true, "{shown:?}");
    let waiting = listed_pooled(&machines, "child");
    machines.hub.restart();
    assert_eq!(pooled(&machines), 1);
    let queue = machines.hub.ok(&["queue"]);
    let id = waiting["id"].as_str().unwrap();
    let listed = (queue["pooled"].as_array().unwrap().iter()).any(|space| space["id"] == id);
    assert!(listed, "{queue}");
    let number = waiting["number"].to_string();
    machines.hub.ok(&["queue", "cancel", &number]);
    wait_for("the cancelled start out of the pool", || {
        (pooled(&machines) == 0).then_some(())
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
