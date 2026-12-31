use std::{fs, os::unix::fs::PermissionsExt as _, path::Path, process::Stdio};

use serde_json::Value;

use super::{
    directory::{give_origin, hub_machine, join, registered_with_origin, workspace},
    routing::{ready_at, scope_of},
    support::{
        self as support,
        fixture::{Base, home},
        git, git_with_identity, install_test_script, printed,
        prompt::{self, AnswerOptions},
        wait::wait_for,
        zmx,
    },
};

const AGENT: &str = "[agents.profiles.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

struct Machines {
    hub: Base,
    origin: String,
    laptop: Base,
    laptop_id: String,
    coordinator: String,
}

fn machines() -> Machines {
    machines_with(("", &[]), "")
}

fn machines_with((hub, files): (&str, &[(&str, &str)]), laptop: &str) -> Machines {
    let laptop = Base::start(home(), &format!("{AGENT}{laptop}"), "notes", &[]);
    machines_joining((hub, files), laptop)
}

fn machines_joining((hub, files): (&str, &[(&str, &str)]), laptop: Base) -> Machines {
    let config = format!("[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n{hub}");
    let hub = Base::start(home(), &config, "app", files);
    let origin = give_origin(&hub);
    join_with_coordinator(hub, laptop, origin)
}

fn join_with_coordinator(hub: Base, laptop: Base, origin: String) -> Machines {
    let laptop_id = join(&laptop, &hub, "laptop");
    let coordinator = workspace(&hub, "coordinator");
    ready_at(&laptop, &coordinator, &hub_machine(&hub));
    Machines {
        hub,
        origin,
        laptop,
        laptop_id,
        coordinator,
    }
}

fn start_in_coordinator(machines: &Machines, args: &[&str]) -> std::process::Output {
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut command = machines.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    command.args(["start", "--machine", "laptop", "--agent", "pi", "--json"]);
    machines.hub.output(command.args(args))
}

fn on_laptop(machines: &Machines, name: &str, kind: &str) -> Value {
    let list = match kind {
        "chat" => &["list", "--no-worktree"][..],
        _ => &["list"][..],
    };
    wait_for("the space on the laptop", || {
        let listed = machines.hub.ok(list);
        (listed.as_array().unwrap().iter())
            .find(|space| space["name"] == name && space["machine"] == machines.laptop_id.as_str())
            .cloned()
    })
}

fn on_hub(machines: &Machines, name: &str, kind: &str) -> Value {
    let hub = hub_machine(&machines.hub);
    let list = match kind {
        "chat" => &["list", "--no-worktree"][..],
        _ => &["list"][..],
    };
    wait_for("the space on the hub", || {
        let listed = machines.laptop.ok(list);
        (listed.as_array().unwrap().iter())
            .find(|space| space["name"] == name && space["machine"] == hub.as_str())
            .cloned()
    })
}

fn registered_here(machine: &Base) -> Vec<Value> {
    let repositories = machine.ok(&["repo", "ls"]);
    (repositories.as_array().unwrap().iter())
        .filter(|repository| repository["id"].is_string())
        .cloned()
        .collect()
}

fn workspace_of(machine: &Base, repository: &str, name: &str) -> String {
    machine.started(&[repository, "--branch", name]);
    machine.id(name)
}

fn prepared_on_laptop(machines: &Machines, id: &str) -> Value {
    wait_for("the child's preparation", || {
        let status = machines.laptop.space(id);
        (status["state"] != "preparing").then_some(status)
    })
}

#[test]
fn a_space_starts_a_child_workspace_on_another_machine_that_clones_its_repository() {
    let machines = machines();
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let started = start_in_coordinator(&machines, &[&repo, "--branch", "child"]);
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_laptop(&machines, "child", "workspace");
    assert_eq!(child["parent"], machines.coordinator.as_str(), "{child}");
    let repositories = registered_here(&machines.laptop);
    assert_eq!(repositories.len(), 2, "{repositories:?}");
}

#[test]
fn a_space_started_on_another_machine_and_its_parent_name_each_other() {
    let machines = machines();
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let started = start_in_coordinator(&machines, &[&repo, "--branch", "child"]);
    assert!(started.status.success(), "{}", printed(&started));
    let mut shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let space = shown.next().unwrap().unwrap();
    assert_eq!(
        space["parent"]["id"],
        machines.coordinator.as_str(),
        "{space}"
    );
    let child = space["id"].as_str().unwrap();
    let overview = machines.laptop.overview(child);
    let parent = &overview["fields"]["parent"]["id"];
    assert_eq!(parent, machines.coordinator.as_str(), "{overview}");
    let below = format!("s{}/s", machines.hub.space(&machines.coordinator)["number"]);
    let children = machines.hub.ok(&["status", &below]);
    let selector = format!("s{}", space["number"]);
    let lines = children["lines"].as_array().cloned().unwrap_or_default();
    assert!(
        lines
            .iter()
            .any(|line| line["selector"] == selector.as_str()),
        "{children}"
    );
    let log = machines.laptop.run(&["--json", "log", child]);
    let entries: Vec<Value> = (String::from_utf8_lossy(&log.stdout).lines())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let created = (entries.iter()).find(|entry| entry["kind"] == "created");
    let parent = created.map(|created| &created["parent"]);
    assert_eq!(
        parent.map(|parent| (&parent["id"], &parent["name"])),
        Some((
            &Value::from(machines.coordinator.as_str()),
            &Value::from("coordinator")
        )),
        "{}",
        printed(&log)
    );
}

