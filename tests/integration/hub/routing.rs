use std::path::PathBuf;

use serde_json::{Value, json};
use shoal_protocol::list_status::ListStatus;

use super::{
    directory::{hub_machine, join, listed, machine, reach, workspace},
    numbers::reroute,
    support::{
        daemon_client,
        fixture::{Base, details, home},
        git, printed, pty, shoal_binary,
        wait::{try_wait_for, wait_for},
    },
};

fn request(machine: &Base, method: Value) -> Value {
    let root = machine.root.path();
    let protocol = daemon_client::protocol(root);
    let request = json!({"protocol": protocol, "id": 1, "method": method});
    daemon_client::exchange(root, &request)
}

fn ok_in(machine: &Base, id: &str, args: &[&str]) -> Value {
    let mut command = machine.command();
    command.args(["run", "--workspace", id, "--", shoal_binary()]);
    machine.ok_from(&mut command, args)
}

fn ask(machine: &Base, id: &str) -> String {
    let opened = ok_in(machine, id, &["thread", "open", "Which database?"]);
    let number = opened["selector"].as_str().unwrap().to_owned();
    ok_in(machine, id, &["send", &number, "Postgres or SQLite?"]);
    number
}

pub(super) fn working(machine: &Base, id: &str) {
    let report = json!({"set_agent_state": {"workspace": id, "state": "working"}});
    let answer = request(machine, report);
    assert_ne!(answer["type"], "error", "{answer}");
}

pub(super) struct Tree {
    pub(super) hub: Base,
    pub(super) laptop: Base,
    pub(super) laptop_id: String,
    pub(super) coordinator: String,
    pub(super) child: String,
}

pub(super) fn tree_across_machines() -> Tree {
    tree_below_hub_config("")
}

fn tree_below_hub_config(extra: &str) -> Tree {
    let tree = tree_without_coordinator(extra);
    working(&tree.hub, &tree.coordinator);
    tree
}

fn tree_without_coordinator(extra: &str) -> Tree {
    tree_with_parent(extra, |hub| workspace(hub, "coordinator"))
}

/// A tree across machines whose hub and laptop both take `shared` into
/// their config.
pub(super) fn tree_sharing_config(shared: &str) -> Tree {
    let tree = tree_on(shared, shared, |hub| workspace(hub, "coordinator"));
    working(&tree.hub, &tree.coordinator);
    tree
}

fn tree_with_parent(extra: &str, parent: impl FnOnce(&Base) -> String) -> Tree {
    tree_on(extra, "", parent)
}

fn tree_on(extra: &str, laptop_config: &str, parent: impl FnOnce(&Base) -> String) -> Tree {
    let config = format!("[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n{extra}");
    let hub = Base::start(home(), &config, "app", &[]);
    let laptop = Base::start(home(), laptop_config, "app", &[]);
    let laptop_id = join(&laptop, &hub, "laptop");
    reach(&hub, &laptop);
    let coordinator = parent(&hub);
    ready_at(&laptop, &coordinator, &hub_machine(&hub));
    let repo = hub.repo.to_str().unwrap().to_owned();
    hub.started(&[&repo, "--branch", "child", "--parent", &coordinator]);
    let child = hub.id("child");
    let moved = hub.ok(&["move", "--ssh", "laptop", &child, "--shoal", shoal_binary()]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    let below = try_wait_for(|| {
        (listed(&hub, &child, &laptop_id)["parent"] == coordinator.as_str()).then_some(())
    });
    assert!(
        below.is_some(),
        "the hub never listed the child below its coordinator: {moved}"
    );
    Tree {
        hub,
        laptop,
        laptop_id,
        coordinator,
        child,
    }
}

/// Waits until `machine` lists the space as one that takes children and whose
/// launch is over.
pub(super) fn ready_at(machine: &Base, id: &str, of: &str) {
    wait_for("the space ready at the hub", || {
        let status = listed_status(&listed(machine, id, of));
        (status.takes_children() && !launching(status)).then_some(())
    });
}

/// Waits until `machine` lists the space as ready with its launch over, even
/// where the launch failed.
pub(super) fn launch_over_at(machine: &Base, id: &str, of: &str) {
    wait_for("the space's launch over at the hub", || {
        let space = listed(machine, id, of);
        let ready = space["space_state"]["presence"]["state"] == "ready";
        (ready && !launching(listed_status(&space))).then_some(())
    });
}

fn listed_status(space: &Value) -> ListStatus {
    serde_json::from_value(space["status"].clone()).unwrap()
}

/// A launch updates its workspace before the agent runs, so a queued or
/// starting space may turn from ready to updating.
fn launching(status: ListStatus) -> bool {
    matches!(status, ListStatus::Queued | ListStatus::Starting)
}

pub(super) fn scope_of(machine: &Base, id: &str) -> String {
    let token = request(machine, json!({"issue_scope": {"space": id}}));
    token["data"]
        .as_str()
        .unwrap_or_else(|| panic!("{token}"))
        .to_owned()
}

pub(super) fn message_with(machine: &Base, id: &str, text: &str) -> Value {
    wait_for("the agent's message", || {
        let to = json!({"space": {"space": id}});
        let messages = request(
            machine,
            json!({"list_alerts": {"to": to, "unread_only": true, "limit": 50}}),
        );
        let messages = messages["data"].as_array().cloned().unwrap_or_default();
        (messages.into_iter()).find(|message| {
            message["message"]
                .as_str()
                .is_some_and(|m| m.contains(text))
        })
    })
}

fn laptop_space() -> (Base, Base, String) {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let there = workspace(&laptop, "on-laptop");
    listed(&hub, &there, &laptop_id);
    (hub, laptop, there)
}

#[test]
fn recursive_set_changes_only_the_priority_of_a_remote_child() {
    let tree = tree_across_machines();
    let edited = tree.hub.ok(&[
        "set",
        &tree.coordinator,
        "--name",
        "Fix admission",
        "--priority",
        "70",
        "--recursive",
    ]);
    assert_eq!(edited["failed"], json!([]), "{edited}");
    let changes = &edited["set"];
    assert_eq!(changes[0]["name"], "Fix admission", "{changes}");
    assert_eq!(changes[0]["priority"], 70, "{changes}");
    assert_eq!(changes[1]["id"], tree.child, "{changes}");
    assert_eq!(changes[1]["priority"], 70, "{changes}");
    let child = tree.laptop.space(&tree.child);
    assert_eq!(child["name"], "child", "{child}");
}

#[test]
fn the_user_s_terminal_renames_and_removes_a_space_on_another_machine() {
    let (hub, laptop, there) = laptop_space();
    hub.ok(&["set", &there, "--name", "Renamed there"]);
    let line = wait_for("the hub to list the new name", || {
        let status = hub.ok(&["status", &there]);
        let line = status["lines"][0]["line"].clone();
        (line["name"] == "Renamed there").then_some(line)
    });
    assert!(line["machine"].is_string(), "{line}");
    let stopped = hub.ok(&["stop", &there]);
    assert_eq!(stopped["stopped"], true, "{stopped}");
    hub.ok(&["rm", &there, "--wait", "--yes"]);
    let gone = laptop.run(&["status", &there, "--json"]);
    assert!(!gone.status.success(), "{}", printed(&gone));
}

#[test]
fn asking_another_machine_s_space_to_rename_itself_finds_it_there() {
    let (hub, _laptop, there) = laptop_space();
    let output = hub.run(&["set", "--request-name", &there]);
    assert!(!output.status.success(), "{}", printed(&output));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("on-laptop has no running agent"), "{error}");
}

