use std::collections::HashSet;

use serde_json::{Value, json};

use super::{
    directory::{give_origin, join, listed, machine, reach, workspace},
    numbers::reroute,
    support::{
        daemon_client,
        fixture::{Base, home},
        shoal_binary,
        wait::wait_for,
    },
};

fn send(machine: &Base, id: &str, text: &str) -> i64 {
    let to = json!({"space": {"space": id}});
    let sent = machine.request(json!({"send_alert": {"wake": true, "to": to, "message": text}}));
    sent["data"]["alerts"][0]
        .as_i64()
        .unwrap_or_else(|| panic!("{sent}"))
}

fn numbers(machine: &Base) -> Vec<i64> {
    let listed = machine
        .request(json!({"list_alerts": {"to": "every", "unread_only": false, "limit": 1000}}));
    (listed["data"]
        .as_array()
        .unwrap_or_else(|| panic!("{listed}"))
        .iter())
    .filter(|alert| alert["machine"].is_null())
    .map(|alert| alert["id"].as_i64().unwrap())
    .collect()
}

#[test]
fn alerts_a_machine_numbers_while_the_hub_is_unreachable_never_share_a_number() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    let (on_hub, on_laptop) = (workspace(&hub, "on-hub"), workspace(&laptop, "on-laptop"));
    reroute(&laptop, Some("false"));
    // Each machine numbers more alerts than the hub keeps spares for it,
    // so the laptop numbers above the highest it knows, which the hub's
    // machine takes too.
    for n in 0..25 {
        send(&laptop, &on_laptop, &format!("laptop {n}"));
        send(&hub, &on_hub, &format!("hub {n}"));
    }
    reroute(&laptop, None);
    let distinct = wait_for("every alert with a number of its own", || {
        let all: Vec<i64> = [&hub, &laptop].iter().flat_map(|m| numbers(m)).collect();
        let distinct: HashSet<i64> = all.iter().copied().collect();
        (all.len() >= 50 && distinct.len() == all.len()).then_some(distinct)
    });
    assert!(distinct.len() >= 50, "{distinct:?}");
}

fn send_up(machine: &Base, id: &str, text: &str) -> i64 {
    let sent = machine
        .request(json!({"send_alert": {"wake": true, "to": "up", "from": id, "message": text}}));
    assert_eq!(sent["data"]["user"], true, "{sent}");
    sent["data"]["alerts"][0]
        .as_i64()
        .unwrap_or_else(|| panic!("{sent}"))
}

fn users_alerts(machine: &Base) -> Vec<Value> {
    let listed =
        machine.request(json!({"list_alerts": {"to": "user", "unread_only": false, "limit": 200}}));
    listed["data"].as_array().cloned().unwrap_or_default()
}

fn shown(machine: &Base, text: &str) -> Value {
    wait_for("the alert", || {
        (users_alerts(machine).into_iter()).find(|alert| alert["message"] == text)
    })
}

#[test]
fn every_machine_shows_the_user_s_alerts_naming_the_machine_that_keeps_them() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    let (on_hub, on_laptop) = (workspace(&hub, "on-hub"), workspace(&laptop, "on-laptop"));
    let follow = daemon_client::connect(hub.root.path());
    let protocol = daemon_client::protocol(hub.root.path());
    let watch = json!({"watch_alerts": {"keep_unread": true, "after": {"here": 0}}});
    daemon_client::send(
        &follow,
        &json!({"protocol": protocol, "id": 1, "method": watch}),
    );
    let next = || daemon_client::receive(&follow);
    assert_eq!(next()["type"], "ok");
    let from_laptop = send_up(&laptop, &on_laptop, "from the laptop");
    let from_hub = send_up(&hub, &on_hub, "from the hub");
    let there = shown(&hub, "from the laptop");
    assert_eq!(
        (&there["id"], &there["machine"]["name"]),
        (&json!(from_laptop), &json!("laptop")),
        "{there}"
    );
    let here = shown(&laptop, "from the hub");
    assert_eq!(here["id"], from_hub, "{here}");
    assert!(here["machine"]["name"].is_string(), "{here}");
    let followed = wait_for("the followed alert", || {
        let response = next();
        (response["data"]["message"] == "from the laptop").then_some(response)
    });
    assert_eq!(followed["data"]["machine"]["name"], "laptop", "{followed}");
    let own = shown(&laptop, "from the laptop");
    assert!(own["machine"].is_null(), "{own}");
}

