use serde_json::json;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::threads::{Holder, NewPost, Post, Side, ThreadKind};

use crate::time::UnixTime;

use super::*;

fn subject(numbered: bool) -> Subject {
    Subject {
        space_id: SpaceId::from("work"),
        number: numbered.then(|| ItemNumber {
            space: SpaceNumber::new(3),
            item: 1,
        }),
        name: "Which database?".into(),
    }
}

fn shown(event: Option<SpaceEvent>) -> serde_json::Value {
    serde_json::to_value(event).unwrap()
}

fn space(name: Option<&str>) -> ThreadSpace {
    ThreadSpace {
        id: SpaceId::from("fix"),
        name: name.map(SpaceName::from),
        number: None,
    }
}

#[test]
fn a_thread_its_space_no_longer_numbers_records_nothing() {
    assert!(opened(&subject(false)).is_none());
    assert!(resolved(&subject(false), Some(&Outcome::Answered)).is_none());
}

#[test]
fn a_resolution_names_its_outcome_and_a_reopening_none() {
    let thread = json!({"space_number": 3, "item": 1, "number": "3.1", "name": "Which database?"});
    assert_eq!(
        shown(resolved(&subject(true), Some(&Outcome::Answered))),
        json!({"kind": "thread_resolved",
            "thread": {"space_number": 3, "item": 1, "number": "3.1", "name": "Which database?",
                "outcome": "answered"}})
    );
    assert_eq!(
        shown(resolved(&subject(true), None)),
        json!({"kind": "thread_resolved", "thread": thread})
    );
}

#[test]
fn a_post_names_its_sender_and_a_forward_whom_it_went_to() {
    let fix = space(Some("fix"));
    let post = Posted {
        text: "Postgres?",
        sender: Sender::Space,
        space: Some(&fix),
        forwards: None,
    };
    let event = shown(posted(&subject(true), &post));
    assert_eq!(event["kind"], "thread_posted");
    assert_eq!(event["thread"]["sender"], "fix");
    assert_eq!(event["thread"]["text"], "Postgres?");

    let unnamed = space(None);
    let forward = Posted {
        text: "Over to you",
        sender: Sender::Shoal,
        space: None,
        forwards: Some(Some(&unnamed)),
    };
    let event = shown(posted(&subject(true), &forward));
    assert_eq!(event["kind"], "thread_forwarded");
    assert_eq!(event["thread"]["sender"], "Shoal");
    assert_eq!(event["thread"]["to"], "fix");

    let up = Posted {
        text: "Yours",
        sender: Sender::User,
        space: None,
        forwards: Some(None),
    };
    let event = shown(posted(&subject(true), &up));
    assert_eq!(event["thread"]["sender"], "the user");
    assert_eq!(event["thread"]["to"], "the user");
}

fn post_of(text: &str, forwarded_to: Option<Holder>) -> Post {
    Post {
        id: 1,
        number: 1,
        created_at: UnixTime::from_seconds(1),
        amended_at: None,
        side: Some(Side::Opener),
        sender: Sender::User,
        space: None,
        post: NewPost {
            text: text.into(),
            ..NewPost::default()
        },
        files: Vec::new(),
        references: Vec::new(),
        edits: Vec::new(),
        in_chat: false,
        forwarded_to,
        invited: Vec::new(),
        reactions: Vec::new(),
        alert: None,
    }
}

#[test]
fn a_release_records_the_opening_then_each_held_post_that_forwards_nothing() {
    let thread = Thread {
        id: 1,
        number: ItemNumber {
            space: SpaceNumber::new(3),
            item: 1,
        },
        space_id: SpaceId::from("work"),
        space: "work".into(),
        kind: ThreadKind::Review,
        finding: None,
        name: "Which database?".into(),
        opener: Sender::Shoal,
        opener_space: None,
        numbers: Vec::new(),
        holder: Holder::User,
        created_at: UnixTime::from_seconds(1),
        posts: vec![
            post_of("Postgres?", None),
            post_of("Over to you", Some(Holder::User)),
            post_of("Or SQLite?", None),
        ],
        resolution: None,
        settling: None,
        working: false,
        held: true,
        edits: Vec::new(),
        holds: Vec::new(),
    };
    let events: Vec<_> = released(&subject(true), &thread)
        .into_iter()
        .map(|event| {
            let shown = shown(Some(event));
            (shown["kind"].clone(), shown["thread"]["text"].clone())
        })
        .collect();
    assert_eq!(
        events,
        [
            (json!("thread_opened"), json!(null)),
            (json!("thread_posted"), json!("Postgres?")),
            (json!("thread_posted"), json!("Or SQLite?")),
        ]
    );
}
