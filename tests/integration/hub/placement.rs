//! Placement: a start that names no machine goes where the hub's placement
//! policy puts it, among the machines that have its repository and agent
//! tool.
use std::fs;

use serde_json::Value;
use shoal_client::{
    connection::Connector,
    hub::{Placing, answer_placement},
    launches,
};
use shoal_protocol::{
    agent::Agent,
    launches::{
        Launch, StartTarget,
        settling::{Answers, Dialogue, Settled, Settling},
    },
    paths::Paths,
    placement::{Placement, snapshot::Weight},
    protocol::Launched,
};
use shoal_schedule::placement::fitting::Fits;

use super::{
    directory::{give_origin, hub_machine, join, registered_with_origin, workspace},
    routing::{ready_at, scope_of},
    support::{
        fixture::{Base, home},
        git, install_test_script, printed, queued_entries,
        wait::wait_for,
        zmx,
    },
};

/// An agent that runs until its space stops it.
const AGENT: &str = "[agents.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

/// A heavy limit of two, with no disk reading to hold it back; the base
/// config already turns memory readings off.
const HUB_ROOM: &str = "machine.max_heavy_agents = 2\nmachine.overload.disk.enabled = false\n";

/// An intermittent hub with a coordinator workspace in a repository with an
/// origin, and an always_on server joined to it that registered a clone of
/// that repository. The hub keeps a heavy slot free whatever memory and
/// disk the runner has, since it reads neither, for lasting work that
/// overflows there.
struct Machines {
    hub: Base,
    server: Base,
    server_id: String,
    coordinator: String,
}

/// The [`Machines`], with the `server` settings, which set the server's
/// `machine` keys, once the hub has the server's capacity.
fn machines(server: &str) -> Machines {
    machines_with("", server)
}

/// The [`machines`], with `hub` added to the hub's `[machine.hub]` table.
fn machines_with(hub: &str, server: &str) -> Machines {
    let hub = Base::start(
        home(),
        &format!(
            "machine.availability = \"intermittent\"\n{HUB_ROOM}{AGENT}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n{hub}"
        ),
        "app",
        &[],
    );
    let origin = give_origin(&hub);
    let server = Base::start(
        home(),
        &format!("machine.availability = \"always_on\"\n{server}{AGENT}"),
        "notes",
        &[],
    );
    let there = server.root.path();
    git(there, &["clone", "-q", &origin, "clone"]);
    server.ok(&["repo", "add", there.join("clone").to_str().unwrap()]);
    let server_id = join(&server, &hub, "server");
    let coordinator = workspace(&hub, "coordinator");
    ready_at(&server, &coordinator, &hub_machine(&hub));
    wait_for("the server's capacity", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let server = (members.as_array().unwrap().iter())
            .find(|member| member["id"] == server_id.as_str())
            .cloned()?;
        // The clone; its own repository has no origin.
        let repositories = server["capacity"]["repositories"].as_array()?;
        (!repositories.is_empty()).then_some(())
    });
    Machines {
        hub,
        server,
        server_id,
        coordinator,
    }
}

/// The start that `args` make in the coordinator, under its scope, which
/// starts its agent detached.
fn started(machines: &Machines, args: &[&str]) -> std::process::Output {
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut command = machines.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let repo = machines.hub.repo.to_str().unwrap();
    command
        .args(["start", repo, "--agent", "pi", "--json"])
        .args(args);
    machines.hub.output(&mut command)
}

/// Where the hub placed the [`started`] start, as it printed it.
fn placed(machines: &Machines, args: &[&str]) -> Value {
    let started = started(machines, args);
    assert!(started.status.success(), "{}", printed(&started));
    // A chat's start carries it; a workspace's start prints it last.
    let shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let shown: Vec<Value> = shown.map(Result::unwrap).collect();
    let first = &shown[0];
    match &first["placement"] {
        Value::Null => shown.last().unwrap().clone(),
        placement => placement.clone(),
    }
}

#[test]
fn a_heavy_start_goes_to_an_always_on_machine_with_a_free_heavy_slot() {
    // Without memory readings, the slot stays free whatever memory the
    // runner has.
    let machines = machines("machine.max_heavy_agents = 2\n");
    let placement = placed(&machines, &["--branch", "child"]);
    assert_eq!(
        placement["machine"],
        machines.server_id.as_str(),
        "{placement}"
    );
    assert_eq!(placement["reason"], "heavy_slot", "{placement}");
    assert_eq!(placement["policy"], "balanced", "{placement}");
    created_on_server(&machines, "child");
}