#[test]
fn a_restart_and_its_cancel_go_to_the_machine_of_the_space() {
    let (hub, _laptop, there) = laptop_space();
    let restart = request(
        &hub,
        json!({"restart_agent": {"space": there, "restart": {}}}),
    );
    // Only the laptop's daemon knows the space runs no agent.
    assert_eq!(restart["data"]["outcome"], "absent", "{restart}");
    assert_eq!(
        restart["data"]["reason"], "no agent runs there",
        "{restart}"
    );
    let cancel = request(&hub, json!({"cancel_restart": {"space": there}}));
    assert_eq!(cancel["type"], "cancelled_restart", "{cancel}");
}

#[test]
fn a_selection_by_machine_takes_another_machine_s_spaces_once_through_the_daemon() {
    let (hub, _laptop, there) = laptop_space();
    let method = json!({"select_spaces": {"spaces": [], "machines": [{"named": "laptop"}, {"named": "laptop"}], "below": false}});
    let selected = request(&hub, method);
    let spaces = selected["data"]
        .as_array()
        .unwrap_or_else(|| panic!("{selected}"));
    let ids: Vec<&str> = (spaces.iter())
        .filter_map(|located| located["elsewhere"]["space"]["id"].as_str())
        .collect();
    assert_eq!(ids, [there.as_str()], "{selected}");
    let refused = hub.run(&["restart", "--machine", "nowhere"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("nowhere"), "{error}");
}

#[test]
fn a_restart_names_the_machine_of_the_space_and_fails_at_once_while_it_is_offline() {
    let (hub, laptop, there) = laptop_space();
    let restarted = hub.ok(&["restart", &there]);
    let [skipped] = restarted["skipped"].as_array().unwrap().as_slice() else {
        panic!("expected the laptop to skip its space: {restarted}");
    };
    assert_eq!(skipped["machine"], "laptop", "{restarted}");
    reroute(&laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
    let refused = hub.run(&["restart", &there]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let shown = printed(&refused).to_string();
    assert!(shown.contains("machine laptop is offline"), "{shown}");
}

#[test]
fn an_offline_machine_s_last_report_reaches_every_caller_that_reads_its_space() {
    let (hub, laptop, there) = laptop_space();
    let here = workspace(&hub, "here");
    reroute(&laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
    let reported = hub.ok(&["status", &there]);
    assert!(
        reported["lines"][0]["line"]["machine"].is_string(),
        "{reported}"
    );
    let mut command = hub.command();
    command.args([
        "run",
        "--workspace",
        &here,
        "--",
        shoal_binary(),
        "--json",
        "status",
        &there,
    ]);
    let scoped = command.output().unwrap();
    assert!(scoped.status.success(), "{}", printed(&scoped));
    let scoped: Value = serde_json::from_slice(&scoped.stdout).unwrap();
    assert_eq!(scoped["lines"], reported["lines"], "{scoped}");
}

#[test]
fn the_diff_of_a_space_on_another_machine_takes_the_caller_s_colours() {
    let (hub, laptop, there) = laptop_space();
    let status = laptop.space(&there);
    let path = PathBuf::from(status["path"].as_str().unwrap());
    // Longer than a frame of the stream carries.
    let lines: String = (0..4000)
        .map(|line| format!("from the laptop {line}\n"))
        .collect();
    std::fs::write(path.join("added.txt"), &lines).unwrap();
    git(&path, &["add", "added.txt"]);
    let plain = hub.run(&["diff", &there]);
    assert!(plain.status.success(), "{}", printed(&plain));
    let text = String::from_utf8_lossy(&plain.stdout);
    let added = text
        .lines()
        .filter(|line| line.starts_with("+from the laptop "));
    assert_eq!(added.count(), 4000, "{}", printed(&plain));
    assert!(!text.contains('\x1b'), "{text}");
    let mut coloured = hub.command();
    coloured
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "color.diff")
        .env("GIT_CONFIG_VALUE_0", "always")
        .args(["diff", &there]);
    let coloured = hub.output(&mut coloured);
    assert!(coloured.status.success(), "{}", printed(&coloured));
    let text = String::from_utf8_lossy(&coloured.stdout);
    assert!(text.contains("\x1b["), "{text}");
}

#[test]
fn the_diff_of_a_space_on_another_machine_goes_to_the_caller_s_pager_on_a_terminal() {
    let (hub, laptop, there) = laptop_space();
    let status = laptop.space(&there);
    let path = PathBuf::from(status["path"].as_str().unwrap());
    std::fs::write(path.join("added.txt"), "from the laptop\n").unwrap();
    git(&path, &["add", "added.txt"]);
    let paged = hub.root.path().join("paged");
    let pager = format!(
        "printf '%s\\n' \"$LESS\" > {0}; cat >> {0}",
        paged.display()
    );
    let (_master, slave) = pty::open();
    // On a terminal of its own, which `Base::output` would replace.
    // The diff's own pager, which `pager.diff` names.
    let mut diff = (hub.command())
        .env_remove("GIT_PAGER")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "pager.diff")
        .env("GIT_CONFIG_VALUE_0", &pager)
        .env_remove("LESS")
        .stdin(std::process::Stdio::null())
        .stdout(slave)
        .args(["diff", &there])
        .spawn()
        .unwrap();
    let status = wait_for("the diff to end", || diff.try_wait().unwrap());
    assert!(status.success(), "{status}");
    let paged = std::fs::read_to_string(&paged).unwrap();
    assert!(paged.starts_with("FRX\n"), "{paged}");
    assert!(paged.contains("from the laptop"), "{paged}");
}

#[test]
fn the_user_s_terminal_checks_conflicts_of_a_space_on_another_machine() {
    let (hub, _laptop, there) = laptop_space();
    let check = hub.ok(&["conflicts", "--workspace", &there]);
    assert_eq!(check["files"], json!([]), "{check}");
}

#[test]
fn a_coordinator_messages_its_child_on_another_machine_and_nothing_outside_its_scope() {
    let Tree {
        hub,
        laptop,
        laptop_id,
        coordinator,
        child,
    } = tree_across_machines();
    let other = workspace(&laptop, "unrelated");
    listed(&hub, &other, &laptop_id);
    let token = scope_of(&hub, &coordinator);
    let scoped = |args: &[&str]| {
        let mut command = hub.command();
        command.env("SHOAL_SCOPE_TOKEN", &token).args(args);
        command.output().unwrap()
    };
    let sent = scoped(&["send", &child, "from the coordinator", "--wake"]);
    assert!(sent.status.success(), "{}", printed(&sent));
    message_with(&laptop, &child, "from the coordinator");
    let refused = scoped(&["send", &other, "not yours", "--wake"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("outside this space's scope"), "{error}");
}

#[test]
fn a_process_acting_as_its_space_sends_and_withdraws_an_alert_on_another_machine() {
    let (hub, laptop, there) = laptop_space();
    let sender = workspace(&hub, "sender");
    listed(&laptop, &sender, &hub_machine(&hub));
    let to = json!({"space": {"space": there}});
    let sent = request(
        &hub,
        json!({"send_alert": {"wake": true, "to": to, "from": sender, "message": "from the hub"}}),
    );
    let id = sent["data"]["alerts"][0]
        .as_i64()
        .unwrap_or_else(|| panic!("{sent}"));
    let alert = message_with(&laptop, &there, "from the hub");
    assert_eq!(
        (&alert["sender"], &alert["space_id"]),
        (&json!("space"), &json!(sender)),
        "{alert}"
    );
    let withdrawn = request(
        &hub,
        json!({"withdraw_alert": {"id": id, "space": there, "from": sender}}),
    );
    assert_eq!(withdrawn["data"]["id"], id, "{withdrawn}");
}

fn send_chart(tree: &Tree) -> &'static str {
    let chart = tree.laptop.root.path().join("chart.txt");
    std::fs::write(&chart, "latency by region").unwrap();
    working(&tree.laptop, &tree.child);
    let attach = chart.to_str().unwrap();
    ok_in(
        &tree.laptop,
        &tree.child,
        &["send", "--attach", attach, "See the chart"],
    );
    "latency by region"
}

fn reads_chart(tree: &Tree, machine: &Base, file: &Value, text: &str) {
    assert_eq!(
        (&file["name"], &file["machine"], &file["space"]),
        (&json!("chart.txt"), &json!("laptop"), &json!(tree.child)),
        "{file}"
    );
    assert!(file.get("path").is_none(), "{file}");
    let space = shoal_protocol::space_names::SpaceSelector::id(&tree.child.as_str().into());
    let id = file["id"].as_i64().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let app = super::following::app(machine);
    let bytes = runtime.block_on(async {
        let read = shoal_client::files::read(&app, space, id).await.unwrap();
        read.to_end().await.unwrap()
    });
    assert_eq!(bytes, text.as_bytes());
}

#[test]
fn a_child_s_files_reach_the_user_on_another_machine_as_records_to_read() {
    let tree = tree_without_coordinator("");
    let text = send_chart(&tree);
    let alert = wait_for("the alert at the hub", || {
        let alerts = tree.hub.ok(&["alert", "list", "--all"]);
        (alerts.as_array().unwrap().iter())
            .find(|alert| alert["message"] == "See the chart")
            .cloned()
    });
    reads_chart(&tree, &tree.hub, &alert["files"][0], text);
}

#[test]
fn a_child_s_files_reach_its_coordinator_on_another_machine_as_records_to_read() {
    let tree = tree_across_machines();
    let text = send_chart(&tree);
    let alert = message_with(&tree.hub, &tree.coordinator, "See the chart");
    reads_chart(&tree, &tree.hub, &alert["files"][0], text);
}

#[test]
fn a_child_s_thread_reaches_its_coordinator_on_another_machine() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let number = ask(&laptop, &child);
    assert_eq!(
        number,
        format!("s{}/t1", listed_number(&hub, &child)),
        "the hub names the thread as its machine does"
    );
    let asked = message_with(&hub, &coordinator, "Which database?");
    let text = asked["message"].as_str().unwrap();
    assert!(text.starts_with(&format!("Thread {number}")), "{asked}");
    assert!(
        text.contains(&format!("shoal thread switch {number}")),
        "{asked}"
    );
    assert!(text.contains('\n'), "{asked}");
    ok_in(&hub, &coordinator, &["send", &number, "SQLite"]);
    message_with(&laptop, &child, "SQLite");
}

#[test]
fn a_chat_can_answer_a_remote_worker_without_switching_edits() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_with_parent("", |hub| hub.run_chat("coordinator", &[]).1);
    working(&laptop, &child);
    let number = ask(&laptop, &child);
    let asked = message_with(&hub, &coordinator, "Which database?");
    let text = asked["message"].as_str().unwrap();
    assert!(text.contains(&format!("shoal send {number}")), "{asked}");
    assert!(!text.contains("thread switch"), "{asked}");
    let mut command = hub.command();
    command.env("SHOAL_SPACE", &coordinator);
    command.env("SHOAL_SCOPE_TOKEN", hub.chat_scope(&coordinator));
    hub.ok_from(&mut command, &["send", &number, "SQLite"]);
    message_with(&laptop, &child, "SQLite");
}

