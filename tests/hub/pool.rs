//! The pool: a heavy start that no machine starts now waits unplaced at the
//! hub, and the first machine with room claims it.
use std::fs;

use serde_json::Value;

use super::{
    directory::{give_origin, hub_machine, join, workspace},
    routing::{ready_at, scope_of},
    support::{
        fixture::{Base, home},
        git, git_with_identity, install_test_script, printed, queued_entries,
        wait::wait_for,
        zmx,
    },
};

/// An agent that runs until its space stops it.
const AGENT: &str = "[agents.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

/// No disk reading holds a start back; the base config already turns memory
/// readings off.
const NO_DISK: &str = "machine.overload.disk.enabled = false\n";

/// A hub that runs no heavy agents, with a coordinator workspace in a
/// repository with an origin, and an `always_on` server joined to it that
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
    if let Some(setup) = setup {
        install_test_script(hub.repo.join("setup.sh"), setup);
        fs::write(hub.repo.join(".shoal.toml"), "setup.command = 'setup.sh'\n").unwrap();
        git(&hub.repo, &["add", "."]);
        git_with_identity(&hub.repo, &["commit", "-q", "-m", "setup"]);
    }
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
        let members = machines.hub.ok(&["hub", "ls"])["members"].clone();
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

/// The pooled tasks the hub's store keeps.
fn pooled(machines: &Machines) -> i64 {
    let database = machines.hub.root.path().join("state/state.db");
    shoal_store::test_support::open_database(&database)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM hub_pool", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_heavy_start_some_machine_starts_now_goes_there_at_once() {
    let machines = machines();
    let shown = started(&machines, &["--branch", "child"]);
    let placed = placement(&shown);
    assert_eq!(placed["machine"], machines.server_id.as_str(), "{placed}");
    assert!(placed["waits"].is_null(), "{placed}");
    assert!(
        !shown.iter().any(|shown| shown["unplaced"] == true),
        "{shown:?}"
    );
    listed_on(&machines, "child", &machines.server_id);
    assert_eq!(pooled(&machines), 0);
}

#[test]
fn a_start_waits_unplaced_until_a_machine_frees_a_slot_and_claims_it() {
    let machines = machines();
    let held = full(&machines);
    let shown = started(&machines, &["--branch", "child"]);
    assert_eq!(placement(&shown)["waits"], true, "{shown:?}");
    // The hub's own machine holds its record, without a worktree, while it
    // waits.
    let waiting = listed_on(&machines, "child", &hub_machine(&machines.hub));
    let waits = waiting["preparation_waits"].to_string();
    assert!(waits.contains("a machine of the hub"), "{waiting}");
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
fn an_unplaced_start_survives_a_hub_restart_and_queue_cancel_takes_it_out() {
    let mut machines = machines();
    full(&machines);
    let shown = started(&machines, &["--branch", "child"]);
    assert_eq!(placement(&shown)["waits"], true, "{shown:?}");
    let waiting = listed_on(&machines, "child", &hub_machine(&machines.hub));
    machines.hub.restart();
    assert_eq!(pooled(&machines), 1);
    let queue = queued_entries(machines.hub.ok(&["queue"]));
    let id = waiting["id"].as_str().unwrap();
    let entry = (queue.as_array().unwrap().iter())
        .find(|entry| entry["space_id"] == id)
        .unwrap_or_else(|| panic!("{queue}"))
        .clone();
    let blockers = entry["blockers"].to_string();
    assert!(blockers.contains("a machine of the hub"), "{entry}");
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
    let shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let unplaced = shown
        .map(Result::unwrap)
        .any(|shown| shown["unplaced"] == true);
    assert!(!unplaced, "{}", printed(&started));
    let listed = server.ok(&["list"]);
    let alone = (listed.as_array().unwrap().iter()).find(|space| space["name"] == "alone");
    assert!(alone.is_some(), "{listed}");
}

/// Who claimed the pooled start of the space `id`, and who holds it.
fn claim_of(machines: &Machines, id: &str) -> (Option<String>, String) {
    let database = machines.hub.root.path().join("state/state.db");
    shoal_store::test_support::open_database(&database)
        .unwrap()
        .query_row(
            "SELECT claimed_by, holder FROM hub_pool WHERE space_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

#[test]
fn a_machine_that_pauses_gives_back_its_claim_and_another_machine_claims_it() {
    // Setup waits while the marker exists, so a claimed start prepares
    // until its machine pauses.
    let marker = tempfile::tempdir().unwrap();
    let held = marker.path().join("hold");
    let setup = format!(
        "#!/bin/sh\nfor i in $(seq 600); do [ -e '{}' ] || exit 0; sleep 0.1; done\n",
        held.display()
    );
    let machines = machines_with(Some(&setup));
    let running = full(&machines);
    fs::write(&held, "").unwrap();
    let shown = started(&machines, &["--branch", "child"]);
    assert_eq!(placement(&shown)["waits"], true, "{shown:?}");
    let waiting = listed_on(&machines, "child", &hub_machine(&machines.hub));
    let id = waiting["id"].as_str().unwrap().to_owned();
    machines.server.ok(&["stop", &running]);
    wait_for("the server's claim", || {
        let (claimer, _) = claim_of(&machines, &id);
        (claimer.as_deref() == Some(machines.server_id.as_str())).then_some(())
    });
    machines.server.ok(&["pause"]);
    // Setup ends, and the paused server starts no agent.
    fs::remove_file(&held).unwrap();
    wait_for("the claim given back", || {
        let given_back = claim_of(&machines, &id) == (None, machines.server_id.clone());
        given_back.then_some(())
    });
    machines
        .hub
        .ok(&["config", "set", "machine.max_heavy_agents", "1"]);
    let hub = hub_machine(&machines.hub);
    let claimed = listed_on(&machines, "child", &hub);
    assert_eq!(claimed["number"], waiting["number"], "{claimed}");
}
