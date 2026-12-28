use serde_json::{Value, json};

use super::{
    directory::{join, listed, machine, workspace},
    numbers::reroute,
    support::{
        fixture::{Base, details, shown_section},
        printed,
        wait::wait_for,
    },
};

/// The hub and a laptop joined to it, with a workspace on the laptop, by
/// its selector, such as `s3`, and the laptop's, such as `m2`.
fn laptop_space() -> (Base, Base, String, String, String) {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let there = workspace(&laptop, "on-laptop");
    let space = format!("s{}", listed(&hub, &there, &laptop_id)["number"]);
    let members = hub.ok(&["network", "ls"])["members"].clone();
    let member = (members.as_array().unwrap().iter()).find(|member| member["id"] == laptop_id);
    let laptop_selector = format!("m{}", member.unwrap()["number"]);
    (hub, laptop, there, space, laptop_selector)
}

fn offline(hub: &Base, laptop: &Base) {
    reroute(laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
}

fn has_section(overview: &Value, section: &str) -> bool {
    let sections = overview["sections"].as_array().cloned().unwrap_or_default();
    (sections.iter()).any(|summary| summary["section"] == section)
}

#[test]
fn another_machine_s_space_shows_its_sections_in_its_overview_and_by_path() {
    let (hub, _laptop, _there, space, _) = laptop_space();
    let overview = details(&hub.ok(&["view", &space]))[0].clone();
    assert_eq!(overview["unread"], Value::Null, "{overview}");
    assert!(has_section(&overview, "cleanup"), "{overview}");
    assert!(has_section(&overview, "log"), "{overview}");
    let log = shown_section(&hub.ok(&["view", &format!("{space}/log")]));
    assert!(
        log["entries"]
            .as_array()
            .is_some_and(|entries| !entries.is_empty()),
        "{log}"
    );
}

#[test]
fn an_offline_machine_s_space_keeps_its_header_and_names_the_failure_once() {
    let (hub, laptop, there, space, laptop_selector) = laptop_space();
    offline(&hub, &laptop);
    let notice = format!("{space} runs on {laptop_selector}, which is offline");
    let overview = details(&hub.ok(&["view", &space]))[0].clone();
    assert_eq!(overview["line"]["selector"], space.as_str(), "{overview}");
    assert_eq!(overview["sections"], Value::Null, "{overview}");
    let unread = overview["unread"].as_array().unwrap();
    let [failure] = unread.as_slice() else {
        panic!("one failure for every section: {overview}");
    };
    assert_eq!(failure["code"], "machine_unreachable", "{overview}");
    assert_eq!(failure["error"], notice.as_str(), "{overview}");
    assert!(
        failure["sections"].as_array().unwrap().len() > 1,
        "{overview}"
    );

    let text = hub.run(&["view", &space]);
    assert!(text.status.success(), "{}", printed(&text));
    let shown = String::from_utf8_lossy(&text.stdout);
    assert_eq!(shown.matches("not read").count(), 1, "{shown}");
    assert!(shown.contains(&notice), "{shown}");
    assert!(!shown.contains(&there), "the space's ID leaked: {shown}");

    let refused = hub.run(&["view", &format!("{space}/progress")]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains(&notice), "{error}");
}

#[test]
fn a_scope_that_reads_no_other_space_reads_no_section_of_another_machine_s_space() {
    let (hub, _laptop, _there, space, _) = laptop_space();
    hub.ok(&["config", "set", "permissions.read_any_space", "deny"]);
    let own = workspace(&hub, "own");
    let issued = hub.request(json!({"issue_scope": {"space": own}}));
    let token = issued["data"].as_str().unwrap();
    for path in [space.clone(), format!("{space}/log")] {
        let mut command = hub.command();
        command
            .env("SHOAL_SCOPE_TOKEN", token)
            .args(["--json", "view", &path]);
        let refused = command.output().unwrap();
        assert!(!refused.status.success(), "{path}: {}", printed(&refused));
    }
}

#[test]
fn the_machine_that_runs_a_space_refuses_its_sections_to_a_scope_that_cannot_read_it() {
    let (_hub, laptop, there, _, _) = laptop_space();
    laptop.ok(&["config", "set", "permissions.read_any_space", "deny"]);
    let own = workspace(&laptop, "own");
    let issued = laptop.request(json!({"issue_scope": {"space": own}}));
    let token = issued["data"].as_str().unwrap();
    let every = json!({"read_space_sections": {"space": there}});
    let one = json!({"read_space_section": {"space": there, "section": "log"}});
    for read in [every, one] {
        let answered = laptop.request(read.clone());
        assert_ne!(answered["type"], "error", "{read}: {answered}");
        let refused = laptop.request_as(read.clone(), Some(token));
        assert_eq!(refused["type"], "error", "{read}: {refused}");
    }
}

#[test]
fn a_catalog_path_of_another_machine_s_space_reads_only_its_kind() {
    let (hub, laptop, there, space, _) = laptop_space();
    let read = json!({"read_space_section": {
        "space": there, "section": "catalog", "entry": "ports",
    }});
    let answered = laptop.request(read).to_string();
    assert!(answered.contains("\"ports\":{"), "{answered}");
    assert!(!answered.contains("\"simulators\""), "{answered}");
    let ports = shown_section(&hub.ok(&["view", &format!("{space}/catalog/ports")]));
    assert!(ports["ports"]["configured"].is_object(), "{ports}");
}

#[test]
fn another_machine_lists_the_leases_of_the_spaces_the_caller_reads() {
    let (hub, laptop, there, space, laptop_selector) = laptop_space();
    laptop.ok(&["acquire", "port", "web", "--space", &there]);
    let own = workspace(&hub, "own");
    let issued = hub.request(json!({"issue_scope": {"space": own}}));
    let token = issued["data"].as_str().unwrap();
    let path = format!("{laptop_selector}/ports");
    let holders = || {
        let mut command = hub.command();
        let views = hub.ok_from(command.env("SHOAL_SCOPE_TOKEN", token), &["view", &path]);
        let holders = shown_section(&views)["spaces"].clone();
        (holders.as_array().unwrap().iter())
            .map(|held| {
                let port = &held["leases"]["ports"][0]["name"];
                format!(
                    "{}/{}",
                    held["space"].as_str().unwrap(),
                    port.as_str().unwrap()
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(holders(), [format!("{space}/web")]);
    hub.ok(&["config", "set", "permissions.read_any_space", "deny"]);
    assert_eq!(holders(), Vec::<String>::new());
}

#[test]
fn an_offline_machine_s_leases_say_that_it_is_unreachable() {
    let (hub, laptop, _, _, laptop_selector) = laptop_space();
    offline(&hub, &laptop);
    let path = format!("{laptop_selector}/leases");
    let refused = hub.output(hub.command().args(["--json", "view", &path]));
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["error"]["code"], "machine_unreachable", "{error}");
    let notice = format!("{laptop_selector} is offline");
    assert_eq!(error["error"]["message"], notice.as_str(), "{error}");
}