fn record_file(machine: &Base, space: &str, file: &str) -> Value {
    let root = PathBuf::from(machine.space(space)["path"].as_str().unwrap());
    let scope = scope_of(machine, space);
    let report = |kind: &str| {
        let edit = json!({"kind": kind, "call": file});
        let reply = machine.request_as(json!({"record_edit": {"edit": edit}}), Some(&scope));
        assert_ne!(reply["type"], "error", "{reply}");
    };
    report("starts");
    std::fs::write(root.join(file), "change\n").unwrap();
    report("ends");
    let edits = ok_in(machine, space, &["edits"]);
    (edits.as_array().unwrap().iter())
        .find(|edit| edit["original"]["path"] == file)
        .unwrap_or_else(|| panic!("{edits}"))
        .clone()
}

#[test]
fn a_remote_switch_assigns_coordinator_edits_and_preserves_the_worker_selection() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let parent = |args: &[&str]| ok_in(&hub, &coordinator, args);
    let worker = |args: &[&str]| ok_in(&laptop, &child, args);
    let local = parent(&["thread", "open", "Which database?"]);
    let asked = ask(&laptop, &child);
    let other = worker(&["thread", "open", "Which port?"]);
    let other = other["selector"].as_str().unwrap();
    worker(&["thread", "switch", other]);

    let switched = parent(&["thread", "switch", &asked]);
    assert_eq!(switched["selector"], asked, "{switched}");
    let selected = parent(&["thread", "switch"]);
    assert_eq!(selected["selector"], asked, "{selected}");
    let edit = record_file(&hub, &coordinator, "database.txt");
    assert_eq!(
        edit["thread"]["space_number"],
        listed_number(&hub, &child),
        "{edit}"
    );
    assert_eq!(edit["thread"]["item"], 1, "{edit}");
    let removed = parent(&["thread", "remove", &asked, "1"]);
    assert!(removed[0].get("thread").is_none(), "{removed}");
    let claimed = parent(&["edits", "claim", "1", "--thread", &asked]);
    assert_eq!(claimed[0]["thread"], edit["thread"], "{claimed}");
    parent(&["edits", "unclaim", "1"]);
    let added = parent(&["thread", "add", &asked, "1"]);
    assert_eq!(added[0]["thread"], edit["thread"], "{added}");
    let own = parent(&["edits", "--thread", local["selector"].as_str().unwrap()]);
    assert_eq!(own, json!([]));

    parent(&["thread", "switch", "--none"]);
    assert_eq!(parent(&["thread", "switch"]), Value::Null);
    let space = format!("s{}", listed_number(&hub, &coordinator));
    let explicit = parent(&["thread", "switch", "--space", &space, &asked]);
    assert_eq!(explicit["selector"], asked, "{explicit}");
    parent(&["send", &asked, "SQLite"]);
    worker(&["resolve", &asked, "answered"]);
    let after = record_file(&hub, &coordinator, "unrelated.txt");
    assert!(after.get("thread").is_none(), "{after}");
    assert_eq!(parent(&["thread", "switch"]), Value::Null);
    let kept = worker(&["thread", "switch"]);
    assert_eq!(kept["selector"], other, "{kept}");
}