#[test]
fn a_start_whose_agent_would_run_in_the_users_terminal_goes_to_an_always_on_machine() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    let launched = from_terminal(&machines, "child", false);
    let placement = launched.placement.expect("the start was placed");
    assert_eq!(placement.machine.to_string(), machines.server_id);
    assert!(launched.machine.is_some(), "{:?}", launched.start);
    created_on_server(&machines, "child");
}

/// A server with a heavy slot free beside one agent, whose repository's
/// limit holds every further one there.
const ONE_PER_REPOSITORY: &str = "machine.max_heavy_agents = 2\nagent.max_heavy_running = 1\n";

#[test]
fn a_start_from_a_terminal_on_an_issue_waits_in_the_queue_of_the_machine_it_is_placed_on() {
    let machines = machines(ONE_PER_REPOSITORY);
    held_on_server(&machines);
    // As the terminal sends a start on an issue, which the user does not
    // wait for, so it takes its turn.
    let launched = from_terminal(&machines, "child", false);
    assert!(launched.machine.is_some(), "{:?}", launched.start);
    let space = launched.space.id.to_string();
    wait_for("the repository's limit holding the start", || {
        let queue = queued_entries(machines.server.ok(&["queue"]));
        let entry = (queue.as_array().unwrap().iter())
            .find(|entry| entry["space_id"] == space.as_str())?
            .clone();
        assert_eq!(entry["state"], "queued", "{entry}");
        (entry["held_by"]["reason"] == "repository_limit").then_some(())
    });
}

#[test]
fn an_interactive_start_placed_on_another_machine_starts_at_once() {
    let machines = machines(ONE_PER_REPOSITORY);
    held_on_server(&machines);
    // As the terminal sends a start the user waits for, which it attaches to.
    let launched = from_terminal(&machines, "child", true);
    assert!(launched.machine.is_some(), "{:?}", launched.start);
    running_on_server(&machines, "child");
}

/// A launch as the user's terminal sends a start whose agent would run in
/// it, skipping the queue when `now`.
fn from_terminal(machines: &Machines, branch: &str, now: bool) -> Launched {
    let launch = terminal_launch(machines, branch, now);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime
        .block_on(launches::launch(&app(machines), launch))
        .and_then(shoal_protocol::protocol::LaunchAnswer::launched)
        .unwrap()
}

fn terminal_launch(machines: &Machines, branch: &str, now: bool) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(
            machines.hub.repo.to_str().unwrap().into(),
        )),
        branch: Some(branch.into()),
        agent: Some(Agent::unchecked("pi".into())),
        here: true,
        now,
        ..Launch::default()
    }
}

/// An agent running on the server, in a session of its zmx, in the
/// repository the tests start in.
fn held_on_server(machines: &Machines) {
    let server = machines.server.root.path();
    install_test_script(server.join("bin/zmx"), zmx::terminal_zmx());
    // Debug builds only open an existing ownership lock of the host.
    fs::write(server.join("zmx.shoal-ownership.lock"), "").unwrap();
    let placement = placed(machines, &["--branch", "held"]);
    assert_eq!(
        placement["machine"],
        machines.server_id.as_str(),
        "{placement}"
    );
    running_on_server(machines, "held");
}

fn running_on_server(machines: &Machines, name: &str) {
    wait_for("the agent running on the server", || {
        let listed = machines.server.ok(&["list"]);
        let space = (listed.as_array().unwrap().iter()).find(|space| space["name"] == name)?;
        let status = machines.server.ok(&["status", space["id"].as_str()?]);
        let runs = status["executions"].as_array()?;
        runs.iter().any(|run| run["agent"] == "pi").then_some(())
    });
}

#[test]
fn a_start_follows_its_blocking_spaces_without_naming_where_others_run() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    placed(&machines, &["--branch", "child"]);
    let child = created_on_server(&machines, "child");
    // A space of the hub outside the coordinator's scope.
    let outside = workspace(&machines.hub, "outside");
    let args = ["--branch", "later", "--add-blocker", &child];
    let started = started(
        &machines,
        &[&args[..], &["--add-blocker", &outside]].concat(),
    );
    assert!(!started.status.success(), "{}", printed(&started));
    // The server, which the start followed the coordinator's space to, has
    // no such space.
    let refusal = printed(&started).to_string();
    assert!(refusal.contains("neither a space"), "{refusal}");
    assert!(!refusal.contains("this machine"), "{refusal}");
}