#[test]
fn a_revoked_machine_s_alerts_leave_the_other_machines() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    let on_laptop = workspace(&laptop, "on-laptop");
    send_up(&laptop, &on_laptop, "from the laptop");
    shown(&hub, "from the laptop");
    hub.ok(&["network", "revoke", "laptop"]);
    wait_for("the laptop's alert to go", || {
        let alerts = users_alerts(&hub);
        (!alerts
            .iter()
            .any(|alert| alert["message"] == "from the laptop"))
        .then_some(())
    });
}

fn own_once(machine: &Base, text: &str, ready: impl Fn(Option<&Value>) -> bool) -> Option<Value> {
    wait_for("the machine's own alert", || {
        let alerts = users_alerts(machine);
        let own =
            (alerts.iter()).find(|alert| alert["message"] == text && alert["machine"].is_null());
        ready(own).then(|| own.cloned())
    })
}

#[test]
fn reading_another_machine_s_alert_reads_it_where_it_is_kept() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let on_laptop = workspace(&laptop, "on-laptop");
    send_up(&laptop, &on_laptop, "from the laptop");
    let copy = shown(&hub, "from the laptop");
    let elsewhere = json!({ laptop_id: [{"id": copy["id"], "seq": copy["seq"]}] });
    let marked = hub.request(json!({"mark_alerts_read": {"alerts": [], "elsewhere": elsewhere}}));
    assert_ne!(marked["type"], "error", "{marked}");
    own_once(&laptop, "from the laptop", |own| {
        own.is_some_and(|alert| alert["read"] == true)
    });
}

#[test]
fn a_clear_reaches_an_offline_machine_and_leaves_what_it_recorded_since() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    let on_laptop = workspace(&laptop, "on-laptop");
    send_up(&laptop, &on_laptop, "before the clear");
    shown(&hub, "before the clear");
    reroute(&laptop, Some("false"));
    hub.ok(&["alert", "clear"]);
    send_up(&laptop, &on_laptop, "after the clear");
    reroute(&laptop, None);
    shown(&hub, "after the clear");
    own_once(&laptop, "before the clear", |own| own.is_none());
    assert!(own_once(&laptop, "after the clear", |own| own.is_some()).is_some());
    let shown_on_hub = users_alerts(&hub);
    assert!(
        !shown_on_hub
            .iter()
            .any(|alert| alert["message"] == "before the clear"),
        "{shown_on_hub:?}"
    );
}

#[test]
fn a_sender_that_moved_withdraws_its_alert_from_the_machine_that_keeps_it() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    reach(&laptop, &hub);
    let sender = workspace(&laptop, "sender");
    let id = send_up(&laptop, &sender, "from the sender");
    let moved = laptop.ok(&["move", "--ssh", "hub", &sender, "--shoal", shoal_binary()]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    shown(&hub, "from the sender");
    let withdraw = json!({"withdraw_alert": {"id": id, "from": sender}});
    reroute(&laptop, Some("false"));
    wait_for("the hub to see the laptop offline", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|m| m["name"] == "laptop")?;
        (laptop["connected"] == false).then_some(())
    });
    let refused = hub.request(withdraw.clone());
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(
        refused["data"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("laptop") && m.contains("offline")),
        "{refused}"
    );
    reroute(&laptop, None);
    let withdrawn = hub.request(withdraw);
    assert_eq!(withdrawn["data"]["id"], id, "{withdrawn}");
    own_once(&laptop, "from the sender", |own| own.is_none());
}

fn space_alerts(machine: &Base, id: &str) -> Vec<Value> {
    let to = json!({"space": {"space": id}});
    let listed =
        machine.request(json!({"list_alerts": {"to": to, "unread_only": false, "limit": 50}}));
    (listed["data"].as_array().cloned()).unwrap_or_else(|| panic!("{listed}"))
}

fn with_text<'a>(alerts: &'a [Value], text: &str) -> &'a Value {
    (alerts.iter())
        .find(|alert| alert["message"] == text)
        .unwrap_or_else(|| panic!("no alert {text:?} in {alerts:?}"))
}

