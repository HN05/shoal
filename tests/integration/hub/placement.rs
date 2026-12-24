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
    protocol::{LaunchAnswer, Launched},
};
use shoal_schedule::placement::fitting::Fits;

use super::{
    directory::{
        LIGHT_STUB_MODE, give_origin, hub_machine, join, light_workspace, registered_with_origin,
    },
    routing::{launch_over_at, ready_at, scope_of},
    support::{
        fixture::{Base, home},
        git, install_test_script, printed, queued_entries,
        wait::wait_for,
        zmx,
    },
};

const AGENT: &str = "[agents.profiles.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

const HUB_ROOM: &str = "machine.max_heavy_agents = 2\n";

/// A hub that runs no heavy agents, so placement sends a heavy start to the
/// server whatever memory the server last reported.
const NO_HUB_ROOM: &str = "machine.max_heavy_agents = 0\n";

/// The hub keeps a heavy slot free whatever memory and disk the runner has,
/// since it reads neither.
struct Machines {
    hub: Base,
    server: Base,
    server_id: String,
    coordinator: String,
}

fn machines(server: &str) -> Machines {
    machines_with("", server)
}

fn machines_with(hub: &str, server: &str) -> Machines {
    machines_with_hub_room(HUB_ROOM, hub, server)
}

fn machines_with_hub_room(hub_room: &str, hub: &str, server: &str) -> Machines {
    let hub = Base::start(
        home(),
        &format!(
            "machine.availability = \"intermittent\"\n{hub_room}{AGENT}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n{hub}{LIGHT_STUB_MODE}"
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
    // A hub without heavy room still holds the coordinator.
    let coordinator = light_workspace(&hub, "coordinator");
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

/// Rename the hub machine so its name sorts after the server's, so placement
/// prefers the server where the two rank alike, whatever this host is named.
fn hub_sorted_after_server(machines: &Machines) {
    let hub = hub_machine(&machines.hub);
    (machines.hub).ok(&["network", "rename", &hub, "workstation"]);
}

fn started(machines: &Machines, args: &[&str]) -> std::process::Output {
    started_agent(machines, "pi", args)
}

/// The coordinator's start of `agent` in the hub's repository.
fn started_agent(machines: &Machines, agent: &str, args: &[&str]) -> std::process::Output {
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut command = machines.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let repo = machines.hub.repo.to_str().unwrap();
    command
        .args(["start", repo, "--agent", agent, "--json"])
        .args(args);
    machines.hub.output(&mut command)
}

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
fn a_heavy_start_whose_agent_would_run_in_the_users_terminal_waits_in_the_pool() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    let launch = terminal_launch(&machines, "child", false);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let answer = runtime.block_on(launches::launch(&app(&machines), launch));
    let answer = answer.unwrap();
    assert!(matches!(answer, LaunchAnswer::Pooled(_)), "{answer:?}");
}

const ONE_PER_REPOSITORY: &str = "machine.max_heavy_agents = 2\nagents.max_heavy_running = 1\n";

#[test]
fn an_interactive_start_placed_on_another_machine_starts_at_once() {
    let machines = machines_with_hub_room(NO_HUB_ROOM, "", ONE_PER_REPOSITORY);
    held_on_server(&machines);
    let launched = from_terminal_now(&machines, "child");
    assert!(launched.machine.is_some(), "{:?}", launched.start);
    running_on_server(&machines, "child");
}

/// A start from a terminal that skips the queue, which placement sends to
/// a machine at once.
fn from_terminal_now(machines: &Machines, branch: &str) -> Launched {
    launched(machines, terminal_launch(machines, branch, true))
}

fn launched(machines: &Machines, launch: Launch) -> Launched {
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

fn held_on_server(machines: &Machines) {
    let server = machines.server.root.path();
    install_test_script(server.join("bin/zmx"), zmx::terminal_zmx());
    crate::support::zmx::prepare_ownership_lock(server);
    placed(machines, &["--branch", "held", "--machine", "server"]);
    running_on_server(machines, "held");
}

fn running_on_server(machines: &Machines, name: &str) {
    wait_for("the agent running on the server", || {
        let listed = machines.server.ok(&["list"]);
        let space = (listed.as_array().unwrap().iter()).find(|space| space["name"] == name)?;
        let usage = machines
            .server
            .section_here(space["id"].as_str()?, "usage")?;
        let runs = usage["executions"].as_array()?;
        runs.iter().any(|run| run["agent"] == "pi").then_some(())
    });
}

#[test]
fn a_start_refuses_a_blocker_no_machine_lists_without_naming_where_others_run() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    let child = child_on_server(&machines);
    let args = ["--branch", "later", "--add-blocker", &child];
    let nowhere = "00000000-0000-0000-0000-00000000beef";
    let started = started(
        &machines,
        &[&args[..], &["--add-blocker", nowhere]].concat(),
    );
    assert!(!started.status.success(), "{}", printed(&started));
    let refusal = printed(&started).to_string();
    assert!(refusal.contains("neither a space"), "{refusal}");
    assert!(!refusal.contains("this machine"), "{refusal}");
}

#[test]
fn a_blocked_start_in_a_mode_only_another_machine_has_goes_there() {
    let machines = machines("machine.max_heavy_agents = 2\n[modes.remote]\n");
    let child = child_on_server(&machines);
    let args = ["--branch", "later", "--mode", "remote"];
    placed(&machines, &[&args[..], &["--add-blocker", &child]].concat());
    created_on_server(&machines, "later");
}

#[test]
fn a_heavy_start_in_a_mode_only_another_machine_defines_goes_there() {
    let machines = machines("machine.max_heavy_agents = 2\n[modes.remote]\n");
    let placement = placed(&machines, &["--branch", "child", "--mode", "remote"]);
    assert_eq!(
        placement["machine"],
        machines.server_id.as_str(),
        "{placement}"
    );
    created_on_server(&machines, "child");
}

#[test]
fn a_heavy_start_with_a_git_profile_only_another_machine_defines_goes_there() {
    let profile = "[machine.git_profiles.remote]\nuser.email = 'remote@example.invalid'\n";
    let machines = machines(&format!("machine.max_heavy_agents = 2\n{profile}"));
    let args = ["--branch", "child", "--git-profile", "remote"];
    let placement = placed(&machines, &args);
    assert_eq!(
        placement["machine"],
        machines.server_id.as_str(),
        "{placement}"
    );
    created_on_server(&machines, "child");
}

#[test]
fn a_heavy_start_with_a_model_only_another_machine_passes_goes_there() {
    let custom = "[agents.profiles.custom]\ncommand = ['sh', '-c', 'exec sleep 600']\n";
    let models = "model_args = ['--model', '{model}']\n";
    let server = format!("machine.max_heavy_agents = 2\n{custom}{models}");
    let machines = machines_with(custom, &server);
    let args = ["--branch", "child", "--model", "m"];
    let started = started_agent(&machines, "custom", &args);
    assert!(started.status.success(), "{}", printed(&started));
    created_on_server(&machines, "child");
}

#[test]
fn a_heavy_start_in_a_mode_another_machine_defines_otherwise_goes_there() {
    let server = "machine.max_heavy_agents = 2\n[modes.remote]\n";
    let machines = machines_with("[modes.remote]\nworktree = false\n", server);
    let placement = placed(&machines, &["--branch", "child", "--mode", "remote"]);
    assert_eq!(
        placement["machine"],
        machines.server_id.as_str(),
        "{placement}"
    );
    created_on_server(&machines, "child");
}

#[test]
fn a_start_that_reopens_a_workspace_here_stays_and_waits_for_its_blocker_elsewhere() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    let child = child_on_server(&machines);
    let repo = machines.hub.repo.to_str().unwrap();
    let parent = ["--parent", &machines.coordinator];
    machines
        .hub
        .started(&[&[repo, "--branch", "topic"][..], &parent].concat());
    let topic = machines.hub.id("topic");
    placed(&machines, &["--branch", "topic", "--add-blocker", &child]);
    let queue = queued_entries(machines.hub.ok(&["queue"]));
    let entry = (queue.as_array().unwrap().iter())
        .find(|entry| entry["space_id"] == topic.as_str())
        .unwrap_or_else(|| panic!("{queue}"));
    let blockers = entry["blockers"].as_array().unwrap();
    assert!(
        blockers.contains(&serde_json::json!(format!("child ({child})"))),
        "{entry}"
    );

    let selected = machines.server.ok(&["queue", "--machine", "m1"]);
    let remote = queued_entries(selected["listing"].clone());
    assert!(
        remote
            .as_array()
            .unwrap()
            .iter()
            .any(|listed| listed["space_id"] == topic.as_str()),
        "{selected}"
    );
    let unrelated = machines
        .server
        .ok(&["queue", "--machine", "m1", "--repo", "notes"]);
    assert_eq!(
        unrelated["listing"]["entries"],
        serde_json::json!([]),
        "{unrelated}"
    );
}

#[test]
fn a_start_this_machine_refuses_for_its_workspace_is_refused_whatever_its_blockers() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    let child = child_on_server(&machines);
    let repo = machines.hub.repo.to_str().unwrap();
    let parent = ["--parent", &machines.coordinator];
    machines
        .hub
        .started(&[&[repo, "--branch", "topic"][..], &parent].concat());
    let args = ["--branch", "topic", "--name", "other"];
    let started = started(&machines, &[&args[..], &["--add-blocker", &child]].concat());
    assert!(!started.status.success(), "{}", printed(&started));
    let refusal = printed(&started).to_string();
    assert!(refusal.contains("already has branch topic"), "{refusal}");
}

