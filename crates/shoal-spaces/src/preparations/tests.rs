use serde_json::json;
use shoal_protocol::protocol::operations::{Preparation, QueuedLaunch};

use super::record::PreparationRecord;

/// A preparation without steps, which `asked` then gives its own.
pub(crate) fn nothing() -> Preparation {
    Preparation {
        setup: false,
        post_setup: false,
        pr: None,
        agent: None,
        waiting: None,
    }
}

pub(crate) fn launch() -> Option<Box<QueuedLaunch>> {
    Some(Box::new(QueuedLaunch::new("claude".into())))
}

/// A preparation that creates and sets up its worktree, links a PR, runs
/// the post-setup hook and queues its agent.
pub(crate) fn every_step() -> Preparation {
    Preparation {
        setup: true,
        post_setup: true,
        pr: Some("7".parse().unwrap()),
        agent: launch(),
        waiting: None,
    }
}

/// The record of a preparation of `steps` that the worker `worker-1`
/// carries out as the user.
pub(crate) fn record(steps: Preparation) -> PreparationRecord {
    PreparationRecord {
        steps: steps.into(),
        worktree: None,
        env: None,
        scope_space_id: None,
        vouched: None,
        worker: Some("worker-1".to_owned()),
        failure: None,
        cancelled: false,
        resumed: false,
    }
}

/// A record for each shape of a preparation's steps, each with another
/// failure, then one for each shape of what another machine vouched for the
/// space it runs, then one that keeps nothing but its steps, and one of a
/// worktree its space writes without working there.
pub(crate) fn samples() -> Vec<PreparationRecord> {
    let failures = [
        json!({"reason": "worktree_failed", "message": "the branch is checked out"}),
        json!({"reason": "setup_failed", "message": "setup command exited with status 1"}),
        json!({"reason": "setup_not_started", "message": "the workspace is busy"}),
        json!({"reason": "setup_unverified", "exit_code": 1}),
        json!({"reason": "failed", "message": "the operation was cancelled"}),
    ];
    let steps = crate::starts::waiting::records::tests::steps();
    let stopped = (steps.as_array().unwrap().iter().zip(failures)).map(|(steps, failure)| {
        json!({"steps": steps, "env": {"CI": "1"}, "scope_space_id": "work-1",
            "worker": "worker-1", "failure": failure, "cancelled": true, "resumed": true})
    });
    let plain = json!({"setup": true, "post_setup": true});
    let elsewhere = crate::starts::waiting::records::tests::vouched().map(|vouched| {
        json!({"steps": plain, "env": {}, "scope_space_id": "hub-space", "vouched": vouched,
            "worker": "worker-2"})
    });
    let begun = json!({"steps": {"setup": false, "post_setup": false}});
    let reached = json!({"steps": plain, "worktree": "held-worktree", "worker": "worker-3"});
    (stopped.chain(elsewhere).chain([begun, reached]))
        .map(|record| serde_json::from_value(record).unwrap())
        .collect()
}