#[test]
fn a_start_on_another_machine_waits_for_the_preparation_there() {
    let machines = machines();
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let started = start_in_coordinator(&machines, &[&repo, "--branch", "child", "--wait"]);
    assert!(started.status.success(), "{}", printed(&started));
    let mut shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let workspace = shown.next().unwrap().unwrap();
    assert_eq!(workspace["state"], "ready", "{}", printed(&started));
}

#[test]
fn a_held_start_on_another_machine_prepares_there_once_its_blocker_is_done() {
    let machines = machines();
    machines.laptop.ok(&["repo", "add", &machines.origin]);
    let blocker = workspace_of(&machines.laptop, "origin", "blocker");
    ready_at(&machines.hub, &blocker, &machines.laptop_id);
    let repo = machines.hub.repo.to_str().unwrap();
    let args = [repo, "--branch", "child", "--add-blocker", blocker.as_str()];
    let started = start_in_coordinator(&machines, &args);
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_laptop(&machines, "child", "workspace");
    let child = child["id"].as_str().unwrap();
    let held = machines.laptop.space(child);
    let waits = &held["preparation_waits"]["for"];
    assert_eq!(waits, "blockers", "{held}");
    machines.laptop.ok(&["done", &blocker]);
    let status = prepared_on_laptop(&machines, child);
    assert_eq!(status["state"], "ready", "{status}");
}

fn machines_with_issue() -> Machines {
    let hub = super::directory::machine(true, "app");
    let laptop = Base::start(home(), AGENT, "app", &[]);
    let origin = "git@github.com:team/app.git";
    for machine in [&hub, &laptop] {
        git(&machine.repo, &["remote", "add", "origin", origin]);
        git(&machine.repo, &["remote", "set-head", "origin", "main"]);
        support::forge::respond(
            machine.root.path(),
            &serde_json::json!({
                "GET repos/team/app/issues/7": {"body": {
                    "number": 7, "title": "Fix uploads", "state": "open", "body": ""
                }},
                "GET repos/team/app/issues/7/comments?per_page=100&page=1": {"body": []},
                "GET repos/team/app/issues/7/dependencies/blocked_by?per_page=100&page=1": {"body": []}
            }),
        );
    }
    join_with_coordinator(hub, laptop, origin.to_owned())
}

#[test]
fn a_coordinator_reads_a_blocked_remote_childs_issue_before_worktree_creation() {
    let machines = machines_with_issue();
    let blocker = workspace(&machines.laptop, "blocker");
    ready_at(&machines.hub, &blocker, &machines.laptop_id);
    let repo = machines.hub.repo.to_str().unwrap();
    let started = start_in_coordinator(
        &machines,
        &[
            repo,
            "--branch",
            "uploads",
            "--issue",
            "7",
            "--add-blocker",
            &blocker,
        ],
    );
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_laptop(&machines, "Fix uploads", "workspace");
    let id = child["id"].as_str().unwrap();
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut command = machines.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", token);
    let issues = format!("s{}/i", child["number"]);
    let status = machines.hub.ok_from(&mut command, &["status", &issues]);
    let issue = &status["lines"][0];
    assert_eq!(issue["line"]["state"], "open", "{status}");
    assert_eq!(issue["line"]["title"], "Fix uploads", "{status}");
    let local = machines.laptop.ok(&["status", &issues]);
    assert_eq!(local["lines"][0]["line"], issue["line"], "{local}");
    let workspace = machines.laptop.space(id);
    let workspace = &workspace;
    assert_eq!(
        workspace["preparation_waits"]["for"], "blockers",
        "{workspace}"
    );
    let path = Path::new(workspace["path"].as_str().unwrap());
    assert!(!path.try_exists().unwrap(), "{path:?}");
}