#[test]
fn a_start_follows_its_blocking_spaces_in_a_mode_only_their_machine_has() {
    let machines = machines("machine.max_heavy_agents = 2\n[modes.remote]\n");
    placed(&machines, &["--branch", "child"]);
    let child = created_on_server(&machines, "child");
    // Settling the start reads the modes of the machine its blockers run
    // on, whose mode this one lacks.
    let named = Launch {
        mode: Some("remote".into()),
        blockers: vec![child.clone()],
        ..terminal_launch(&machines, "later", false)
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let settled = settled(&runtime, &machines, named, Answers::Nothing);
    assert_eq!(settled.mode, "remote");
    let args = ["--branch", "later", "--mode", "remote"];
    placed(&machines, &[&args[..], &["--add-blocker", &child]].concat());
    created_on_server(&machines, "later");
}

#[test]
fn a_start_that_reopens_a_workspace_here_stays_whatever_mode_it_names() {
    let machines = machines("machine.max_heavy_agents = 2\n[modes.remote]\n");
    placed(&machines, &["--branch", "child"]);
    let child = created_on_server(&machines, "child");
    let repo = machines.hub.repo.to_str().unwrap();
    let parent = ["--parent", &machines.coordinator];
    machines
        .hub
        .ok(&[&["create", repo, "--branch", "topic"][..], &parent].concat());
    let args = ["--branch", "topic", "--mode", "remote"];
    let started = started(&machines, &[&args[..], &["--add-blocker", &child]].concat());
    assert!(!started.status.success(), "{}", printed(&started));
    let refusal = printed(&started).to_string();
    assert!(
        refusal.contains("it reopens runs on this machine")
            && refusal.contains("runs on machine server"),
        "{refusal}"
    );
}

#[test]
fn a_start_this_machine_refuses_for_its_workspace_is_refused_whatever_its_blockers() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    placed(&machines, &["--branch", "child"]);
    let child = created_on_server(&machines, "child");
    let repo = machines.hub.repo.to_str().unwrap();
    let parent = ["--parent", &machines.coordinator];
    machines
        .hub
        .ok(&[&["create", repo, "--branch", "topic"][..], &parent].concat());
    // A new name applies to a new workspace only.
    let args = ["--branch", "topic", "--name", "other"];
    let started = started(&machines, &[&args[..], &["--add-blocker", &child]].concat());
    assert!(!started.status.success(), "{}", printed(&started));
    let refusal = printed(&started).to_string();
    assert!(refusal.contains("already has branch topic"), "{refusal}");
}

#[test]
fn a_start_follows_its_blocking_spaces_with_a_git_profile_only_their_machine_has() {
    let profile = "[machine.git_profiles.remote]\nuser.email = 'remote@example.invalid'\n";
    let machines = machines(&format!("machine.max_heavy_agents = 2\n{profile}"));
    placed(&machines, &["--branch", "child"]);
    let child = created_on_server(&machines, "child");
    let args = ["--branch", "later", "--git-profile", "remote"];
    placed(&machines, &[&args[..], &["--add-blocker", &child]].concat());
    created_on_server(&machines, "later");
}

/// The start `launch` settles into from the app's caller answering
/// `answers`, which leaves nothing open.
fn settled(
    runtime: &tokio::runtime::Runtime,
    machines: &Machines,
    launch: Launch,
    answers: Answers,
) -> Settled {
    let dialogue = Dialogue {
        answers,
        ..Dialogue::default()
    };
    match runtime.block_on(launches::settle(&app(machines), launch, dialogue)) {
        Ok(Settling::Settled(settled)) => *settled,
        settling => panic!("not settled: {settling:?}"),
    }
}

/// The ID of the space `name` once the hub lists it on the server.
fn created_on_server(machines: &Machines, name: &str) -> String {
    wait_for("the space on the server", || {
        let listed = machines.hub.ok(&["list"]);
        (listed.as_array().unwrap().iter())
            .find(|space| space["name"] == name && space["machine"] == machines.server_id.as_str())
            .and_then(|space| Some(space["id"].as_str()?.to_owned()))
    })
}