#[test]
fn a_coordinator_opens_a_thread_with_its_child_on_another_machine() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let open = ["thread", "open", "Which database?", "--space", &child];
    let number = ok_in(&hub, &coordinator, &open)["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        number,
        format!("s{}/t1", listed_number(&hub, &coordinator)),
        "the thread is numbered in its opener's space"
    );
    ok_in(
        &hub,
        &coordinator,
        &["send", &number, "Postgres or SQLite?"],
    );
    message_with(&laptop, &child, "Postgres or SQLite?");
    ok_in(&laptop, &child, &["send", &number, "SQLite"]);
    message_with(&hub, &coordinator, "SQLite");
}

#[test]
fn a_moved_space_keeps_its_threads_on_its_new_machine() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let asked = ask(&laptop, &child);
    message_with(&hub, &coordinator, "Postgres or SQLite?");
    ok_in(&hub, &coordinator, &["send", &asked, "SQLite"]);
    message_with(&laptop, &child, "SQLite");

    let moved = laptop.ok(&["move", &child, "--machine", &hub_machine(&hub), "--yes"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    wait_for("the child on the hub", || {
        own_space(&hub, &child).then_some(())
    });
    working(&hub, &child);
    let listed = ok_in(&hub, &child, &["thread", "list", "--state", "all"]);
    let threads = listed["threads"].as_array().unwrap();
    assert!(
        threads
            .iter()
            .any(|thread| thread["selector"] == asked.as_str()),
        "{listed}"
    );
    ok_in(&hub, &child, &["send", &asked, "With WAL?"]);
    message_with(&hub, &coordinator, "With WAL?");
    ok_in(&hub, &coordinator, &["send", &asked, "Yes"]);
    message_with(&hub, &child, "Yes");
    let next = ok_in(&hub, &child, &["thread", "open", "Which port?"]);
    assert_ne!(next["selector"], asked.as_str(), "{next}");
    let resolved = ok_in(&hub, &child, &["resolve", &asked, "answered"]);
    assert_eq!(resolved["resolution"]["outcome"], "answered", "{resolved}");
}

fn own_space(machine: &Base, id: &str) -> bool {
    let spaces = machine.ok(&["list"]);
    (spaces.as_array().unwrap().iter()).any(|space| space["id"] == id && space["machine"].is_null())
}

#[test]
fn a_thread_resolves_as_a_duplicate_of_one_on_another_machine() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let asked = ask(&laptop, &child);
    let open = ["thread", "open", "Which store?", "--body", "Postgres?"];
    let own = ok_in(&hub, &coordinator, &open)["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    // A thread the laptop does not have is refused by its own number.
    let unknown = format!("s{}/t9", listed_number(&hub, &child));
    let mut command = hub.command();
    command.args(["run", "--workspace", &coordinator, "--", shoal_binary()]);
    let refused = ["resolve", &own, "duplicate", "--of", &unknown];
    let output = hub.output(command.args(["--json"]).args(refused));
    let text = printed(&output).to_string();
    assert!(!output.status.success(), "{text}");
    assert!(
        text.contains(&format!("--of names thread {unknown}")),
        "{text}"
    );
    assert!(!text.contains(&format!("unknown thread {own}")), "{text}");
    let resolve = ["resolve", &own, "duplicate", "--of", &asked];
    let resolved = ok_in(&hub, &coordinator, &resolve);
    assert_eq!(resolved["resolution"]["outcome"], "duplicate", "{resolved}");
}

#[test]
fn a_coordinator_reviews_its_child_on_another_machine() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let open = [
        "thread",
        "open",
        "Unclear name",
        "--space",
        &child,
        "--severity",
        "nit",
    ];
    let comment = ok_in(&hub, &coordinator, &open);
    assert_eq!(comment["kind"], "review", "{comment}");
    let number = comment["selector"].as_str().unwrap().to_owned();
    assert_eq!(
        number,
        format!("s{}/t1", listed_number(&hub, &child)),
        "the comment is numbered in the child, whose machine keeps the review"
    );
    ok_in(&hub, &coordinator, &["send", &number, "Call it retries"]);
    let submit = ["review", "submit", "--body", "One rename"];
    let submitted = ok_in(&hub, &coordinator, &submit);
    assert_eq!(submitted["state"], "finished", "{submitted}");
    message_with(&laptop, &child, "Call it retries");
    ok_in(&laptop, &child, &["send", &number, "Renamed"]);
    message_with(&hub, &coordinator, "Renamed");
    let resolved = ok_in(&hub, &coordinator, &["resolve", &number, "fixed"]);
    assert_eq!(resolved["resolution"]["outcome"], "fixed", "{resolved}");
}