#[test]
fn a_start_on_another_machine_here_attaches_this_terminal_to_its_agent_there() {
    let machines = machines();
    let laptop = machines.laptop.root.path();
    install_test_script(laptop.join("bin/zmx"), zmx::terminal_zmx());
    crate::support::zmx::prepare_ownership_lock(laptop);
    fs::write(laptop.join("zmx-keep-sessions"), "").unwrap();
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let mut command = machines.hub.command();
    let args = ["start", "--machine", "laptop", "--agent", "pi", &repo];
    command.args(args).args(["--branch", "child", "--here"]);
    let options = AnswerOptions {
        controlling_terminal: true,
        kill_on_timeout: true,
        terminal_stdout: true,
    };
    let (output, transcript) = prompt::answer(&mut command, "", options);
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let calls = fs::read_to_string(laptop.join("zmx-calls")).unwrap();
    assert!(calls.contains(r#"["attach", "#), "{calls}");
}

const FORKING_CLAUDE: &str = "[agents.profiles.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n";

fn forking_agent(shoal: &str, start: &str) -> String {
    format!(
        "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/forked.tmp\"; mv \"$HOME/forked.tmp\" \"$HOME/forked\"; exit 0; fi\n\
         mkdir -p \"$HOME/.claude/projects/p\"\n\
         printf '{{\"type\":\"user\"}}\\n' > \"$HOME/.claude/projects/p/parent-session.jsonl\"\n\
         printf '{{\"session_id\":\"parent-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
         '{shoal}' --json start --machine laptop {start} > \"$HOME/split.json\" 2> \"$HOME/split.err\"\n"
    )
}

fn forked_on_laptop(start: impl FnOnce(&Machines) -> String) -> (Machines, String) {
    // The laptop puts the carried session where its Claude Code looks.
    let config = (
        &*format!("{AGENT}{FORKING_CLAUDE}"),
        &[("SHOAL_DEV_USER_FILES", "1")][..],
    );
    let laptop = Base::start_with_env(home(), config, "notes", &[]);
    let machines = machines_joining((FORKING_CLAUDE, &[]), laptop);
    let (hub, laptop) = (machines.hub.root.path(), machines.laptop.root.path());
    let start = start(&machines);
    for home in [hub, laptop] {
        let agent = forking_agent(support::shoal_binary(), &start);
        fs::write(home.join("agent.sh"), agent).unwrap();
    }
    install_test_script(laptop.join("bin/zmx"), zmx::terminal_zmx());
    crate::support::zmx::prepare_ownership_lock(laptop);
    fs::write(laptop.join("zmx-keep-sessions"), "").unwrap();
    let mut command = machines.hub.command();
    let args = [
        "start",
        "--in",
        &machines.coordinator,
        "--here",
        "--agent",
        "claude",
    ];
    let output = machines.hub.output(command.args(args).stdin(Stdio::null()));
    let split = || fs::read_to_string(hub.join("split.err")).unwrap_or_default();
    assert!(output.status.success(), "{}{}", printed(&output), split());
    let forked = wait_for("the forked agent's start", || {
        let split = fs::read_to_string(hub.join("split.err")).unwrap_or_default();
        assert!(!split.contains("\"error\""), "{split}");
        fs::read_to_string(laptop.join("forked")).ok()
    });
    assert!(
        forked.contains("--resume\0parent-session\0--fork-session"),
        "{forked}"
    );
    let transcript = laptop.join(".claude/projects/p/parent-session.jsonl");
    let carried = fs::read_to_string(transcript).unwrap();
    assert_eq!(carried, "{\"type\":\"user\"}\n");
    (machines, forked)
}

#[test]
fn a_start_on_another_machine_forks_a_session_only_this_machine_keeps() {
    let (_, forked) = forked_on_laptop(|machines| {
        let repo = machines.hub.repo.to_str().unwrap();
        format!("'{repo}' --branch child --fork --prompt 'Take the child part'")
    });
    assert!(
        forked.contains("Take the child part\n\nImplement this"),
        "{forked}"
    );
}

#[test]
fn a_copy_on_another_machine_forks_the_copied_workspace_s_agent() {
    let (machines, _) = forked_on_laptop(|machines| {
        let token = scope_of(&machines.hub, &machines.coordinator);
        let mut create = machines.hub.command();
        create.env("SHOAL_SCOPE_TOKEN", &token);
        let (here, repo) = (hub_machine(&machines.hub), machines.hub.repo.clone());
        let kid = [
            repo.to_str().unwrap(),
            "--branch",
            "kid",
            "--machine",
            &here,
        ];
        let created = (machines.hub).output(create.args(support::fixture::stub_start(&kid)));
        assert!(created.status.success(), "{}", printed(&created));
        // The laptop decides the start, by the hub's directory, which
        // learns that the child is ready after the hub's own state does.
        let kid = machines.hub.id("kid");
        ready_at(&machines.laptop, &kid, &hub_machine(&machines.hub));
        format!("--copy --fork --parent {kid} --prompt 'Take a copy'")
    });
    let listed = machines.laptop.ok(&["list"]);
    let copied = (listed.as_array().unwrap().iter())
        .any(|space| space["machine"].is_null() && space["branch"] == "coordinator-copy");
    assert!(copied, "{listed}");
}

#[test]
fn a_start_on_another_machine_copies_a_workspace_s_unsaved_files_there() {
    let machines = machines();
    let status = machines.hub.space(&machines.coordinator);
    let source = Path::new(status["path"].as_str().unwrap()).to_owned();
    fs::write(source.join("committed.txt"), "committed\n").unwrap();
    git(&source, &["add", "committed.txt"]);
    git_with_identity(&source, &["commit", "-q", "-m", "Local"]);
    let head = git(&source, &["rev-parse", "HEAD"]);
    fs::write(source.join("committed.txt"), "changed\n").unwrap();
    fs::write(source.join("untracked.txt"), "new\n").unwrap();
    let args = [
        "start",
        "--machine",
        "laptop",
        "--copy",
        &machines.coordinator,
    ];
    let rest = ["--agent", "pi", "--wait", "--json"];
    let started = machines.hub.run(&[&args[..], &rest[..]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let mut shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let copy = shown.next().unwrap().unwrap();
    assert_eq!(copy["state"], "ready", "{}", printed(&started));
    let path = Path::new(copy["path"].as_str().unwrap());
    assert_eq!(git(path, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read_to_string(path.join("committed.txt")).unwrap(),
        "changed\n"
    );
    assert_eq!(
        fs::read_to_string(path.join("untracked.txt")).unwrap(),
        "new\n"
    );
    let unsaved = git(path, &["status", "--porcelain"]);
    assert!(unsaved.contains(" M committed.txt"), "{unsaved}");
    assert!(unsaved.contains("?? untracked.txt"), "{unsaved}");
    let again = machines.hub.run(&[&args[..], &rest[..]].concat());
    assert!(again.status.success(), "{}", printed(&again));
    let mut shown = serde_json::Deserializer::from_slice(&again.stdout).into_iter::<Value>();
    let second = shown.next().unwrap().unwrap();
    assert_ne!(second["branch"], copy["branch"], "{}", printed(&again));
    let path = Path::new(second["path"].as_str().unwrap());
    assert_eq!(git(path, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read_to_string(path.join("untracked.txt")).unwrap(),
        "new\n"
    );
}

#[test]
fn a_start_on_another_machine_copies_a_workspace_without_unsaved_files() {
    let machines = machines();
    let args = [
        "start",
        "--machine",
        "laptop",
        "--copy",
        &machines.coordinator,
    ];
    let rest = ["--agent", "pi", "--wait", "--json"];
    let started = machines.hub.run(&[&args[..], &rest[..]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let mut shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let copy = shown.next().unwrap().unwrap();
    assert_eq!(copy["state"], "ready", "{}", printed(&started));
}

#[test]
fn a_space_copies_to_another_machine_only_what_it_copies_here() {
    let machines = machines();
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut create = machines.hub.command();
    create.env("SHOAL_SCOPE_TOKEN", &token);
    let (here, repo) = (hub_machine(&machines.hub), machines.hub.repo.clone());
    let kid = [
        repo.to_str().unwrap(),
        "--branch",
        "kid",
        "--machine",
        &here,
        "--json",
    ];
    let created = (machines.hub).output(create.args(support::fixture::stub_start(&kid)));
    assert!(created.status.success(), "{}", printed(&created));
    let kid = machines.hub.id("kid");
    machines.hub.ok(&["rm", &kid, "--yes", "--wait"]);
    let launch = serde_json::json!({"launch": {"launch": {
        "machine": "laptop", "agent": "pi", "copy": {"space": kid}, "checkpoint": 1,
    }}});
    let refused = machines.hub.request_as(launch, Some(&token));
    assert_eq!(refused["type"], "error", "{refused}");
    let listed = machines.laptop.ok(&["list"]);
    let there = (listed.as_array().unwrap().iter()).any(|space| space["machine"].is_null());
    assert!(!there, "{listed}");
}

#[test]
fn a_space_starts_a_child_chat_on_another_machine() {
    let machines = machines();
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let started = start_in_coordinator(&machines, &[&repo, "--mode", "chat", "--name", "talk"]);
    assert!(started.status.success(), "{}", printed(&started));
    let chat = on_laptop(&machines, "talk", "chat");
    assert_eq!(chat["parent"], machines.coordinator.as_str(), "{chat}");
}

#[test]
fn a_start_on_another_machine_takes_a_mode_only_that_machine_defines() {
    let machines = machines_with(("", &[]), "[modes.remote]\nworktree = false\n");
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let started = start_in_coordinator(&machines, &[&repo, "--mode", "remote", "--name", "talk"]);
    assert!(started.status.success(), "{}", printed(&started));
    let chat = on_laptop(&machines, "talk", "chat");
    assert_eq!(chat["parent"], machines.coordinator.as_str(), "{chat}");
}

#[test]
fn a_first_start_on_another_machine_takes_a_mode_its_repository_defines() {
    let tracked = [(".shoal.toml", "[modes.remote]\nworktree = false\n")];
    let machines = machines_with(("", &tracked), "");
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let started = start_in_coordinator(&machines, &[&repo, "--mode", "remote", "--name", "talk"]);
    assert!(started.status.success(), "{}", printed(&started));
    let chat = on_laptop(&machines, "talk", "chat");
    assert_eq!(chat["parent"], machines.coordinator.as_str(), "{chat}");
}

#[test]
fn a_start_on_another_machine_carries_a_base_only_this_machine_has() {
    let machines = machines();
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let tree = ["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "local"];
    let commit = git_with_identity(&machines.hub.repo, &tree);
    let commit = commit.trim();
    git(&machines.hub.repo, &["branch", "unpushed", commit]);
    let started = start_in_coordinator(&machines, &[&repo, "--branch", "x", "--base", "unpushed"]);
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_laptop(&machines, "x", "workspace");
    let status = prepared_on_laptop(&machines, child["id"].as_str().unwrap());
    assert_eq!(status["state"], "ready", "{status}");
    let base = &status["checkout"]["base"]["commit"];
    assert_eq!(base, commit, "{status}");
    let path = std::path::Path::new(status["path"].as_str().unwrap());
    wait_for("the carried ref's removal", || {
        let carried = git(path, &["for-each-ref", "refs/shoal/carried/"]);
        carried.trim().is_empty().then_some(())
    });
}

#[test]
fn a_start_on_another_machine_refuses_a_repository_this_machine_has_not_registered() {
    let machines = machines();
    let started = start_in_coordinator(&machines, &["--repo", "typo", "--branch", "x"]);
    assert!(!started.status.success(), "{}", printed(&started));
    let listed = machines.laptop.ok(&["list"]);
    let started = (listed.as_array().unwrap().iter()).any(|space| space["name"] == "x");
    assert!(!started, "{listed}");
}

#[test]
fn a_start_on_another_machine_bases_on_a_pushed_commit_its_clone_never_fetched() {
    let machines = machines();
    let clone = machines.laptop.root.path().join("single");
    let single = ["clone", "-q", "--single-branch", &machines.origin];
    git(
        machines.laptop.root.path(),
        &[&single[..], &[clone.to_str().unwrap()]].concat(),
    );
    machines
        .laptop
        .ok(&["repo", "add", clone.to_str().unwrap()]);
    let tree = ["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "later"];
    let commit = git_with_identity(&machines.hub.repo, &tree);
    let commit = commit.trim();
    git(
        &machines.hub.repo,
        &[
            "push",
            "-q",
            "origin",
            &format!("{commit}:refs/heads/later"),
        ],
    );
    git(&machines.hub.repo, &["fetch", "-q", "origin"]);
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let started = start_in_coordinator(&machines, &[&repo, "--branch", "x", "--base", commit]);
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_laptop(&machines, "x", "workspace");
    let status = prepared_on_laptop(&machines, child["id"].as_str().unwrap());
    assert_eq!(status["state"], "ready", "{status}");
}

#[test]
fn the_user_starts_a_space_below_another_machine_s_space_there() {
    let machines = machines();
    machines.laptop.ok(&["repo", "add", &machines.origin]);
    let there = workspace_of(&machines.laptop, "origin", "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    let repo = machines.hub.repo.to_str().unwrap().to_owned();
    let args = [
        "start",
        &repo,
        "--machine",
        "laptop",
        "--parent",
        &there,
        "--branch",
        "child",
    ];
    let started = machines
        .hub
        .run(&[&args[..], &["--agent", "pi", "--json"]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_laptop(&machines, "child", "workspace");
    assert_eq!(child["parent"], there.as_str(), "{child}");
}

#[test]
fn a_start_below_another_machine_s_space_leaves_a_repository_it_lacks_to_that_machine() {
    let machines = machines();
    give_origin(&machines.laptop);
    let notes = machines.laptop.repo.to_str().unwrap().to_owned();
    let there = workspace_of(&machines.laptop, &notes, "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    let args = ["start", "--machine", "laptop", "--parent", &there];
    let mut command = machines.hub.command();
    command.current_dir(&machines.hub.repo);
    let rest = ["--branch", "child", "--agent", "pi", "--json"];
    let started = machines
        .hub
        .output(command.args([&args[..], &rest[..]].concat()));
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_laptop(&machines, "child", "workspace");
    assert_eq!(child["parent"], there.as_str(), "{child}");
}

#[test]
fn a_space_carries_nothing_for_a_start_in_another_repository_than_its_own() {
    let machines = machines();
    let root = machines.hub.root.path();
    let other = root.join("other");
    git(root, &["init", "-q", "-b", "main", other.to_str().unwrap()]);
    git_with_identity(&other, &["commit", "-q", "--allow-empty", "-m", "first"]);
    git(root, &["init", "-q", "--bare", "-b", "main", "other.git"]);
    let origin = format!("file://{}", root.join("other.git").display());
    git(&other, &["remote", "add", "origin", &origin]);
    git(&other, &["push", "-q", "-u", "origin", "main"]);
    git(&other, &["remote", "set-head", "origin", "main"]);
    let tree = ["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "local"];
    let commit = git_with_identity(&other, &tree);
    git(&other, &["branch", "unpushed", commit.trim()]);
    machines.hub.ok(&["repo", "add", other.to_str().unwrap()]);
    let repo = other.to_str().unwrap();
    let args = ["--repo", repo, "--branch", "x", "--base", "unpushed"];
    let started = start_in_coordinator(&machines, &args);
    assert!(!started.status.success(), "{}", printed(&started));
    let repositories = registered_here(&machines.laptop);
    assert_eq!(repositories.len(), 1, "{repositories:?}");
}

#[test]
fn a_start_on_a_terminal_below_another_machine_s_space_takes_that_space_s_repository() {
    let machines = machines();
    give_origin(&machines.laptop);
    let notes = machines.laptop.repo.to_str().unwrap().to_owned();
    let there = workspace_of(&machines.laptop, &notes, "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    let mut command = machines.hub.command();
    command.current_dir(&machines.hub.repo);
    let args = ["start", "--machine", "laptop", "--parent", &there];
    // A coordinate chat, which sets no focus, keeps a task in the background
    // there, so the terminal returns.
    let rest = [
        "--mode",
        "coordinate",
        "--name",
        "talk",
        "--agent",
        "pi",
        "--",
        "talk",
    ];
    command.args([&args[..], &rest[..]].concat());
    let (started, transcript) = prompt::answer(&mut command, "", AnswerOptions::default());
    assert!(
        started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    let chat = on_laptop(&machines, "talk", "chat");
    assert_eq!(chat["parent"], there.as_str(), "{chat}");
}

#[test]
fn a_start_below_another_machine_s_space_clones_its_repository_where_it_starts() {
    let machines = machines_with((AGENT, &[]), "");
    give_origin(&machines.laptop);
    let notes = machines.laptop.repo.to_str().unwrap().to_owned();
    let there = workspace_of(&machines.laptop, &notes, "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    let hub = hub_machine(&machines.hub);
    let args = [
        "start",
        "--machine",
        &hub,
        "--parent",
        &there,
        "--branch",
        "child",
    ];
    let started = (machines.hub).run(&[&args[..], &["--agent", "pi", "--json"]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_hub(&machines, "child", "workspace");
    assert_eq!(child["parent"], there.as_str(), "{child}");
    let repositories = registered_here(&machines.hub);
    assert_eq!(repositories.len(), 2, "{repositories:?}");
}

#[test]
fn a_first_start_below_another_machine_s_space_takes_a_mode_its_repository_defines() {
    let machines = machines_with((AGENT, &[]), "");
    let notes = &machines.laptop.repo;
    fs::write(notes.join(".shoal.toml"), "[modes.custom]\n").unwrap();
    git(notes, &["add", ".shoal.toml"]);
    git_with_identity(notes, &["commit", "-q", "-m", "Add a mode"]);
    give_origin(&machines.laptop);
    let there = workspace_of(&machines.laptop, notes.to_str().unwrap(), "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    let hub = hub_machine(&machines.hub);
    let args = [
        "start",
        "--machine",
        &hub,
        "--parent",
        &there,
        "--mode",
        "custom",
        "--branch",
        "child",
    ];
    let started = (machines.hub).run(&[&args[..], &["--agent", "pi", "--json"]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let child = on_hub(&machines, "child", "workspace");
    assert_eq!(child["parent"], there.as_str(), "{child}");
}

#[test]
fn a_first_chat_below_another_machine_s_space_takes_an_agent_its_repository_defines() {
    let machines = machines_with(("", &[]), "");
    let notes = &machines.laptop.repo;
    let agent = "[agents.profiles.tracked]\ncommand = ['sh', '-c', 'exec sleep 600']\n";
    fs::write(notes.join(".shoal.toml"), agent).unwrap();
    git(notes, &["add", ".shoal.toml"]);
    git_with_identity(notes, &["commit", "-q", "-m", "Add an agent"]);
    give_origin(&machines.laptop);
    let there = workspace_of(&machines.laptop, notes.to_str().unwrap(), "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    let hub = hub_machine(&machines.hub);
    let args = [
        "start",
        "--machine",
        &hub,
        "--parent",
        &there,
        "--mode",
        "chat",
        "--name",
        "talk",
    ];
    let rest = ["--agent", "tracked", "--json"];
    let started = (machines.hub).run(&[&args[..], &rest[..]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let chat = on_hub(&machines, "talk", "chat");
    assert_eq!(chat["parent"], there.as_str(), "{chat}");
}

#[test]
fn a_space_cannot_clone_the_repository_of_a_space_outside_its_scope() {
    let machines = machines_with((AGENT, &[]), "");
    give_origin(&machines.laptop);
    let notes = machines.laptop.repo.to_str().unwrap().to_owned();
    let there = workspace_of(&machines.laptop, &notes, "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    let token = scope_of(&machines.hub, &machines.coordinator);
    let mut command = machines.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let args = [
        "start", "--parent", &there, "--branch", "child", "--agent", "pi", "--json",
    ];
    let started = machines.hub.output(command.args(args));
    assert!(!started.status.success(), "{}", printed(&started));
    let repositories = registered_here(&machines.hub);
    assert_eq!(repositories.len(), 1, "{repositories:?}");
}

fn laptop_space(machines: &Machines, tracked: Option<&str>) -> String {
    let notes = &machines.laptop.repo;
    if let Some(tracked) = tracked {
        fs::write(notes.join(".shoal.toml"), tracked).unwrap();
        git(notes, &["add", ".shoal.toml"]);
        git_with_identity(notes, &["commit", "-q", "-m", "Track a config"]);
    }
    give_origin(&machines.laptop);
    let there = workspace_of(&machines.laptop, notes.to_str().unwrap(), "there");
    ready_at(&machines.hub, &there, &machines.laptop_id);
    there
}

fn start_on_terminal(
    machines: &Machines,
    args: &[&str],
    picked: &str,
) -> (std::process::Output, String, std::path::PathBuf) {
    start_on_terminal_in(machines, None, args, picked)
}

fn start_on_terminal_in(
    machines: &Machines,
    dir: Option<&Path>,
    args: &[&str],
    picked: &str,
) -> (std::process::Output, String, std::path::PathBuf) {
    let (bin, rows) = (
        machines.hub.root.path().join("bin"),
        machines.hub.root.path().join("rows"),
    );
    fake_fzf(&bin, &rows);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut command = machines.hub.command();
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    command.env("PATH", path).env("SHOAL_TEST_PICK_ID", picked);
    command.arg("start").args(args);
    let options = AnswerOptions {
        controlling_terminal: true,
        ..AnswerOptions::default()
    };
    let (output, transcript) = prompt::answer(&mut command, "", options);
    (output, transcript, rows)
}

fn fake_fzf(bin: &Path, rows: &Path) {
    fs::create_dir_all(bin).unwrap();
    let fzf = bin.join("fzf");
    let script = format!(
        "#!/bin/sh\ncat > '{}'\ncase \"$*\" in *--expect=*) printf '\\n';; esac\nawk -F '\\t' -v id=\"$SHOAL_TEST_PICK_ID\" '$1 == id || $2 == id {{ print }}' '{}'\n",
        rows.display(),
        rows.display()
    );
    fs::write(&fzf, script).unwrap();
    fs::set_permissions(&fzf, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_start_on_a_terminal_below_another_machine_s_space_picks_among_its_machine_s_modes() {
    let machines = machines_with(("", &[]), "[modes.remote]\n");
    let there = laptop_space(&machines, None);
    let args = [
        "--machine",
        "laptop",
        "--parent",
        &there,
        "--branch",
        "child",
        "--agent",
        "pi",
        // A task keeps the agent in the background there, so the terminal
        // returns.
        "--",
        "work",
    ];
    let (started, transcript, rows) = start_on_terminal(&machines, &args, "remote");
    assert!(
        started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    let listed = fs::read_to_string(&rows).unwrap_or_default();
    assert!(listed.contains("remote"), "{listed}");
    let child = on_laptop(&machines, "child", "workspace");
    assert_eq!(child["parent"], there.as_str(), "{child}");
}

#[test]
fn a_start_on_a_terminal_below_another_machine_s_space_refuses_its_arguments_before_a_picker() {
    let machines = machines_with(("", &[]), "[modes.remote]\n");
    let there = laptop_space(&machines, None);
    let args = [
        "--machine",
        "laptop",
        "--parent",
        &there,
        "--branch",
        "bad..name",
    ];
    let (started, transcript, rows) = start_on_terminal(
        &machines,
        &[&args[..], &["--agent", "pi"]].concat(),
        "remote",
    );
    assert!(
        !started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    assert!(!rows.exists(), "{transcript}");
}

#[test]
fn a_start_on_a_terminal_below_another_machine_s_space_refuses_an_unknown_agent_before_a_picker() {
    // The hub has two modes of a workspace, so a picker would open.
    let machines = machines_with(("[modes.other]\n", &[]), "");
    let there = laptop_space(&machines, None);
    let args = [
        "--parent", &there, "--branch", "child", "--agent", "missing",
    ];
    let (started, transcript, rows) = start_on_terminal(&machines, &args, "other");
    assert!(
        !started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    assert!(!rows.exists(), "{transcript}");
}

#[test]
fn a_start_on_a_terminal_below_another_machine_s_space_picks_its_agent() {
    // Two agents and no default, so the terminal picks one, which runs in
    // it and exits at once.
    let agents = "[agents.profiles.quick]\ncommand = ['true']\n[agents.profiles.other]\ncommand = ['true']\n";
    let machines = machines_with((agents, &[]), "");
    let there = laptop_space(&machines, None);
    let hub = hub_machine(&machines.hub);
    let args = ["--machine", &hub, "--parent", &there, "--branch", "child"];
    let (started, transcript, rows) = start_on_terminal(&machines, &args, "quick");
    assert!(
        started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    let listed = fs::read_to_string(&rows).unwrap_or_default();
    assert!(listed.contains("other"), "{listed}");
    let child = on_hub(&machines, "child", "workspace");
    assert_eq!(child["parent"], there.as_str(), "{child}");
}

#[test]
fn a_start_on_a_terminal_below_another_machine_s_space_refuses_an_unknown_blocker_before_a_picker()
{
    // The hub has two modes of a workspace, so a picker would open.
    let machines = machines_with((&format!("{AGENT}[modes.other]\n"), &[]), "");
    let there = laptop_space(&machines, None);
    let args = ["--parent", &there, "--branch", "child", "--agent", "pi"];
    let blocker = ["--add-blocker", "00000000-0000-0000-0000-000000000000"];
    let (started, transcript, rows) =
        start_on_terminal(&machines, &[&args[..], &blocker[..]].concat(), "other");
    assert!(
        !started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    assert!(!rows.exists(), "{transcript}");
}

#[test]
fn a_start_below_another_machine_s_space_with_an_unknown_agent_clones_nothing() {
    let machines = machines_with((AGENT, &[]), "");
    let there = laptop_space(&machines, None);
    let args = [
        "start", "--parent", &there, "--branch", "child", "--agent", "missing", "--json",
    ];
    let started = machines.hub.run(&args);
    assert!(!started.status.success(), "{}", printed(&started));
    let repositories = registered_here(&machines.hub);
    assert_eq!(repositories.len(), 1, "{repositories:?}");
}

#[test]
fn a_start_below_another_machine_s_space_with_arguments_its_mode_refuses_clones_nothing() {
    let machines = machines_with((AGENT, &[]), "");
    let there = laptop_space(&machines, None);
    let args = [
        "start", "--parent", &there, "--mode", "chat", "--branch", "child",
    ];
    let started = (machines.hub).run(&[&args[..], &["--agent", "pi", "--json"]].concat());
    assert!(!started.status.success(), "{}", printed(&started));
    let repositories = registered_here(&machines.hub);
    assert_eq!(repositories.len(), 1, "{repositories:?}");
}

fn laptop_repositories_listed(machines: &Machines, count: usize) {
    wait_for("the laptop's repositories on the hub", || {
        let listed = machines.hub.ok(&["repo", "ls"]);
        let elsewhere = (super::repositories::registrations_elsewhere(&listed).iter())
            .filter(|repository| repository["machine"] == "laptop" && repository["url"].is_string())
            .count();
        (elsewhere == count).then_some(())
    });
}

#[test]
fn a_start_on_another_machine_outside_a_checkout_offers_that_machine_s_repositories() {
    let machines = machines();
    let first = registered_with_origin(&machines.laptop, "first");
    registered_with_origin(&machines.laptop, "extra");
    laptop_repositories_listed(&machines, 2);
    let args = [
        "--machine",
        "laptop",
        "--branch",
        "picked",
        "--agent",
        "pi",
        "--",
        "work",
    ];
    let (started, transcript, rows) = start_on_terminal(&machines, &args, &first);
    assert!(
        started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    let listed = fs::read_to_string(&rows).unwrap_or_default();
    assert!(
        listed.contains("first") && listed.contains("extra") && !listed.contains(&machines.origin),
        "{listed}"
    );
    on_laptop(&machines, "picked", "workspace");
}

#[test]
fn a_start_on_another_machine_in_a_mode_without_a_repository_leaves_an_originless_checkout() {
    let machines = machines();
    let root = machines.hub.root.path();
    git(root, &["init", "-q", "-b", "main", "local"]);
    let local = root.join("local");
    git_with_identity(&local, &["commit", "-q", "--allow-empty", "-m", "Start"]);
    machines.hub.ok(&["repo", "add", local.to_str().unwrap()]);
    let mut command = machines.hub.command();
    command.current_dir(&local);
    let args = [
        "start",
        "--machine",
        "laptop",
        "--mode",
        "orchestrate",
        "--name",
        "boss",
    ];
    let rest = ["--agent", "pi", "--json", "--", "plan"];
    let started = machines.hub.output(command.args(args).args(rest));
    assert!(started.status.success(), "{}", printed(&started));
    on_laptop(&machines, "boss", "chat");
}

#[test]
fn a_terminal_start_on_another_machine_from_a_checkout_takes_its_repository_there() {
    // The hub has two workspace modes, so a picker opens on the laptop's.
    let machines = machines_with(("[modes.other]\n", &[]), "[modes.other]\n");
    let args = [
        "--machine",
        "laptop",
        "--branch",
        "topic",
        "--agent",
        "pi",
        "--",
        "work",
    ];
    let repo = machines.hub.repo.clone();
    let (started, transcript, _) = start_on_terminal_in(&machines, Some(&repo), &args, "worker");
    assert!(
        started.status.success(),
        "{}\n{transcript}",
        printed(&started)
    );
    on_laptop(&machines, "topic", "workspace");
}

#[test]
fn a_start_on_another_machine_needs_a_repository_as_that_machine_defines_its_mode() {
    let laptop_mode = "[modes.custom]\nworktree = false\nrepository = false\n";
    let machines = machines_with(("[modes.custom]\n", &[]), laptop_mode);
    let args = [
        "start",
        "--machine",
        "laptop",
        "--mode",
        "custom",
        "--name",
        "solo",
    ];
    let rest = ["--agent", "pi", "--json", "--", "talk"];
    let started = machines.hub.run(&[&args[..], &rest[..]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    on_laptop(&machines, "solo", "chat");
}