#[test]
fn a_blocked_start_with_a_git_profile_only_another_machine_has_goes_there() {
    let profile = "[machine.git_profiles.remote]\nuser.email = 'remote@example.invalid'\n";
    let machines = machines(&format!("machine.max_heavy_agents = 2\n{profile}"));
    let child = child_on_server(&machines);
    let args = ["--branch", "later", "--git-profile", "remote"];
    placed(&machines, &[&args[..], &["--add-blocker", &child]].concat());
    created_on_server(&machines, "later");
}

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

/// The space `child`, which the coordinator starts on the server: a heavy
/// start placement would leave to the pool's bids.
fn child_on_server(machines: &Machines) -> String {
    placed(machines, &["--branch", "child", "--machine", "server"]);
    created_on_server(machines, "child")
}

fn created_on_server(machines: &Machines, name: &str) -> String {
    wait_for("the space on the server", || {
        let listed = machines.hub.ok(&["list"]);
        (listed.as_array().unwrap().iter())
            .find(|space| space["name"] == name && space["machine"] == machines.server_id.as_str())
            .and_then(|space| Some(space["id"].as_str()?.to_owned()))
    })
}

#[test]
fn a_start_that_waits_for_a_space_on_another_machine_waits_in_the_pool_until_it_is_done() {
    let machines = machines("machine.max_heavy_agents = 2\n");
    let child = child_on_server(&machines);
    let blocked = Launch {
        blockers: vec![child.clone()],
        ..terminal_launch(&machines, "later", false)
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    settled(&runtime, &machines, blocked, Answers::Nothing);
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
    let placement = placed(&machines, &["--branch", "later", "--add-blocker", &child]);
    assert!(placement["machine"].is_null(), "{placement}");
    launch_over_at(&machines.hub, &child, &machines.server_id);
    machines.hub.ok(&["done", &child]);
    wait_for("the start claimed", || {
        let listed = machines.hub.ok(&["list"]);
        let later = (listed.as_array().unwrap().iter()).find(|space| space["name"] == "later")?;
        (later["pooled"] != true).then_some(())
    });
}

#[test]
fn a_light_start_goes_to_a_machine_without_heavy_agents_which_a_heavy_one_skips() {
    let machines = machines("machine.max_heavy_agents = 0\n");
    let heavy = placed(&machines, &["--branch", "child"]);
    let skipped = heavy["skipped"].as_array().unwrap();
    let server = serde_json::json!({"name": "server", "why": "no_heavy_agents"});
    assert!(skipped.contains(&server), "{heavy}");
    let light = placed(&machines, &["--mode", "chat", "--name", "notes"]);
    assert_eq!(light["machine"], machines.server_id.as_str(), "{light}");
    assert_eq!(light["reason"], "no_heavy_agents", "{light}");
}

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
    // A heavy start would wait in the pool, which asks no placer.
    let light = ["--mode", "chat", "--name"];
    let unplaced = placed(&machines, &[&light[..], &["first"]].concat());
    assert_eq!(unplaced["policy"], "balanced", "{unplaced}");
    assert_eq!(unplaced["unanswered"], "no_placer", "{unplaced}");
    // A placer that is asked but never answers is late, whatever the
    // runner's speed, and its answer comes too late to count.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let app = app(&machines);
    let mut placing = runtime.block_on(Placing::serve(&app)).unwrap();
    // It keeps its registration, which a placer that hangs up would end.
    let asked = runtime.spawn(async move { (placing.next().await, placing) });
    let late = placed(&machines, &[&light[..], &["second"]].concat());
    assert_eq!(late["policy"], "balanced", "{late}");
    assert_eq!(late["unanswered"], "late", "{late}");
    let (asked, _placing) = runtime.block_on(asked).unwrap();
    let asked = asked.unwrap();
    let snapshot = &asked.snapshot;
    assert_eq!(snapshot.machines.len(), 2);
    let server = (snapshot.machines.iter()).find(|machine| machine.id == *machines.server_id);
    let weight = snapshot.request.weight_on(server.unwrap());
    assert_eq!(weight, Ok(Weight::Light));
    let refused = runtime.block_on(answer_placement(&app, asked.number, Placement::default()));
    assert!(refused.is_err(), "{refused:?}");
}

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
    hub_sorted_after_server(&machines);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // One that skips the queue goes to its machine at once, rather than
    // to the pool.
    let launch = Launch {
        here: false,
        now: true,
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