#[test]
fn a_start_that_waits_for_a_space_placed_on_another_machine_queues_there() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    placed(&machines, &["--branch", "child"]);
    let child = created_on_server(&machines, "child");
    // Settling the start leaves the blocker to that machine.
    let blocked = Launch {
        blockers: vec![child.clone()],
        ..terminal_launch(&machines, "later", false)
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    settled(&runtime, &machines, blocked, Answers::Nothing);
    // So does a terminal's settling of one whose repository and mode it
    // has yet to pick.
    let unsettled = Launch {
        agent: Some(Agent::unchecked("pi".into())),
        blockers: vec![child.clone()],
        ..Launch::default()
    };
    let dialogue = Dialogue {
        answers: Answers::Picks,
        ..Dialogue::default()
    };
    let round = runtime.block_on(launches::settle(&app(&machines), unsettled, dialogue));
    round.unwrap();
    placed(&machines, &["--branch", "later", "--add-blocker", &child]);
    let later = created_on_server(&machines, "later");
    let queue = queued_entries(machines.server.ok(&["queue"]));
    let entry = (queue.as_array().unwrap().iter())
        .find(|entry| entry["space_id"] == later.as_str())
        .unwrap_or_else(|| panic!("{queue}"));
    let blockers = entry["blockers"].as_array().unwrap();
    assert!(blockers.iter().any(|blocker| blocker == "child"), "{entry}");
}

#[test]
fn a_light_start_goes_to_a_machine_without_heavy_agents_and_a_heavy_one_stays() {
    let machines = machines("machine.max_heavy_agents = 0\n");
    let heavy = placed(&machines, &["--branch", "child"]);
    // The intermittent hub takes it as overflow, since the server admits no
    // heavy agent.
    assert_eq!(heavy["machine"], hub_machine(&machines.hub), "{heavy}");
    assert_eq!(heavy["reason"], "overflow", "{heavy}");
    let light = placed(&machines, &["--mode", "chat", "--name", "notes"]);
    assert_eq!(light["machine"], machines.server_id.as_str(), "{light}");
    assert_eq!(light["reason"], "no_heavy_agents", "{light}");
}

/// The hub's daemon as an app on its machine reaches it, as the user.
fn app(machines: &Machines) -> Connector {
    let state = machines.hub.root.path().join("state");
    Connector {
        paths: Paths {
            home: machines.hub.root.path().into(),
            config_home: machines.hub.root.path().join(".config"),
            socket: state.join("daemon.sock"),
            state,
        },
        scope: None,
    }
}

#[test]
fn without_an_answer_from_the_placer_balanced_places_the_start() {
    let machines = machines_with("placement = \"external\"\n", "");
    let unplaced = placed(&machines, &["--branch", "first"]);
    assert_eq!(unplaced["policy"], "balanced", "{unplaced}");
    assert_eq!(unplaced["unanswered"], "no_placer", "{unplaced}");
    // A placer that is asked but never answers is late, whatever the
    // runner's speed, and its answer comes too late to count.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let app = app(&machines);
    let mut placing = runtime.block_on(Placing::serve(&app)).unwrap();
    // It keeps its registration, which a placer that hangs up would end.
    let asked = runtime.spawn(async move { (placing.next().await, placing) });
    let late = placed(&machines, &["--branch", "second"]);
    assert_eq!(late["policy"], "balanced", "{late}");
    assert_eq!(late["unanswered"], "late", "{late}");
    let (asked, _placing) = runtime.block_on(asked).unwrap();
    let asked = asked.unwrap();
    let snapshot = &asked.snapshot;
    assert_eq!(snapshot.machines.len(), 2);
    // The server's report carries its modes, which weigh the start there.
    let server = (snapshot.machines.iter()).find(|machine| machine.id == *machines.server_id);
    let weight = snapshot.request.weight_on(server.unwrap());
    assert_eq!(weight, Ok(Weight::Heavy));
    let refused = runtime.block_on(answer_placement(&app, asked.number, Placement::default()));
    assert!(refused.is_err(), "{refused:?}");
}

/// The machine that registers `name` and has the agent, as the hub lists
/// its repositories, once it lists one of that name with an origin.
fn listed_elsewhere(machines: &Machines, name: &str) {
    wait_for("the server's repository on the hub", || {
        let listed = machines.hub.ok(&["repo", "ls"]);
        (super::repositories::registrations_elsewhere(&listed).iter())
            .any(|repository| {
                repository["machine"] == "server"
                    && repository["name"] == name
                    && repository["url"].is_string()
            })
            .then_some(())
    });
}

