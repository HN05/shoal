use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::json;
use shoal_daemon_base::operations::fake::{self, Fake};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::operations::unmerge::UnmergeStepped;
use shoal_protocol::protocol::operations::{Ended, Outcome};

use super::record::{PlannedUnmerge, UnmergeRecord};
use crate::model::Unmerged;
use crate::stand_in::Fixture;

/// A generous guard against a hang; no test waits this long when it passes.
const HANG: Duration = Duration::from_secs(60);

/// The plan of an unmerge whose merge is the latest commit on `main`, or
/// with `later` commits after it, one that a replay moves.
pub(crate) fn planned(later: bool) -> PlannedUnmerge {
    PlannedUnmerge {
        repository_id: "repo-1".into(),
        default_branch: "main".parse().unwrap(),
        checkout: Some("/repo".into()),
        merge: 3,
        branch: "topic".parse().unwrap(),
        source: "aaaa".into(),
        previous: "bbbb".into(),
        result: "cccc".into(),
        tip: (if later { "dddd" } else { "cccc" }).into(),
        branch_gone: false,
    }
}

/// The record of an unmerge of `planned` that the worker `worker-1`
/// carries out for the user.
pub(crate) fn record(later: bool) -> UnmergeRecord {
    UnmergeRecord {
        worker: Some("worker-1".to_owned()),
        ..super::decide::begun(planned(later), SpaceId::root())
    }
}

/// A record that keeps everything an unmerge records, then one that keeps
/// only its plan and scope.
pub(crate) fn samples() -> Vec<UnmergeRecord> {
    let planned = json!({"repository_id": "repo-1", "default_branch": "main",
        "checkout": "/repo", "merge": 3, "branch": "topic", "source": "aaaa",
        "previous": "bbbb", "result": "cccc", "tip": "dddd", "branch_gone": true});
    let everything = json!({"planned": planned, "target": "eeee", "replayed": 2,
        "scope": "work-1", "worker": "operation-1/2", "cancelled": true, "resumed": true});
    let begun = json!({"planned": {"repository_id": "repo-1", "default_branch": "main",
        "merge": 3, "branch": "topic", "source": "aaaa", "previous": "bbbb",
        "result": "cccc", "tip": "cccc"}, "scope": "root"});
    [everything, begun]
        .map(|record| serde_json::from_value(record).unwrap())
        .into()
}

/// The worker attempt `number` of the operation `operation`, once the
/// operation starts it.
pub(crate) async fn worker(manager: &Fixture, operation: &str, number: u64) -> Fake {
    let entry = manager.spaces.operations.get(operation).unwrap();
    let mut changed = entry.watch();
    let id = format!("{operation}/{number}");
    let started = async {
        loop {
            if let Some(worker) = fake::try_take(&id) {
                return worker;
            }
            changed.changed().await.unwrap();
        }
    };
    (tokio::time::timeout(HANG, started).await).expect("the operation started no such worker")
}

pub(crate) async fn ended(manager: &Fixture, operation: &str) -> Ended {
    let ended = manager.spaces.operations.ended(operation);
    (tokio::time::timeout(HANG, ended).await)
        .expect("the operation went on")
        .expect("the operation is kept")
}

/// Carry out the unmerge of `operation` as its first worker would, and
/// return what it undid, or why it did not.
pub(crate) async fn run(manager: &Fixture, operation: &str) -> Result<Unmerged> {
    let worker = worker(manager, operation, 1).await;
    let daemon = manager.daemon();
    let stepping = || manager.spaces.step_unmerge(&*daemon, &worker.order.id);
    while stepping().await? == UnmergeStepped::GoesOn {}
    worker.exit(0);
    outcome(ended(manager, operation).await)
}

pub(crate) fn outcome(ended: Ended) -> Result<Unmerged> {
    match ended {
        Ended::Succeeded(outcome) => match *outcome {
            Outcome::Unmerged(unmerged) => Ok(unmerged),
            other => Err(anyhow!("the operation ended as another kind's: {other:?}")),
        },
        Ended::Failed(failure) => Err(anyhow!("{}", failure.message().unwrap_or("failed"))),
    }
}
