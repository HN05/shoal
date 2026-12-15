use serde_json::json;

use super::*;
use crate::model::Everywhere;
use crate::protocol::{Body, Response};

fn everywhere(view: HubView) -> Everywhere {
    Everywhere {
        elsewhere: Some(view),
        ..Everywhere::default()
    }
}

#[test]
fn a_view_larger_than_a_frame_arrives_in_pages_whole() {
    let spaces: Vec<Listed> = (0..2_000)
        .map(|index| {
            serde_json::from_value(json!({
                "machine": "laptop",
                "id": format!("space-{index}"),
                "number": index,
                "name": format!("space {index}"),
                "status": "working",
                "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
                "worktree": {},
            }))
            .unwrap()
        })
        .collect();
    let view = HubView {
        machine: MemberId::from("desk".to_owned()),
        directory: Directory {
            machines: Vec::new(),
            spaces,
            conflicts: Vec::new(),
            repositories: Vec::new(),
            kept: Vec::new(),
            pooled: Vec::new(),
            claimed: Vec::new(),
        },
        below_elsewhere: vec![(
            shoal_ids::space_ids::SpaceId::from("here".to_owned()),
            shoal_ids::space_ids::SpaceId::from("space-1".to_owned()),
        )],
    };
    let frames = Response::new(1, Body::SpacesEverywhere(everywhere(view).into_parts()))
        .frames()
        .unwrap();
    assert!(frames.len() > 1);
    let mut frames = frames.into_iter();
    let mut body = frames.next().unwrap().body;
    for frame in frames {
        assert!(crate::protocol::frame(&frame).is_ok());
        body.extend(frame.body).unwrap();
    }
    let Body::SpacesEverywhere(parts) = body else {
        panic!("expected the spaces on every machine");
    };
    let view = Everywhere::from_parts(parts).unwrap().elsewhere.unwrap();
    assert_eq!(view.machine.as_str(), "desk");
    assert_eq!(view.directory.spaces.len(), 2_000);
    assert_eq!(view.directory.spaces[1_999].space.id.as_str(), "space-1999");
    assert_eq!(view.below_elsewhere[0].1.as_str(), "space-1");
}

#[test]
fn a_space_whose_threads_fill_more_than_a_frame_arrives_whole() {
    let threads: Vec<serde_json::Value> = (1..=6)
        .map(|item| {
            json!({
                "id": item, "space_number": 4, "item": item, "space_id": "remote", "space": "big",
                "kind": "question", "name": "Which?", "opener": "space",
                "holder": {"kind": "user"}, "created_at": 0,
                "posts": [{
                    "id": item, "number": item, "created_at": 0, "side": "opener", "sender": "space",
                    "text": "x".repeat(16_000),
                }],
            })
        })
        .collect();
    let listed: Listed = serde_json::from_value(json!({
        "machine": "laptop",
        "id": "remote",
        "number": 4,
        "name": "big",
        "status": "needs-input",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        "threads": threads,
    }))
    .unwrap();
    let view = HubView {
        machine: MemberId::from("desk".to_owned()),
        directory: Directory {
            machines: Vec::new(),
            spaces: vec![listed],
            conflicts: Vec::new(),
            repositories: Vec::new(),
            kept: Vec::new(),
            pooled: Vec::new(),
            claimed: Vec::new(),
        },
        below_elsewhere: Vec::new(),
    };
    let mut frames = Response::new(1, Body::SpacesEverywhere(everywhere(view).into_parts()))
        .frames()
        .unwrap()
        .into_iter();
    let mut body = frames.next().unwrap().body;
    for frame in frames {
        body.extend(frame.body).unwrap();
    }
    let Body::SpacesEverywhere(parts) = body else {
        panic!("expected the spaces on every machine");
    };
    let view = Everywhere::from_parts(parts).unwrap().elsewhere.unwrap();
    assert_eq!(view.directory.spaces.len(), 1);
    assert_eq!(view.directory.spaces[0].space.threads.len(), 6);
}

