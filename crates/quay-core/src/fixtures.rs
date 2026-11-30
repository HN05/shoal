//! Records and models the core's tests build on.
use std::path::Path;

use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    alerts::Alert,
    approvals::ApprovalRequest,
    space_names::SpaceName,
    subscriptions::records::{Record, SpaceRecord},
    test_support,
    threads::Thread,
    time::UnixTime,
};

pub(crate) const REPOSITORY: &str = "r1";

pub(crate) fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// The ready workspace `id`, numbered `number`, of [`REPOSITORY`] on the
/// branch `branch`, started at `started`.
pub(crate) fn workspace(id: &str, number: u32, branch: &str, started: i64) -> SpaceRecord {
    let workspace = test_support::workspace(id, REPOSITORY, branch, Path::new("/work"));
    let mut space = test_support::space(&workspace);
    space.number = SpaceNumber::new(number);
    space.started_at = at(started);
    SpaceRecord { space, agent: None }
}

pub(crate) fn named(mut record: SpaceRecord, name: &str) -> SpaceRecord {
    record.space.name = SpaceName::parse(name).unwrap();
    record
}

/// A post of `sender` (`user`, `space` or `shoal`) for [`thread`].
pub(crate) fn post(id: i64, sender: &str, text: &str, created: i64) -> Value {
    json!({"id": id, "created_at": created, "sender": sender, "text": text})
}

/// The question `space_number.item` of the space `space_id`, held by the
/// user or else by the space.
pub(crate) fn thread(
    space_id: &str,
    space_number: u32,
    item: u32,
    held_by_user: bool,
    posts: Vec<Value>,
) -> Thread {
    let holder = match held_by_user {
        true => json!({"kind": "user"}),
        false => json!({"kind": "space", "id": space_id}),
    };
    serde_json::from_value(json!({
        "id": item, "space_number": space_number, "item": item, "space_id": space_id,
        "space": "cache", "kind": "question", "name": "Which layout?", "opener": "space",
        "holder": holder, "created_at": 0, "posts": posts,
    }))
    .unwrap()
}

/// The pending request `space_number.item` of `space_id` for a port, which
/// the user decides.
pub(crate) fn approval(space_id: &str, space_number: u32, item: u32) -> ApprovalRequest {
    serde_json::from_value(json!({
        "number": format!("{space_number}.{item}"), "space_number": space_number, "item": item,
        "space_id": space_id, "space": "cache", "target": "port/web", "name": "port/web",
        "specification": {"env": "PORT", "on_conflict": "auto", "preferred": 8080, "range": [8000, 9000]},
        "lifetime": "lease", "reason": "Serve the preview", "status": "pending",
        "created_at": 0, "decided_at": null, "active": true,
    }))
    .unwrap()
}

/// The unread message `text` the user sent to `to`'s agent.
pub(crate) fn message(seq: i64, to: &SpaceRecord, text: &str, created: i64) -> Alert {
    serde_json::from_value(json!({
        "id": seq, "seq": seq, "created_at": created, "kind": "message", "sender": "user",
        "recipient": {"number": to.space.number, "id": to.space.id, "name": to.space.name},
        "message": text, "read": false,
    }))
    .unwrap()
}

pub(crate) fn space(record: SpaceRecord) -> Record {
    Record::Space(Box::new(record))
}
