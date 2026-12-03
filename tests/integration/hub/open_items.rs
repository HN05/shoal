//! A repository's open issues and PRs, which only the hub's machine reads
//! for every machine joined to it.
use std::{
    fs,
    io::{BufRead, BufReader},
};

use serde_json::{Value, json};

use super::{
    directory::{join, machine},
    support::{
        daemon_client,
        fixture::Base,
        forge::{self, github_search},
        git,
    },
};

/// Script `machine`'s forge to list one open issue of `team/app` and no
/// open PRs.
fn list_one_issue(machine: &Base) {
    forge::respond(
        machine.root.path(),
        &json!({
            github_search("repo:team/app is:issue is:open", 1):
                {"body": {"items": [{"number": 4, "title": "Flaky watch", "state": "open",
                    "labels": [{"name": "bug"}]}]}},
            github_search("repo:team/app is:pr is:open", 1): {"body": {"items": []}},
        }),
    );
}

/// The forge requests `machine` sent.
fn forge_requests(machine: &Base) -> Vec<String> {
    let log = machine.root.path().join("forge/requests.jsonl");
    (fs::read_to_string(log).unwrap_or_default().lines())
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["key"].to_string())
        .collect()
}

#[test]
fn a_joined_machine_lists_the_open_items_the_hub_reads() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    forge::install(hub.root.path());
    forge::install(laptop.root.path());
    list_one_issue(&hub);
    git(
        &laptop.repo,
        &["remote", "add", "origin", "https://github.com/team/app.git"],
    );
    let repository = laptop.ok(&["repo", "ls"])[0]["id"].clone();
    join(&laptop, &hub, "laptop");

    let stream = daemon_client::connect(laptop.root.path());
    let protocol = daemon_client::protocol(laptop.root.path());
    let subscribe = json!({"subscribe": {"topics": [], "open_items": [repository]}});
    daemon_client::send(
        &stream,
        &json!({"protocol": protocol, "id": 1, "method": subscribe}),
    );
    let mut frames = BufReader::new(&stream);
    let issue = loop {
        let mut line = String::new();
        frames.read_line(&mut line).unwrap();
        assert!(!line.is_empty(), "the subscription ended");
        let frame: Value = serde_json::from_str(&line).unwrap();
        let records = match frame["type"].as_str() {
            Some("records") => frame["data"].as_array().cloned().unwrap_or_default(),
            Some("record_changed") => vec![frame["data"].clone()],
            _ => Vec::new(),
        };
        let found = records
            .into_iter()
            .find(|record| record["kind"] == "open_item");
        if let Some(found) = found {
            break found;
        }
    };

    assert_eq!(issue["record"]["item"]["number"], 4, "{issue}");
    let laptops = forge_requests(&laptop);
    assert!(laptops.is_empty(), "the laptop read the forge: {laptops:?}");
    let hubs = forge_requests(&hub);
    assert!(
        hubs.iter().any(|key| key.contains("is%3Aissue")),
        "the hub never read the issues: {hubs:?}"
    );
}