#[test]
fn a_thread_reported_under_a_space_that_numbers_it_but_did_not_open_it_arrives_there() {
    let thread = json!({
        "id": 1, "space_number": 4, "item": 2, "space_id": "origin", "space": "origin",
        "kind": "question", "name": "Which?", "opener": "space",
        "holder": {"kind": "user"}, "created_at": 0, "posts": [],
        "numbers": [
            {"space_id": "origin", "space_number": 3, "item": 1},
            {"space_id": "remote", "space_number": 4, "item": 2},
        ],
    });
    let listed: Listed = serde_json::from_value(json!({
        "machine": "laptop", "id": "remote", "number": 4, "name": "holder",
        "status": "needs-input",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        "threads": [thread],
    }))
    .unwrap();
    let view = HubView {
        machine: MemberId::from("desk".to_owned()),
        directory: Directory {
            spaces: vec![listed],
            ..Directory::default()
        },
        below_elsewhere: Vec::new(),
    };
    let back = HubView::from_parts(view.into_parts()).unwrap().unwrap();
    assert_eq!(back.directory.spaces[0].space.threads.len(), 1);
}

fn member(id: &str, name: &str) -> Member {
    Member {
        id: id.into(),
        number: Default::default(),
        name: name.into(),
        version: None,
        joined_at: UnixTime::from_seconds(0),
        last_seen: None,
        connected: true,
        restarting_until: None,
        hub: false,
        availability: None,
        capacity: None,
        speeds: Default::default(),
        exclusive: None,
        unreported: None,
    }
}

fn directory(members: Vec<Member>) -> Directory {
    Directory {
        machines: members,
        ..Directory::default()
    }
}

#[test]
fn a_machine_is_named_by_its_id_or_a_name_only_it_has() {
    let machine = member;
    let directory = directory(vec![
        machine("m1", "laptop"),
        machine("m2", "desk"),
        machine("m3", "desk"),
    ]);
    assert_eq!(directory.named_machine("m3").unwrap().id.as_str(), "m3");
    assert_eq!(directory.named_machine("laptop").unwrap().id.as_str(), "m1");
    assert!(directory.named_machine("desk").is_err());
    assert!(directory.named_machine("server").is_err());
}

#[test]
fn a_selector_of_digits_names_a_machine_by_its_number_only() {
    let numbered = |id, name, number: u32| Member {
        number: number.into(),
        ..member(id, name)
    };
    let directory = directory(vec![numbered("m1", "laptop", 1), numbered("m2", "1", 2)]);
    assert_eq!(directory.named_machine("2").unwrap().id.as_str(), "m2");
    assert_eq!(directory.named_machine("1").unwrap().id.as_str(), "m1");
    assert!(directory.named_machine("3").is_err());
}

#[test]
fn lists_and_pickers_show_a_hidden_space_only_when_asked() {
    let listed = |id: &str, hidden: bool| -> Listed {
        serde_json::from_value(json!({
            "machine": "laptop",
            "id": id,
            "number": 1,
            "name": id,
            "status": "working",
            "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
            "hidden": hidden,
        }))
        .unwrap()
    };
    let directory = Directory {
        spaces: vec![listed("notes", false), listed("seed", true)],
        ..Directory::default()
    };
    let shown = |hidden| -> Vec<String> {
        (directory.shown_spaces(hidden))
            .map(|listed| listed.space.id.to_string())
            .collect()
    };
    assert_eq!(shown(HiddenSpaces::Left), ["notes"]);
    assert_eq!(shown(HiddenSpaces::Shown), ["notes", "seed"]);
}

#[test]
fn a_view_carries_the_spaces_that_wait_in_the_pool() {
    let hub = MemberId::from("hub".to_owned());
    let pooled = crate::test_support::pooled_task("pooled", 4, "laptop", (None, 0))
        .listed(&hub, crate::time::UnixTime::from_seconds(0));
    let view = HubView {
        machine: MemberId::from("desk".to_owned()),
        directory: Directory {
            pooled: vec![pooled],
            ..Directory::default()
        },
        below_elsewhere: Vec::new(),
    };
    let back = HubView::from_parts(view.into_parts()).unwrap().unwrap();
    let ids: Vec<&str> = (back.directory.pooled.iter())
        .map(|listed| listed.space.id.as_str())
        .collect();
    assert_eq!(ids, ["pooled"]);
}
