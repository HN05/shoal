use serde_json::json;
use shoal_protocol::links::pull_merge::{PullMerge, QueueChange};

use super::outcome;
use crate::forge::items::action::Action;

fn merged(state: &str, queue: Option<QueueChange>) -> PullMerge {
    let item = json!({"kind": "pr", "number": 12, "url": "https://forge.example/o/r/pulls/12",
        "title": "Fix", "state": state, "labels": []});
    PullMerge {
        item: serde_json::from_value(item).unwrap(),
        queue,
    }
}

fn merge() -> Action {
    Action::Merge {
        method: None,
        message: None,
        delete_branch: false,
        head: None,
    }
}

fn auto() -> Action {
    Action::AutoMerge {
        method: None,
        message: None,
        delete_branch: false,
        head: None,
    }
}

#[test]
fn the_outcome_names_what_the_queue_or_the_forge_did() {
    let cases = [
        (
            merge(),
            merged("open", Some(QueueChange::Queued)),
            "PR queued",
        ),
        (
            auto(),
            merged("open", Some(QueueChange::Queued)),
            "PR queued",
        ),
        (
            Action::CancelAutoMerge,
            merged("open", Some(QueueChange::Unqueued)),
            "PR left the queue",
        ),
        (
            Action::CancelAutoMerge,
            merged("open", None),
            "Auto-merge canceled",
        ),
        (auto(), merged("open", None), "Auto-merge enabled"),
        (auto(), merged("merged", None), "PR merged"),
        (merge(), merged("merged", None), "PR merged"),
    ];
    for (action, merged, expected) in cases {
        assert_eq!(outcome(&action, &merged), expected, "{action:?}");
    }
}
