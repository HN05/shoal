//! A joined machine's shutdown: the hub keeps its spaces' packages and waits
//! for it to come back, and continues a space with something to do on another
//! machine only once the machine stays away past its wait.
use rustix::process::{Pid, Signal};
use std::fs;

use serde_json::{Value, json};

use super::directory::{give_origin, join};
use super::support::{
    fixture::{Base, home},
    install_test_script, printed,
    wait::wait_for,
    zmx::terminal_zmx,
};

/// An agent every machine has, which runs until stopped, and room to admit
/// it whatever disk the host has; the base config turns memory readings off.
const AGENT: &str = "machine.max_heavy_agents = 4\nmachine.overload.disk.enabled = false\n\
    [agents.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

/// A laptop that keeps the hub's packages of its spaces current.
const LAPTOP: &str = "machine.availability = 'intermittent'\n";

/// `machine`, given a terminal host whose sessions run their command in
/// place, where agents start detached.
pub(super) fn hosting(machine: Base) -> Base {
    let root = machine.root.path();
    install_test_script(root.join("bin/zmx"), terminal_zmx());
    // Debug builds only open an existing ownership lock of the host.
    fs::write(root.join("zmx.shoal-ownership.lock"), "").unwrap();
    machine
}

/// The workspace `id` that `machine` runs itself; none while it runs no
/// such workspace.
fn own(machine: &Base, id: &str) -> Option<Value> {
    let listed = machine.ok(&["list"]);
    (listed.as_array().unwrap().iter())
        .find(|space| space["id"] == id && space["machine"].is_null())
        .cloned()
}

/// Whether `machine` runs the agent of its space `id`: a workspace's among
/// its executions, a chat's as the chat runs.
pub(super) fn runs_agent(machine: &Base, id: &str) -> bool {
    let status = machine.ok(&["status", id]);
    let executions = status["executions"].as_array();
    super::support::runs(&status["chat"])
        || executions.is_some_and(|runs| runs.iter().any(|run| run["agent"] == "pi"))
}

/// Start on `machine` a space with `args` whose agent runs detached, and
/// return its ID once its agent runs.
pub(super) fn running(machine: &Base, args: &[&str], name: &str) -> String {
    let started = machine.run(&[args, &["--agent", "pi", "--name", name, "--json"]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let id = machine.id(name);
    wait_for("its agent running", || {
        runs_agent(machine, &id).then_some(())
    });
    id
}

/// The hub and a laptop joined to it, which both run the agent.
pub(super) fn machines() -> (Base, Base) {
    machines_with("")
}

/// [`machines`], with the laptop's global config `laptop` besides.
fn machines_with(laptop: &str) -> (Base, Base) {
    let hub = format!("{AGENT}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n");
    let hub = hosting(Base::start(home(), &hub, "app", &[]));
    let laptop = hosting(Base::start(home(), &format!("{laptop}{AGENT}"), "app", &[]));
    give_origin(&laptop);
    join(&laptop, &hub, "laptop");
    (hub, laptop)
}

/// Send `machine`'s daemon the signal a shutdown sends, which on macOS
/// every such signal is, and wait until it exits.
fn shut_down(machine: &mut Base) {
    rustix::process::kill_process(Pid::from_child(&machine.daemon.child), Signal::TERM).unwrap();
    machine.daemon.child.wait().unwrap();
}

/// Have the user send the agent of the space `id` an alert from `machine`,
/// which the hub holds while the space's machine is away.
fn alert(machine: &Base, id: &str) {
    let to = json!({"space": {"space": id}});
    let sent = machine.request(json!({"send_alert": {"to": to, "message": "Continue"}}));
    assert_ne!(sent["type"], "error", "{sent}");
}

#[test]
fn a_machine_away_past_its_wait_has_a_space_with_something_to_do_continue_elsewhere() {
    let laptop = format!("{LAPTOP}machine.takeover_after_minutes = 0\n");
    let (hub, mut laptop) = machines_with(&laptop);
    let repo = laptop.repo.to_str().unwrap().to_owned();
    let work = running(&laptop, &["start", &repo, "--branch", "work"], "work");
    let idle = running(&laptop, &["start", &repo, "--branch", "idle"], "idle");

    shut_down(&mut laptop);
    // An alert gives the workspace something to do.
    alert(&hub, &work);

    // The hub, the only other machine, continues it under its ID and
    // restores its agent.
    wait_for("the space's agent running on the hub", || {
        (own(&hub, &work).is_some() && runs_agent(&hub, &work)).then_some(())
    });
    // Back, the laptop retires its copies and keeps the space that had
    // nothing to do.
    laptop.restart();
    wait_for("the laptop's copy retired", || {
        own(&laptop, &work).is_none().then_some(())
    });
    assert!(own(&laptop, &idle).is_some());
    assert!(own(&hub, &idle).is_none());
}

#[test]
fn a_machine_back_within_its_wait_keeps_every_space() {
    let (hub, mut laptop) = machines_with(LAPTOP);
    let repo = laptop.repo.to_str().unwrap().to_owned();
    let work = running(&laptop, &["start", &repo, "--branch", "work"], "work");

    shut_down(&mut laptop);
    alert(&hub, &work);
    laptop.restart();

    // The alert the hub held reaches the space here.
    wait_for("the held alert delivered", || {
        let alerts = laptop.ok(&["alert", "list", "--space", &work]);
        let mut alerts = alerts.as_array().unwrap().iter();
        alerts
            .any(|alert| alert["message"] == "Continue")
            .then_some(())
    });
    assert!(own(&laptop, &work).is_some());
    assert!(own(&hub, &work).is_none());
}