#[test]
fn a_space_s_listing_marks_and_withdraws_only_on_the_machine_that_answered_it() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let desk = Base::start(home(), "", "desk-app", &[]);
    let laptop_id = join(&laptop, &hub, "laptop");
    let desk_id = join(&desk, &hub, "desk");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    listed(&hub, &work, &laptop_id);
    send(&hub, &work, "read where listed");
    let printed = hub.ok(&["alert", "list", "--space", &work]);
    let shown = with_text(printed.as_array().unwrap(), "read where listed");
    assert_eq!(shown["machine"]["name"], "laptop", "{shown}");
    let there = space_alerts(&laptop, &work);
    assert_eq!(with_text(&there, "read where listed")["read"], true);

    let id = send(&hub, &work, "listed before the move");
    let alerts = space_alerts(&hub, &work);
    let shown = with_text(&alerts, "listed before the move").clone();
    assert_eq!(shown["machine"]["id"], laptop_id.as_str(), "{shown}");
    let moved = hub.ok(&["move", &work, "--machine", "desk"]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    listed(&hub, &work, &desk_id);

    let marked = json!({"id": id, "seq": shown["seq"]});
    let on = json!({"listed": {"space": work, "machine": laptop_id}});
    let mark = hub.request(json!({"mark_alerts_read": {"alerts": [marked], "on": on}}));
    let left = |refused: &Value| {
        refused["type"] == "error"
            && (refused["data"]["message"].as_str())
                .is_some_and(|message| message.contains("left the machine that listed"))
    };
    assert!(left(&mark), "{mark}");
    let place = json!({"seq": shown["seq"], "machine": laptop_id, "space": work});
    let withdraw = hub.request(json!({"withdraw_alert": {"id": id, "shown": place}}));
    assert!(left(&withdraw), "{withdraw}");
    let kept = space_alerts(&desk, &work);
    assert!(!kept.is_empty() && kept.iter().all(|alert| alert["read"] == false));
}

#[test]
fn a_machine_listing_marks_only_the_users_shown_alerts_and_keeps_offline_copies() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    let local = workspace(&hub, "here");
    let remote = workspace(&laptop, "there");
    send_up(&hub, &local, "local");
    send_up(&laptop, &remote, "first");
    shown(&hub, "first");
    send_up(&laptop, &remote, "second");
    shown(&hub, "second");

    let all = hub.ok(&["alert", "list", "--machine", "m2", "--all"]);
    assert_eq!(all["machine"]["name"], "laptop", "{all}");
    assert!(
        all["listing"]
            .as_array()
            .unwrap()
            .iter()
            .all(|alert| alert["machine"]["name"] == "laptop"),
        "{all}"
    );
    let one = hub.ok(&[
        "alert",
        "list",
        "--machine",
        "m2",
        "--unread",
        "--limit",
        "1",
    ]);
    assert_eq!(one["listing"][0]["message"], "first", "{one}");
    own_once(&laptop, "first", |alert| {
        alert.is_some_and(|a| a["read"] == true)
    });
    assert_eq!(shown(&hub, "local")["read"], false);
    assert_eq!(shown(&laptop, "second")["read"], false);

    super::selection::offline(&hub, &laptop);
    let copies = hub.ok(&["alert", "list", "--machine", "m2", "--keep-unread"]);
    assert_eq!(copies["machine"]["online"], false, "{copies}");
    assert!(
        copies["listing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|alert| alert["message"] == "second"),
        "{copies}"
    );
    for command in ["leases", "queue", "log"] {
        let output = hub.run(&[command, "--machine", "m2", "--json"]);
        assert!(!output.status.success(), "{}", super::printed(&output));
        let error: Value = serde_json::from_slice(&output.stderr)
            .unwrap_or_else(|_| panic!("{}", super::printed(&output)));
        let message = error["error"]["message"].as_str().unwrap();
        assert!(message.contains("machine laptop is offline"), "{message}");
    }
}

