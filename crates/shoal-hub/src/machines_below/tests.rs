use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use serde_json::{Value, json};
use shoal_core::config::Config;
use shoal_protocol::hub::link::Reply;

use super::*;
use crate::{
    stand_in::{self, StandIn},
    test_support::join_stand_in,
};

fn machine(id: &str) -> Value {
    json!({
        "id": id, "number": 1, "kind": "machine", "name": id, "version": null,
        "joined_at": 0, "last_seen": 0, "connected": true, "hub": false
    })
}

fn space(machine: &str, id: &str, parent: &str, hidden: bool) -> Value {
    json!({
        "machine": machine, "id": id, "number": 1, "name": id, "status": "working",
        "parent": parent, "hidden": hidden, "reported_at": 0
    })
}

fn directory(spaces: Vec<Value>) -> Directory {
    let machines = ["here", "laptop", "studio", "desk"].map(machine);
    serde_json::from_value(json!({ "machines": machines, "spaces": spaces })).unwrap()
}

fn names(machines: Vec<Member>) -> Vec<String> {
    let mut names: Vec<String> = machines.into_iter().map(|member| member.name).collect();
    names.sort();
    names
}

fn moved() -> SpaceId {
    SpaceId::from("moved".to_owned())
}

#[test]
fn each_other_machine_with_a_space_at_or_below_the_moved_one_is_listed_once() {
    let directory = directory(vec![
        space("here", "moved", SpaceId::ROOT, false),
        space("laptop", "child", "moved", false),
        space("laptop", "grandchild", "child", false),
        space("studio", "task", "child", true),
        space("desk", "aside", SpaceId::ROOT, false),
        space("here", "own", "moved", false),
    ]);
    let here = MemberId::from("here".to_owned());
    let below = machines_below(&directory, &here, &moved());
    assert_eq!(names(below), ["laptop", "studio"]);
}

#[tokio::test]
async fn a_hub_that_cannot_be_read_fails_though_the_tree_last_learned_lacks_a_space_below() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let learned = directory(vec![space("here", "moved", SpaceId::ROOT, false)]);
    let calls = Arc::new(AtomicUsize::default());
    let count = calls.clone();
    let _link = join_stand_in(&hub, "here", move |_| {
        match count.fetch_add(1, Ordering::Relaxed) {
            0 => Reply::Directory(learned.clone()),
            _ => Reply::Left,
        }
    })
    .await;
    let daemon = StandIn::default();

    assert!(
        hub.machines_below(&daemon, &moved())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(hub.recall_tree().is_some());
    let unread = hub.machines_below(&daemon, &moved()).await;

    assert!(unread.is_err(), "{unread:?}");
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn a_machine_that_joined_no_hub_has_no_other_machine_below() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;

    let below = hub.machines_below(&StandIn::default(), &moved()).await;

    assert!(below.unwrap().is_empty());
}