#[test]
fn a_start_in_a_repository_only_another_machine_registers_goes_there() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    registered_with_origin(&machines.server, "lone");
    listed_elsewhere(&machines, "lone");
    // Placement reads the repositories of the server's capacity report:
    // its clone and this one.
    wait_for("the server's capacity with the repository", || {
        let members = machines.hub.ok(&["network", "ls"])["members"].clone();
        let server = (members.as_array().unwrap().iter())
            .find(|member| member["id"] == machines.server_id.as_str())
            .cloned()?;
        let repositories = server["capacity"]["repositories"].as_array()?;
        (repositories.len() == 2).then_some(())
    });
    let args = [
        "start", "--repo", "lone", "--branch", "there", "--agent", "pi",
    ];
    let started = machines
        .hub
        .run(&[&args[..], &["--json", "--", "work"]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    created_on_server(&machines, "there");
}

/// A start of the hub's repository that names a branch and a task, which
/// placement sends to the server.
fn heavy_launch(machines: &Machines, branch: &str) -> Launch {
    Launch {
        task: vec!["work".into()],
        ..terminal_launch(machines, branch, false)
    }
}

fn round(
    runtime: &tokio::runtime::Runtime,
    machines: &Machines,
    launch: Launch,
    dialogue: Dialogue,
) -> Settling {
    let app = app(machines);
    runtime
        .block_on(launches::settle(&app, launch, dialogue))
        .unwrap()
}

/// The server's daemon stops, and the hub lists it disconnected.
fn server_drops_out(machines: &Machines) {
    machines.server.ok(&["daemon", "stop"]);
    wait_for("the server's disconnection", || {
        let members = machines.hub.ok(&["network", "ls"])["members"].clone();
        (members.as_array().unwrap().iter())
            .any(|member| {
                member["id"] == machines.server_id.as_str() && member["connected"] == false
            })
            .then_some(())
    });
}

#[test]
fn a_placed_start_whose_machine_drops_out_is_placed_and_settled_again() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let launch = Launch {
        here: false,
        ..heavy_launch(&machines, "moved")
    };
    let dialogue = Dialogue::default();
    let Settling::Placed { decision } =
        round(&runtime, &machines, launch.clone(), dialogue.clone())
    else {
        panic!("not placed");
    };
    let machine = decision.machine.clone();
    assert_eq!(machine.to_string(), machines.server_id);
    let placed = Dialogue {
        placed: Some(decision),
        ..dialogue.clone()
    };
    let Settling::Settled(settled) = round(&runtime, &machines, launch.clone(), placed) else {
        panic!("not settled");
    };
    let settled_on = settled.machine.clone().expect("settled on the server");
    assert!(settled_on.placement.is_some(), "{settled_on:?}");
    server_drops_out(&machines);
    let mut sent = launch.clone();
    settled_on.apply(&mut sent);
    let refused = runtime
        .block_on(launches::launch(&app(&machines), sent))
        .unwrap_err();
    assert!(
        shoal_client::connection::dropped_out(&refused),
        "{refused:#}"
    );
    // Placed again without the server, it settles on the hub, which
    // placement then keeps for its launch.
    let again = Dialogue {
        skipped: vec![machine.clone()],
        ..dialogue
    };
    let Settling::Placed { decision } = round(&runtime, &machines, launch.clone(), again.clone())
    else {
        panic!("not placed again");
    };
    assert_ne!(decision.machine, machine);
    let kept = Dialogue {
        placed: Some(decision.clone()),
        ..again
    };
    let Settling::Settled(settled) = round(&runtime, &machines, launch, kept) else {
        panic!("not settled again");
    };
    let here = settled.machine.expect("named the hub");
    assert_eq!(here.id, decision.machine);
}

#[test]
fn a_start_its_facts_fix_on_a_machine_that_dropped_out_is_refused() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    server_drops_out(&machines);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let fixed = Launch {
        machine: Some(machines.server_id.clone()),
        here: false,
        ..heavy_launch(&machines, "fixed")
    };
    let refused = round_refusal(&runtime, &machines, fixed);
    assert!(
        refused.contains("machine server, which is not connected"),
        "{refused}"
    );
}

fn round_refusal(runtime: &tokio::runtime::Runtime, machines: &Machines, launch: Launch) -> String {
    let app = app(machines);
    let round = launches::settle(&app, launch, Dialogue::default());
    format!("{:#}", runtime.block_on(round).unwrap_err())
}