#[test]
fn an_alert_to_a_set_across_machines_keeps_one_number_and_is_withdrawn_from_each() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let here = workspace(&hub, "here");
    let (there, reading) = (workspace(&laptop, "there"), workspace(&laptop, "reading"));
    for remote in [&there, &reading] {
        listed(&hub, remote, &laptop_id);
    }
    let to = json!({"spaces": {"spaces": [here, there, reading]}});
    let sent = hub.request(json!({"send_alert": {"to": to, "message": "Rebase onto main"}}));
    let [number] = &sent["data"]["alerts"].as_array().unwrap()[..] else {
        panic!("{sent}");
    };
    for (machine, space) in [(&hub, &here), (&laptop, &there), (&laptop, &reading)] {
        let alerts = space_alerts(machine, space);
        assert_eq!(with_text(&alerts, "Rebase onto main")["id"], *number);
    }
    let shown = laptop.ok(&["alert", "list", "--space", &reading]);
    with_text(shown.as_array().unwrap(), "Rebase onto main");

    // The laptop keeps a copy alone, so its withdrawal goes to the hub's
    // machine, which numbers the alert.
    let withdrawn = laptop.request(json!({"withdraw_alert": {"id": number}}));
    let ids = |spaces: &Value| -> HashSet<String> {
        (spaces.as_array().into_iter().flatten())
            .map(|space| space["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        ids(&withdrawn["data"]["spaces"]),
        HashSet::from([here.clone(), there.clone()]),
        "{withdrawn}"
    );
    assert_eq!(
        ids(&withdrawn["data"]["read_by"]),
        HashSet::from([reading.clone()]),
        "{withdrawn}"
    );
    assert!(space_alerts(&hub, &here).is_empty());
    assert!(space_alerts(&laptop, &there).is_empty());
    let kept = space_alerts(&laptop, &reading);
    assert_eq!(with_text(&kept, "Rebase onto main")["read"], true);
}

#[test]
fn an_offline_machine_drops_a_withdrawn_alert_once_it_connects() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let (here, there) = (workspace(&hub, "here"), workspace(&laptop, "there"));
    listed(&hub, &there, &laptop_id);
    let to = json!({"spaces": {"spaces": [here, there]}});
    let send = |text: &str| {
        let sent = hub.request(json!({"send_alert": {"to": to, "message": text}}));
        sent["data"]["alerts"][0]
            .as_i64()
            .unwrap_or_else(|| panic!("{sent}"))
    };
    let withdrawn = send("Withdrawn while offline");
    super::selection::offline(&hub, &laptop);
    let answer = hub.request(json!({"withdraw_alert": {"id": withdrawn}}));
    assert_eq!(answer["data"]["waiting"][0]["name"], "laptop", "{answer}");
    let kept = send("Sent while offline");
    reroute(&laptop, None);
    let alerts = wait_for("the alert sent while the laptop was offline", || {
        let alerts = space_alerts(&laptop, &there);
        (alerts.iter())
            .any(|alert| alert["message"] == "Sent while offline")
            .then_some(alerts)
    });
    let numbers: Vec<_> = alerts.iter().map(|alert| alert["id"].clone()).collect();
    assert_eq!(numbers, [json!(kept)], "{alerts:?}");
}

#[test]
fn a_sender_hears_who_read_its_alert_on_a_machine_that_went_offline() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let (here, there) = (workspace(&hub, "here"), workspace(&laptop, "there"));
    listed(&hub, &there, &laptop_id);
    let to = json!({"spaces": {"spaces": [here, there]}});
    let sent = hub.request(json!({"send_alert": {"to": to, "message": "Rebase onto main"}}));
    let number = &sent["data"]["alerts"][0];
    laptop.ok(&["alert", "list", "--space", &there]);
    wait_for("the hub's machine to hear that the laptop read it", || {
        let log = String::from_utf8(hub.run(&["daemon", "dump"]).stdout).unwrap();
        (log.lines())
            .any(|entry| entry.contains("read_by") && entry.contains(&there))
            .then_some(())
    });
    super::selection::offline(&hub, &laptop);
    let withdrawn = hub.request(json!({"withdraw_alert": {"id": number}}));
    let data = &withdrawn["data"];
    assert_eq!(data["spaces"][0]["id"], here, "{withdrawn}");
    assert_eq!(data["read_by"][0]["id"], there, "{withdrawn}");
    assert!(data["waiting"].is_null(), "{withdrawn}");
}
