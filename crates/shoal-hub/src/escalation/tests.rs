use serde_json::json;

use super::*;

#[test]
fn a_space_is_offline_since_its_machine_was_last_seen() {
    let machine = |id: &str, connected: bool, last_seen: Option<u64>| {
        json!({
            "id": id, "number": 1, "kind": "machine", "name": id, "version": null, "joined_at": 10,
            "last_seen": last_seen, "connected": connected, "hub": false,
        })
    };
    let restarting = |id: &str, until: u64| {
        let mut machine = machine(id, false, Some(40));
        machine["restarting_until"] = json!(until);
        machine
    };
    let listed = |id: &str, machine: &str| {
        json!({
            "machine": machine,
            "id": id,
            "number": 1,
            "name": id,
            "status": "working",
            "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        })
    };
    let directory: Directory = serde_json::from_value(json!({
        "machines": [
            machine("desk", true, Some(50)),
            machine("laptop", false, Some(40)),
            machine("phone", false, None),
            restarting("studio", 900),
            restarting("tablet", 1200),
        ],
        "spaces": [
            listed("here", "desk"),
            listed("away", "laptop"),
            listed("never", "phone"),
            listed("restarted", "studio"),
            listed("restarting", "tablet"),
        ],
    }))
    .unwrap();
    let offline = offline_since(&directory, UnixTime::from_seconds(1000));
    let since = |id: &str| offline.get(&SpaceId::from(id.to_owned())).copied();
    assert_eq!(since("here"), None);
    assert_eq!(since("away"), Some(UnixTime::from_seconds(40)));
    assert_eq!(since("never"), Some(UnixTime::from_seconds(10)));
    assert_eq!(since("restarted"), Some(UnixTime::from_seconds(900)));
    assert_eq!(since("restarting"), None);
}

#[test]
fn a_decider_elsewhere_that_lost_its_agent_or_went_passes_its_requests_on() {
    let machine = |id: &str, connected: bool| {
        json!({
            "id": id, "number": 2, "kind": "machine", "name": id, "version": null, "joined_at": 0,
            "last_seen": 100, "connected": connected, "hub": false,
        })
    };
    let listed = |id: &str, machine: &str, agent: bool| {
        json!({
            "machine": machine,
            "id": id,
            "number": 1,
            "name": id,
            "status": "working",
            "agent": agent,
            "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        })
    };
    let directory: Directory = serde_json::from_value(json!({
        "machines": [machine("desk", true), machine("laptop", false), machine("here", true)],
        "spaces": [
            listed("working", "desk", true),
            listed("stopped", "desk", false),
            listed("away", "laptop", true),
            listed("mine", "here", true),
        ],
    }))
    .unwrap();
    let own = shoal_ids::member_ids::MemberId::from("here".to_owned());
    let deciders = Deciders {
        own: &own,
        directory: &directory,
        now: UnixTime::from_seconds(1000),
        after: Duration::from_secs(600),
    };
    let unavailable = |id: &str, created: i64| {
        deciders.unavailable(
            &SpaceId::from(id.to_owned()),
            UnixTime::from_seconds(created),
        )
    };
    assert!(!unavailable("working", 0));
    assert!(!unavailable("mine", 0));
    assert!(unavailable("stopped", 990));
    assert!(unavailable("removed", 990));
    assert!(unavailable("away", 0));
    assert!(!unavailable("away", 500));
    let routed = |decider: &str| super::candidates::tests::request("request", decider);
    assert!(deciders.lists(&routed("stopped")));
    assert!(deciders.lists(&routed("away")));
    assert!(!deciders.lists(&routed("removed")));
}

pub(super) fn escalations() -> Vec<Escalated> {
    vec![Escalated {
        space_id: "space-1".into(),
        number: 2,
        created_at: UnixTime::from_seconds(1_700_000_000),
    }]
}

pub(super) fn thread(holder: &str) -> Thread {
    serde_json::from_value(json!({
        "id": 1, "space_number": 1, "item": 1, "space_id": "chat", "space": "chat",
        "kind": "question", "name": "Which database?", "opener": "user",
        "holder": {"kind": "space", "id": holder}, "created_at": 0,
        "posts": [{"id": 1, "number": 1, "side":"opener", "sender":"user", "created_at": 120, "text":"Which?"}]
    })).unwrap()
}

pub(super) fn directory() -> Directory {
    serde_json::from_value(json!({
        "machines": [{
            "id": "desk", "number": 2, "kind": "machine", "name": "desk", "version": null,
            "joined_at": 0, "last_seen": 100, "connected": false, "hub": false
        }],
        "spaces": [{
            "machine": "desk", "id": "holder", "number": 2, "name": "holder",
            "status": "working", "agent": true, "parent": SpaceId::ROOT, "reported_at": 0
        }]
    }))
    .unwrap()
}

#[test]
fn a_waiting_turn_counts_from_the_later_of_the_post_and_the_restart_window() {
    let own = shoal_ids::member_ids::MemberId::from("here".to_owned());
    let due = |directory: &Directory, now| {
        let batch = Batch {
            requests: Vec::new(),
            waiting: vec![Waiting::of(thread("holder")).unwrap()],
        };
        let deciders = Deciders {
            own: &own,
            directory,
            now: UnixTime::from_seconds(now),
            after: SWEEP,
        };
        !deciders.due(batch).is_empty()
    };
    let mut directory = directory();
    assert!(!due(&directory, 179));
    assert!(due(&directory, 180));
    directory.machines[0].restarting_until = Some(UnixTime::from_seconds(240));
    assert!(!due(&directory, 239));
    assert!(!due(&directory, 299));
    assert!(due(&directory, 300));
    directory.machines[0].connected = true;
    assert!(!due(&directory, 400));
}
