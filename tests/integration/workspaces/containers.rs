use super::*;
use serde_json::json;

const CONTAINERS: &str = "[containers]\ncompose = 'compose.yaml'\nports = ['db']\n";

fn with_containers(config: &str) -> Fixture {
    let fixture = Fixture::new();
    install_test_script(
        fixture.root.path().join("bin/docker"),
        include_str!("../../fixtures/compose.py"),
    );
    fs::write(fixture.repo.join("compose.yaml"), "services: {}\n").unwrap();
    commit_resource_config(&fixture.repo, config);
    fixture
}

fn compose_events(fixture: &Fixture) -> Vec<Value> {
    let events = fs::read_to_string(fixture.root.path().join("compose-events"));
    (events.unwrap_or_default().lines())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn commands(fixture: &Fixture, project: &Value) -> Vec<String> {
    (compose_events(fixture).into_iter())
        .filter(|event| event["project"] == *project && event["command"] != "ps")
        .map(|event| event["command"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn each_workspace_runs_its_own_project_on_its_reserved_ports() {
    let fixture = with_containers(CONTAINERS);
    let workspace = fixture.add("first");
    fixture.add("second");
    let acquire = |name: &str| {
        let space = fixture.id(name);
        fixture.ok(&["acquire", "containers", "--space", &space, "--reason", "db"])
    };
    let first = acquire("first");
    let second = acquire("second");
    assert_ne!(first["project"], second["project"]);
    assert_eq!(first["state"], "running");
    assert_eq!(first["runtime"], "docker");
    assert_eq!(first["acquirer"]["kind"], "user");

    let port = fixture.ok(&["acquire", "ports/db", "--space", &fixture.id("first")]);
    let ups: Vec<Value> = (compose_events(&fixture).into_iter())
        .filter(|event| event["command"] == "up")
        .collect();
    assert_eq!(ups.len(), 2);
    assert_eq!(ups[0]["project"], first["project"]);
    assert_eq!(
        ups[0]["args"],
        json!(["-f", "compose.yaml", "up", "--detach", "--wait"])
    );
    let path = workspace["path"].clone();
    assert_eq!(
        fs::canonicalize(ups[0]["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(path.as_str().unwrap()).unwrap()
    );
    assert_eq!(
        ups[0]["ports"],
        json!({"SHOAL_PORT_DB": port["port"].to_string()})
    );
    assert_ne!(ups[1]["ports"], ups[0]["ports"]);
    assert_eq!(first["services"][0]["service"], "db");
    assert_eq!(first["services"][0]["ports"][0]["published"], port["port"]);

    assert_eq!(acquire("first")["project"], first["project"]);
    assert_eq!(commands(&fixture, &first["project"]), ["up"]);
}

#[test]
fn release_stops_the_project_and_keeps_its_ports() {
    let fixture = with_containers(CONTAINERS);
    fixture.add("worker");
    let space = fixture.id("worker");
    let started = fixture.ok(&["acquire", "containers", "--space", &space]);
    let port = started["services"][0]["ports"][0]["published"].clone();
    let cleanup = || fixture.section(&space, "cleanup")["reason"]["reason"].clone();
    assert_eq!(cleanup(), "containers");

    fixture.ok(&["release", "containers", "--space", &space]);
    assert_ne!(cleanup(), "containers");
    let listed = fixture.ok(&["leases", "containers", "--space", &space]);
    assert_eq!(listed["projects"][0]["state"], "stopped");
    assert_eq!(commands(&fixture, &started["project"]), ["up", "stop"]);
    let events = compose_events(&fixture);
    let ports = |command: &str| {
        let event = events.iter().find(|event| event["command"] == command);
        event.unwrap()["ports"].clone()
    };
    assert_eq!(ports("stop"), ports("up"));
    let ports = fixture.ok(&["leases", "port", "--space", &space]);
    assert_eq!(ports["reserved"][0]["port"], port);

    let restarted = fixture.ok(&["acquire", "containers", "--space", &space]);
    assert_eq!(restarted["state"], "running");
    assert_eq!(restarted["services"][0]["ports"][0]["published"], port);
}

#[test]
fn containers_that_fail_to_stop_keep_their_ports_in_a_release_of_everything() {
    let fixture = with_containers(
        "[containers]\ncompose = 'compose.yaml'\nports = ['db']\n[resources.devices]\ncapacity = 1\n",
    );
    fixture.add("worker");
    let space = fixture.id("worker");
    fixture.ok(&["acquire", "containers", "--space", &space]);
    fixture.ok(&["acquire", "resources/devices", "--space", &space]);
    let ports = || fixture.ok(&["leases", "port", "--space", &space])["reserved"].clone();
    let reserved = ports();
    fs::write(fixture.root.path().join("compose-fail"), "stop").unwrap();
    let failed = fixture.run(&["release", "--yes", "--space", &space]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let said = printed(&failed).to_string();
    assert!(said.contains("injected stop failure"), "{said}");
    assert!(said.contains("release ports/db"), "{said}");
    assert!(
        said.contains("released resources/devices/default"),
        "{said}"
    );
    assert_eq!(ports(), reserved);

    fs::remove_file(fixture.root.path().join("compose-fail")).unwrap();
    fixture.ok(&["release", "--yes", "--space", &space]);
    assert_eq!(ports(), json!([]));
}

#[test]
fn a_workspaces_running_containers_count_in_its_usage() {
    let fixture = with_containers(CONTAINERS);
    fixture.add("worker");
    let space = fixture.id("worker");
    fixture.ok(&["acquire", "containers", "--space", &space]);
    // The fixture's one container reads as 12.5% of a core and 1.5 GiB,
    // which no process of the workspace adds to without an agent. A sample
    // can measure the workspace's CPU before it reads the container, so wait
    // for the one that holds the container's memory.
    let usage = wait_for("the containers' usage", || {
        let usage = fixture.space(&space)["usage"].clone();
        let read = usage["cpu_percent"].is_number() && usage["memory_bytes"] != 0;
        read.then_some(usage)
    });
    assert_eq!(usage["memory_bytes"], 3 << 29);
    assert_eq!(usage["cpu_percent"], 12.5);
}

#[test]
fn a_failed_start_is_recorded_and_retried_by_the_next_acquire() {
    let fixture = with_containers(CONTAINERS);
    fixture.add("worker");
    let space = fixture.id("worker");
    fs::write(fixture.root.path().join("compose-fail"), "up").unwrap();
    let failed = fixture.run(&["acquire", "containers", "--space", &space]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let listed = fixture.ok(&["leases", "containers", "--space", &space]);
    let project = listed["projects"][0].clone();
    assert_eq!(project["state"], "failed");
    let status_cleanup = fixture.section(&space, "cleanup");
    assert_eq!(status_cleanup["reason"]["reason"], "containers");
    fixture.ok(&["release", "--yes", "--space", &space]);
    assert_eq!(commands(&fixture, &project["project"]), ["up", "stop"]);

    fs::remove_file(fixture.root.path().join("compose-fail")).unwrap();
    let started = fixture.ok(&["acquire", "containers", "--space", &space]);
    assert_eq!(started["state"], "running");
    assert_eq!(started["error"], Value::Null);
}

#[test]
fn the_catalog_names_the_configuration_and_the_runtime() {
    let fixture = with_containers(&format!("{CONTAINERS}start = 'setup'\n"));
    fixture.add("worker");
    let catalog = fixture.ok(&[
        "catalog",
        "containers",
        "--workspace",
        &fixture.id("worker"),
    ]);
    assert_eq!(catalog["compose"], "compose.yaml");
    assert_eq!(catalog["start"], "setup");
    assert_eq!(catalog["runtime"], "docker");
    assert_eq!(catalog.get("unavailable"), None);
}

#[test]
fn a_repository_without_a_compose_file_has_no_containers() {
    let fixture = with_containers("");
    fixture.add("worker");
    let refused = fixture.run(&["acquire", "containers", "--space", &fixture.id("worker")]);
    assert!(!refused.status.success());
    assert!(compose_events(&fixture).is_empty());
}

#[test]
fn an_agents_containers_stop_when_it_exits_and_the_users_keep_running() {
    let fixture = with_containers(CONTAINERS);
    fixture.add("agent");
    fixture.add("user");
    install_test_script(
        fixture.root.path().join("bin/claude"),
        format!(
            "#!/bin/sh\n'{}' acquire containers >\"$HOME/agent-acquired\"\n",
            support::shoal_binary()
        ),
    );
    let user = fixture.ok(&["acquire", "containers", "--space", &fixture.id("user")]);
    let launched = fixture.run(&[
        "start",
        "--in",
        &fixture.id("agent"),
        "--here",
        "--agent",
        "claude",
    ]);
    assert!(launched.status.success(), "{}", printed(&launched));
    let acquired = fs::read_to_string(fixture.root.path().join("agent-acquired")).unwrap();
    let acquired: Value = serde_json::from_str(&acquired).unwrap();
    assert_eq!(acquired["acquirer"]["kind"], "agent");

    let state = |name: &str| {
        let space = fixture.id(name);
        fixture.ok(&["leases", "containers", "--space", &space])["projects"][0]["state"].clone()
    };
    wait_until("the agent's containers stop", || {
        state("agent") == "stopped"
    });
    assert_eq!(commands(&fixture, &acquired["project"]), ["up", "stop"]);
    assert_eq!(state("user"), "running");
    assert_eq!(commands(&fixture, &user["project"]), ["up"]);
}

#[test]
fn removal_takes_the_project_down_with_its_volumes_even_without_its_worktree() {
    let fixture = with_containers(CONTAINERS);
    fixture.add("removed");
    let deleted = fixture.add("deleted");
    let projects: Vec<Value> = ["removed", "deleted"]
        .into_iter()
        .map(|name| {
            let space = fixture.id(name);
            fixture.ok(&["acquire", "containers", "--space", &space])["project"].clone()
        })
        .collect();
    fs::remove_dir_all(deleted["path"].as_str().unwrap()).unwrap();

    fixture.ok(&["rm", "--wait", &fixture.id("removed"), "--yes"]);
    fixture.remove_deleted(&deleted);
    for project in &projects {
        assert_eq!(commands(&fixture, project), ["up", "down"]);
    }
    let downs: Vec<Value> = (compose_events(&fixture).into_iter())
        .filter(|event| event["command"] == "down")
        .collect();
    let down = |project: &Value| {
        let event = downs.iter().find(|event| event["project"] == *project);
        event.unwrap()["args"].clone()
    };
    let removal = ["down", "--volumes", "--remove-orphans"];
    assert_eq!(
        down(&projects[0]),
        json!([&["-f", "compose.yaml"][..], &removal].concat())
    );
    assert_eq!(down(&projects[1]), json!(removal));
}

#[test]
fn a_failed_down_keeps_the_workspace_and_its_project() {
    let fixture = with_containers(CONTAINERS);
    fixture.add("worker");
    let space = fixture.id("worker");
    let project = fixture.ok(&["acquire", "containers", "--space", &space])["project"].clone();
    fs::write(fixture.root.path().join("compose-fail"), "down").unwrap();
    let failed = fixture.run(&["rm", "--wait", &space, "--yes"]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let listed = fixture.ok(&["leases", "containers", "--space", &space]);
    assert_eq!(listed["projects"][0]["project"], project);

    fs::remove_file(fixture.root.path().join("compose-fail")).unwrap();
    fixture.ok(&["rm", "--wait", &space, "--yes"]);
    assert_eq!(commands(&fixture, &project), ["up", "down", "down", "down"]);
}

#[test]
fn a_file_that_no_longer_reads_still_lets_removal_take_the_project_down() {
    let fixture = with_containers(CONTAINERS);
    fixture.add("worker");
    let space = fixture.id("worker");
    let project = fixture.ok(&["acquire", "containers", "--space", &space])["project"].clone();
    fs::write(fixture.root.path().join("compose-fail"), "down with-file").unwrap();
    fixture.ok(&["rm", "--wait", &space, "--yes"]);
    let downs: Vec<Value> = (compose_events(&fixture).into_iter())
        .filter(|event| event["project"] == project && event["command"] == "down")
        .map(|event| event["args"].clone())
        .collect();
    let removal = ["down", "--volumes", "--remove-orphans"];
    let with_file = [&["-f", "compose.yaml"][..], &removal].concat();
    assert_eq!(downs, [json!(with_file), json!(removal)]);
}

const SETUP: &str = "[containers]\ncompose = 'compose.yaml'\nports = ['db']\nstart = 'setup'\n";

#[test]
fn setup_starts_the_project_once_the_workspace_is_ready() {
    let fixture = with_containers(SETUP);
    let workspace = fixture.add("worker");
    assert_eq!(workspace["state"], "ready");
    let space = fixture.id("worker");
    let listed = fixture.ok(&["leases", "containers", "--space", &space]);
    let project = &listed["projects"][0];
    // The stub agent took the project over and stopped it as it ended.
    assert_eq!(project["state"], "stopped", "{listed}");
    assert_eq!(commands(&fixture, &project["project"]), ["up", "stop"]);
    let status = fixture.section(&space, "leases");
    assert_eq!(status["containers"]["project"], project["project"]);
}

#[test]
fn containers_that_do_not_start_fail_setup_until_it_is_retried() {
    let fixture = with_containers(SETUP);
    fs::write(fixture.root.path().join("compose-fail"), "up").unwrap();
    let failed = fixture.run(&support::fixture::stub_start(&[
        fixture.repo.to_str().unwrap(),
        "--branch",
        "worker",
    ]));
    assert!(!failed.status.success(), "{}", printed(&failed));
    let space = fixture.id("worker");
    assert_eq!(fixture.space(&space)["state"], "failed");
    let listed = fixture.ok(&["leases", "containers", "--space", &space]);
    assert_eq!(listed["projects"][0]["state"], "stopped");
    assert_eq!(
        commands(&fixture, &listed["projects"][0]["project"]),
        ["up", "stop"]
    );

    fs::remove_file(fixture.root.path().join("compose-fail")).unwrap();
    fixture.ok(&["setup", &space]);
    assert_eq!(fixture.space(&space)["state"], "ready");
    let listed = fixture.ok(&["leases", "containers", "--space", &space]);
    assert_eq!(listed["projects"][0]["state"], "running");
}

#[test]
fn the_workspaces_agent_takes_over_the_project_setup_started_for_it() {
    let fixture = with_containers(SETUP);
    install_test_script(
        fixture.root.path().join("bin/claude"),
        format!(
            "#!/bin/sh\n'{}' leases containers >\"$HOME/agent-saw\"\n",
            support::shoal_binary()
        ),
    );
    let started = fixture.run(&[
        "start",
        "--wait",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "worker",
        "--agent",
        "claude",
        "--here",
    ]);
    assert!(started.status.success(), "{}", printed(&started));
    let saw = fs::read_to_string(fixture.root.path().join("agent-saw")).unwrap();
    let saw: Value = serde_json::from_str(&saw).unwrap();
    let project = &saw["projects"][0];
    assert_eq!(project["state"], "running");
    assert_eq!(project["acquirer"]["kind"], "agent");

    let space = fixture.id("worker");
    let state =
        || fixture.ok(&["leases", "containers", "--space", &space])["projects"][0]["state"].clone();
    wait_until("the agent's containers stop", || state() == "stopped");
    let again = fixture.run(&["start", "--in", &space, "--here", "--agent", "claude"]);
    assert!(again.status.success(), "{}", printed(&again));
    wait_until("the agent's containers stop again", || state() == "stopped");
    assert_eq!(
        commands(&fixture, &project["project"]),
        ["up", "stop", "up", "stop"]
    );
}

#[test]
fn a_retried_setup_leaves_the_project_to_the_agent_that_waited_for_it() {
    let fixture = with_containers(SETUP);
    install_test_script(
        fixture.root.path().join("bin/claude"),
        format!(
            "#!/bin/sh\n'{}' leases containers >\"$HOME/agent-saw.tmp\"\nmv \"$HOME/agent-saw.tmp\" \"$HOME/agent-saw\"\n",
            support::shoal_binary()
        ),
    );
    fs::write(fixture.root.path().join("compose-fail"), "up").unwrap();
    let failed = fixture.run(&[
        "start",
        "--wait",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "worker",
        "--agent",
        "claude",
    ]);
    assert!(!failed.status.success(), "{}", printed(&failed));

    fs::remove_file(fixture.root.path().join("compose-fail")).unwrap();
    fixture.ok(&["setup", &fixture.id("worker")]);
    let saw = wait_for("the waiting agent to start", || {
        fs::read_to_string(fixture.root.path().join("agent-saw")).ok()
    });
    let saw: Value = serde_json::from_str(&saw).unwrap();
    assert_eq!(saw["projects"][0]["acquirer"]["kind"], "agent");
}