fn submitted_comment(tree: &Tree) -> String {
    let Tree {
        hub,
        coordinator,
        child,
        ..
    } = tree;
    let open = [
        "thread",
        "open",
        "Unclear name",
        "--space",
        child,
        "--severity",
        "nit",
    ];
    let number = ok_in(hub, coordinator, &open)["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    ok_in(hub, coordinator, &["send", &number, "Call it retries"]);
    let submit = ["review", "submit", "-s", child, "--body", "One rename"];
    ok_in(hub, coordinator, &submit);
    number
}

fn outcome_on(laptop: &Base, number: &str) -> Value {
    details(&laptop.ok(&["view", number]))[0]["resolution"]["outcome"].clone()
}

#[test]
fn a_comment_waiting_on_another_machine_keeps_its_writer_from_cleanup() {
    let tree = tree_across_machines();
    working(&tree.laptop, &tree.child);
    submitted_comment(&tree);
    wait_for("the waiting comment to keep its writer", || {
        let cleanup = tree.hub.section(&tree.coordinator, "cleanup");
        (cleanup["reason"]["reason"] == "waiting_thread").then_some(())
    });
}

#[test]
fn a_coordinator_cancels_its_only_pending_review_kept_on_another_machine() {
    let tree = tree_across_machines();
    let (hub, coordinator, child) = (&tree.hub, &tree.coordinator, &tree.child);
    let open = [
        "thread",
        "open",
        "Unclear name",
        "--space",
        child,
        "--severity",
        "nit",
    ];
    let comment = ok_in(hub, coordinator, &open);
    let cancelled = ok_in(hub, coordinator, &["review", "cancel"]);
    assert_eq!(cancelled["id"], comment["finding"]["review"], "{cancelled}");
    assert_eq!(cancelled["state"], "cancelled", "{cancelled}");
}

#[test]
fn a_writer_s_done_closes_its_comment_on_another_machine_until_undone() {
    let tree = tree_across_machines();
    let (hub, laptop, coordinator) = (&tree.hub, &tree.laptop, &tree.coordinator);
    working(laptop, &tree.child);
    let number = submitted_comment(&tree);
    hub.ok(&["done", coordinator]);
    wait_for("the laptop to close the comment", || {
        (outcome_on(laptop, &number) == "closed").then_some(())
    });
    hub.ok(&["done", "--undo", coordinator]);
    wait_for("the laptop to reopen the comment", || {
        outcome_on(laptop, &number).is_null().then_some(())
    });
}

#[test]
fn an_offline_machine_closes_a_finished_writer_s_comment_once_it_connects() {
    let tree = tree_across_machines();
    let (hub, laptop) = (&tree.hub, &tree.laptop);
    working(laptop, &tree.child);
    let number = submitted_comment(&tree);
    let reason = || hub.section(&tree.coordinator, "cleanup")["reason"]["reason"].clone();
    wait_for("the hub to list the waiting comment", || {
        (reason() == "waiting_thread").then_some(())
    });
    reroute(laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
    hub.ok(&["done", &tree.coordinator]);
    // The hub still lists the comment waiting, but `done` closed it, so it
    // neither counts nor keeps the finished writer, even should the close
    // never reach the laptop.
    let cleanup = hub.section(&tree.coordinator, "cleanup");
    assert_ne!(cleanup["reason"]["reason"], "waiting_thread", "{cleanup}");
    reroute(laptop, None);
    wait_for("the laptop to close the comment", || {
        (outcome_on(laptop, &number) == "closed").then_some(())
    });
}

fn holding_a_laptop_thread(tree: &Tree) -> (String, String) {
    let hub = &tree.hub;
    let repo = hub.repo.to_str().unwrap().to_owned();
    hub.started(&[&repo, "--branch", "holder"]);
    let holder = hub.id("holder");
    ready_at(&tree.laptop, &holder, &hub_machine(hub));
    let asked = ask(&tree.laptop, &tree.child);
    hub.ok(&["thread", "forward", &asked, "--space", &holder]);
    (holder, asked)
}

#[test]
fn a_space_moved_to_another_machine_keeps_holding_its_threads_there() {
    let tree = tree_without_coordinator("");
    let (holder, asked) = holding_a_laptop_thread(&tree);
    let moved = tree.hub.ok(&["move", &holder, "--machine", "laptop"]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    let thread = details(&tree.laptop.ok(&["view", &asked]))[0].clone();
    assert!(thread["resolution"].is_null(), "{thread}");
    assert_eq!(thread["holder"]["id"], holder.as_str(), "{thread}");
}

#[test]
fn a_finished_holder_s_thread_on_another_machine_tells_its_opener_by_name() {
    let tree = tree_without_coordinator("");
    let (holder, asked) = holding_a_laptop_thread(&tree);
    tree.hub.ok(&["done", &holder]);
    wait_for("the laptop to close the thread", || {
        (outcome_on(&tree.laptop, &asked) == "closed").then_some(())
    });
    let told = message_with(&tree.laptop, &tree.child, "finished its work");
    let text = told["message"].as_str().unwrap();
    assert!(text.contains("holder") && !text.contains(&holder), "{told}");
}

#[test]
fn a_child_on_another_machine_reads_the_files_its_coordinator_posts_to_it() {
    let tree = tree_across_machines();
    let (hub, laptop) = (&tree.hub, &tree.laptop);
    working(laptop, &tree.child);
    let open = ["thread", "open", "Which layout?", "--space", &tree.child];
    let opened = ok_in(hub, &tree.coordinator, &open);
    let number = opened["selector"].as_str().unwrap().to_owned();
    let mock = hub.root.path().join("mock.txt");
    std::fs::write(&mock, "two columns").unwrap();
    let attach = mock.to_str().unwrap();
    let post = ["send", &number, "This one?", "--attach", attach];
    ok_in(hub, &tree.coordinator, &post);
    let alert = message_with(laptop, &tree.child, "This one?");
    let file = &alert["files"][0];
    assert_eq!(file["space"], json!(tree.coordinator), "{alert}");
    let space = shoal_protocol::space_names::SpaceSelector::id(&tree.coordinator.as_str().into());
    let id = file["id"].as_i64().unwrap();
    let token = scope_of(laptop, &tree.child);
    let agent = super::following::app(laptop).scope(token.as_str().into());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let bytes = runtime.block_on(async {
        let read = shoal_client::files::read(&agent, space, id).await.unwrap();
        read.to_end().await.unwrap()
    });
    assert_eq!(bytes, b"two columns");
    let copies = laptop.root.path().join("copies");
    std::fs::create_dir(&copies).unwrap();
    let (id, dir) = (id.to_string(), copies.to_str().unwrap());
    let copy = ["files", "cp", &tree.coordinator, "--id", &id, "--dir", dir];
    ok_in(laptop, &tree.child, &copy);
    let copied = std::fs::read_to_string(copies.join("mock.txt")).unwrap();
    assert_eq!(copied, "two columns");
}

#[test]
fn the_user_opens_and_a_holder_forwards_threads_to_a_space_on_another_machine() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let opened = hub.ok(&["thread", "open", "Which port?", "--space", &child]);
    assert_eq!(
        opened["selector"],
        format!("s{}/t1", listed_number(&hub, &child)),
        "the user's thread is numbered in the space it is opened with: {opened}"
    );
    let number = opened["selector"].as_str().unwrap();
    hub.ok(&["send", number, "8080 or 9090?"]);
    message_with(&laptop, &child, "8080 or 9090?");

    let asked = hub.ok(&["thread", "open", "Which cache?", "--space", &coordinator]);
    let asked = asked["selector"].as_str().unwrap();
    hub.ok(&["send", asked, "Redis or memcached?"]);
    let forward = ["thread", "forward", asked, "--space", &child];
    ok_in(&hub, &coordinator, &forward);
    message_with(&laptop, &child, "Which cache?");
    ok_in(&laptop, &child, &["send", asked, "Redis"]);
    wait_for("the child's answer in the thread", || {
        let thread = details(&hub.ok(&["view", asked]))[0].clone();
        let last = thread["posts"].as_array()?.last()?.clone();
        (last["text"] == "Redis" && last["space"]["id"] == child.as_str()).then_some(())
    });
}

fn listed_number(hub: &Base, id: &str) -> u64 {
    let spaces = hub.ok(&["list"]);
    let listed = (spaces.as_array().unwrap().iter()).find(|space| space["id"] == id);
    listed.unwrap_or_else(|| panic!("no space {id}: {spaces}"))["number"]
        .as_u64()
        .unwrap()
}

#[test]
fn the_hub_holds_a_message_for_an_offline_machine_and_refuses_what_cannot_wait() {
    let (hub, laptop, there) = laptop_space();
    reroute(&laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
    let queued = hub.ok(&["send", &there, "while away", "--wake"]);
    assert_eq!(queued["name"], "laptop", "{queued}");
    assert!(queued["expires_at"].is_number(), "{queued}");
    let stop = hub.ok(&["stop", &there]);
    assert_eq!(stop["name"], "laptop", "{stop}");
    let refused = hub.run(&["set", &there, "--name", "Renamed away"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("machine laptop is offline"), "{error}");
    reroute(&laptop, None);
    message_with(&laptop, &there, "while away");
}

#[test]
fn a_thread_for_an_offline_coordinator_goes_on_to_the_user() {
    let hub = machine(true, "app");
    let desk = machine(false, "app");
    let config = "[machine.hub]\nescalate_after_minutes = 0\n";
    let laptop = Base::start(home(), config, "app", &[]);
    let desk_id = join(&desk, &hub, "desk");
    let laptop_id = join(&laptop, &hub, "laptop");
    reach(&desk, &laptop);
    let coordinator = workspace(&desk, "coordinator");
    ready_at(&laptop, &coordinator, &desk_id);
    let repo = desk.repo.to_str().unwrap().to_owned();
    desk.started(&[&repo, "--branch", "child", "--parent", &coordinator]);
    let child = desk.id("child");
    let moved = desk.ok(&["move", "--ssh", "laptop", &child, "--shoal", shoal_binary()]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    working(&desk, &coordinator);
    wait_for("the coordinator's agent at the hub", || {
        (listed(&hub, &coordinator, &desk_id)["agent"] == true).then_some(())
    });
    listed(&hub, &child, &laptop_id);
    working(&laptop, &child);
    reroute(&desk, Some("false"));
    wait_for("the hub to see the desk go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let desk = (members.as_array().unwrap().iter()).find(|member| member["name"] == "desk");
        (desk?["connected"] == false).then_some(())
    });
    ask(&laptop, &child);
    wait_for("the thread to reach the user", || {
        let alerts = laptop.ok(&["alert", "list", "--unread"]);
        (alerts.as_array().unwrap().iter())
            .find(|alert| alert["kind"] == "thread_posted" && alert["space_id"] == child.as_str())
            .cloned()
    });
}

#[test]
fn a_child_on_another_machine_holds_no_permission_its_parent_lacks() {
    // The hub's daemon runs while the test holds it.
    let Tree {
        hub: _hub,
        laptop,
        child,
        ..
    } = tree_below_hub_config("[permissions]\npush = \"deny\"\n");
    let status = laptop.section(&child, "permissions");
    assert_eq!(status["permissions"]["push"]["value"], "deny", "{status}");
}

#[test]
fn a_coordinator_removes_its_child_on_another_machine() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    let token = scope_of(&hub, &coordinator);
    let mut command = hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let removed = hub.output(command.args(["rm", &child, "--yes", "--wait"]));
    assert!(removed.status.success(), "{}", printed(&removed));
    let gone = laptop.run(&["status", &child, "--json"]);
    assert!(!gone.status.success(), "{}", printed(&gone));
}

#[test]
fn removing_a_coordinator_removes_its_child_on_another_machine_first() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    let removed = hub.run(&["rm", &coordinator, "--wait", "--yes"]);
    assert!(removed.status.success(), "{}", printed(&removed));
    let gone = laptop.run(&["status", &child, "--json"]);
    assert!(!gone.status.success(), "{}", printed(&gone));
}

#[test]
fn an_offline_child_keeps_its_coordinator_and_goes_once_its_machine_connects() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    reroute(&laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
    let refused = hub.run(&["rm", &coordinator, "--wait", "--yes"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    hub.ok(&["status", &coordinator]);
    reroute(&laptop, None);
    wait_for("the child's removal on the laptop", || {
        let gone = laptop.run(&["status", &child, "--json"]);
        (!gone.status.success()).then_some(())
    });
}

#[test]
fn a_child_restored_on_another_machine_stays_below_its_coordinator() {
    let Tree {
        hub,
        laptop,
        laptop_id,
        coordinator,
        child,
    } = tree_across_machines();
    laptop.ok(&["rm", &child, "--wait", "--yes"]);
    let restored = laptop.ok(&["restore", &child]);
    let below = try_wait_for(|| {
        let listed = listed(&hub, &child, &laptop_id);
        (listed["parent"] == coordinator.as_str()).then_some(())
    });
    assert!(
        below.is_some(),
        "the restored child is not below its coordinator: {restored}"
    );
}

#[test]
fn a_remote_restore_checks_the_callers_scope_on_the_keeper() {
    let Tree {
        hub,
        laptop,
        laptop_id,
        coordinator,
        child: parent,
    } = tree_across_machines();
    let repo = laptop.root.path().join("clone");
    let repo = repo.to_str().unwrap();
    laptop.started(&[repo, "--branch", "below", "--parent", &parent]);
    let child = laptop.id("below");
    listed(&hub, &child, &laptop_id);
    laptop.ok(&["rm", &child, "--wait", "--yes"]);
    super::directory::wait_for_keeper(&hub, &child, shoal_protocol::hub::directory::Keeps::Record);
    let other = workspace(&hub, "other");
    let outside = scope_of(&hub, &other);
    let mut command = hub.command();
    command.env("SHOAL_SCOPE_TOKEN", outside);
    let refused = hub.output(command.args(["restore", &child]));
    assert!(!refused.status.success(), "{}", printed(&refused));
    let inside = scope_of(&hub, &coordinator);
    let mut command = hub.command();
    command.env("SHOAL_SCOPE_TOKEN", inside);
    let report = hub.ok_from(&mut command, &["restore", &child]);
    assert_eq!(report["reopened"][0]["machine"], "laptop", "{report}");
    let reopened = listed(&hub, &child, &laptop_id);
    assert_eq!(reopened["parent"], parent, "{reopened}");
}

#[test]
fn stopping_a_coordinator_from_its_child_s_machine_stops_the_child_too() {
    // The hub's daemon runs while the test holds it.
    let Tree {
        hub: _hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_across_machines();
    working(&laptop, &child);
    let stopped = laptop.run(&["stop", &coordinator, "--json"]);
    assert!(stopped.status.success(), "{}", printed(&stopped));
    let reports = String::from_utf8_lossy(&stopped.stdout);
    assert_eq!(reports.matches("\"stopped\":true").count(), 2, "{reports}");
}

#[test]
fn a_stop_takes_spaces_here_and_on_another_machine_together() {
    let Tree {
        hub,
        laptop: _laptop,
        child,
        ..
    } = tree_across_machines();
    let here = workspace(&hub, "here");
    let stopped = hub.run(&["stop", &here, &child, "--skip-children", "--json"]);
    assert!(stopped.status.success(), "{}", printed(&stopped));
    let reports = String::from_utf8_lossy(&stopped.stdout);
    assert_eq!(reports.matches("\"stopped\":true").count(), 2, "{reports}");
}

#[test]
fn a_removal_in_a_terminal_session_takes_spaces_here_and_on_another_machine_together() {
    let (hub, laptop, there) = laptop_space();
    let here = workspace(&hub, "here");
    let mut command = hub.command();
    command.env("ZMX_SESSION", "terminal");
    let removed = hub.output(command.args(["rm", &here, &there, "--wait", "--yes", "--json"]));
    assert!(removed.status.success(), "{}", printed(&removed));
    let gone = laptop.run(&["status", &there, "--json"]);
    assert!(!gone.status.success(), "{}", printed(&gone));
}
