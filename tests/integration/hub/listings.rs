use serde_json::{Value, json};

use super::{
    directory::{join, machine, workspace},
    routing::{scope_of, tree_across_machines},
    support::{daemon_client, printed},
};

#[test]
fn machine_listings_read_the_selected_daemons_work_and_events() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let id = join(&laptop, &hub, "laptop");
    workspace(&hub, "here");
    let remote = workspace(&laptop, "there");
    laptop.ok(&["acquire", "port", "web", "--space", &remote]);

    let queue = hub.ok(&["queue", "--machine", "m2"]);
    assert_eq!(
        queue["machine"]["location"],
        json!({"other": id}),
        "{queue}"
    );
    assert_eq!(queue["listing"]["entries"], json!([]), "{queue}");
    let leases = hub.ok(&["leases", "--machine", "m2"]);
    assert_eq!(leases["machine"], queue["machine"], "{leases}");
    let [held] = leases["listing"].as_array().unwrap().as_slice() else {
        panic!("{leases}");
    };
    assert_eq!(held["workspace"]["id"], remote, "{held}");
    assert_eq!(held["ports"]["reserved"][0]["name"], "web", "{held}");

    let output = hub.run(&["log", "--json", "--machine", "m2", "--all"]);
    assert!(output.status.success(), "{}", printed(&output));
    let entries: Vec<_> = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter::<Value>()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        entries
            .iter()
            .all(|entry| entry["machine"] == queue["machine"]),
        "{entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry["listing"]["kind"] == "daemon_started"),
        "{entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry["listing"]["space_id"] == remote),
        "{entries:?}"
    );
}

#[test]
fn a_coordinator_reads_another_machine_s_whole_log_but_not_unscoped_leases_or_alerts() {
    let tree = tree_across_machines();
    workspace(&tree.laptop, "unrelated");
    let token = scope_of(&tree.hub, &tree.coordinator);
    let leases = tree.hub.ok_from(
        tree.hub.command().env("SHOAL_SCOPE_TOKEN", &token),
        &["leases", "port", "--machine", "laptop"],
    );
    let [held] = leases["listing"].as_array().unwrap().as_slice() else {
        panic!("{leases}");
    };
    assert_eq!(held["workspace"]["id"], tree.child, "{held}");
    let mut command = tree.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let log = tree.hub.output(command.args(["log", "--machine", "m2"]));
    let shown = printed(&log).to_string();
    assert!(
        log.status.success() && shown.contains("unrelated"),
        "{shown}"
    );
    let mut command = tree.hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let denied = tree
        .hub
        .output(command.args(["alert", "list", "--machine", "m2"]));
    assert!(!denied.status.success(), "{}", printed(&denied));
    let reason = printed(&denied).to_string();
    assert!(reason.contains("notifications"), "{reason}");
}

#[test]
fn a_chat_without_a_repository_can_inspect_another_machine() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    let root = hub.root.path();
    let (mut agent, chat) = hub.run_chat_mode(
        "orchestrate",
        "inspect",
        &["--permission", "notifications=direct"],
        |command| {
            command.current_dir(root);
        },
    );
    let token = hub.chat_scope(&chat);
    let chats = hub.ok(&["list", "--no-worktree"]);
    assert_eq!(chats[0]["id"], chat, "{chats}");
    assert_eq!(chats[0]["repository_id"], Value::Null, "{chats}");
    for args in [
        &["queue"][..],
        &["leases"],
        &["log", "--limit", "1", "--all"],
        &["alert", "list"],
    ] {
        let mut command = hub.command();
        command
            .current_dir(root)
            .env("SHOAL_SCOPE_TOKEN", &token)
            .args(args);
        let result = hub.ok_from(&mut command, &["--machine", "m2"]);
        assert_eq!(result["machine"]["name"], "laptop", "{args:?} {result}");
    }
    hub.end_chat_agent(&chat);
    agent.wait().unwrap();
}

#[test]
fn a_machine_log_subscription_delivers_events_after_the_snapshot() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let member = join(&laptop, &hub, "laptop");
    let root = hub.root.path();
    let stream = daemon_client::connect(root);
    let topic = json!({"space": null, "filter": "all", "limit": 1});
    daemon_client::send(
        &stream,
        &json!({
            "protocol": daemon_client::protocol(root), "id": 1,
            "listing_on": {"other": member},
            "method": {"subscribe": {"topics": [], "log": topic}}
        }),
    );
    let snapshot = daemon_client::receive(&stream);
    assert_eq!(snapshot["type"], "records", "{snapshot}");
    laptop.ok(&["config", "reload"]);
    loop {
        let frame = daemon_client::receive(&stream);
        assert_ne!(frame["type"], "error", "{frame}");
        if frame["data"]["record"]["kind"] == "config_reloaded" {
            assert_eq!(frame["type"], "record_changed", "{frame}");
            break;
        }
    }
}
