use serde_json::{Map, Value, json};
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::ci::check_state::CheckState;
use shoal_forge_types::updates::SnapshotState;
use shoal_ids::space_ids::SpaceId;

use super::{StoredCursor, StoredObserved, StoredPending};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// A PR's snapshot that holds every part a snapshot takes, with a check in
/// each state.
fn full_snapshot() -> Value {
    let checks: Map<String, Value> = (CheckState::ALL.iter())
        .map(|state| {
            let name = state.to_string();
            let check = json!({"name": name, "state": state, "revision": COMMIT});
            (name, check)
        })
        .collect();
    json!({
        "kind": "pr",
        "comments": {
            "discussion/1": {"fingerprint": "Please rebase", "author": "reviewer"},
            "discussion/2": {"fingerprint": "Done"},
        },
        "checks": checks,
        "head": COMMIT, "base": COMMIT, "merge_commit": COMMIT,
        "conflict": true, "conflict_at": {"head": COMMIT, "base": COMMIT},
        "reported_conflict": {"head": COMMIT, "base": ""},
        "conflict_message": "The branch conflicts with main",
        "details": {
            "title": "Fix login", "body": "Closes #12", "labels": ["bug"],
            "assignees": ["agent"], "milestone": "v1", "draft": false, "base": "main",
        },
        "failed_jobs": [{"name": "rust", "step": "cargo test"}, {"name": "docs"}],
        "finish": "attempt-2",
        "errors": {"checks": "the forge timed out"},
        "reported": {"checks": 5},
    })
}

/// A failed run whose jobs end each way a job log tells.
fn failed_run() -> Value {
    json!({
        "kind": "run", "comments": {}, "checks": {}, "conflict": null, "errors": {},
        "failed_jobs": [
            {"name": "rust", "ending": "cut_off",
                "failed_tests": {"names": ["app tests::login"], "unlisted": 2}},
            {"name": "lint", "ending": "cancelled", "failed_tests": {"names": ["tests::lint"]}},
            {"name": "docs", "ending": "reported"},
        ],
    })
}

/// Snapshots as rows keep them, which take every part of their shape.
fn snapshot_values() -> Vec<Value> {
    let bare = |kind: &str| json!({"kind": kind, "comments": {}, "checks": {}, "conflict": null, "errors": {}});
    let issue = json!({
        "kind": "issue", "comments": {}, "checks": {}, "conflict": null, "errors": {},
        "details": {"title": "Flaky test", "body": "", "labels": [], "assignees": []},
    });
    let blocked = json!({
        "kind": "issue", "comments": {}, "checks": {}, "conflict": null, "errors": {},
        "details": {"title": "Flaky test", "body": "", "labels": [], "assignees": [],
            "blocked_by": ["https://forge.example/team/repo/issues/3"]},
    });
    vec![
        full_snapshot(),
        issue,
        blocked,
        failed_run(),
        bare("branch"),
        json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}}),
    ]
}

fn snapshots() -> Vec<Snapshot> {
    (snapshot_values().into_iter())
        .map(|snapshot| serde_json::from_value(snapshot).unwrap())
        .collect()
}

/// Updates of every kind and a finished check in each state, one of them
/// with every part an update takes.
fn update_values() -> Vec<Value> {
    let url = "https://forge.example/team/repo/pulls/12";
    let kinds = [
        "comment",
        "merge_conflict",
        "closed",
        "merged",
        "reopened",
        "edited",
        "lookup_failed",
        "base_merged",
        "assigned",
    ];
    let full = json!({
        "url": url, "kind": "ci_completed", "message": "CI failed", "delivery": "delivery-1",
        "check": {"name": "rust", "result": "failure"}, "workspace": "child",
    });
    let kinds =
        (kinds.iter()).map(|kind| json!({"url": url, "kind": kind, "message": "The PR changed"}));
    let checks = (CheckState::ALL.iter()).map(|state| {
        json!({"url": url, "kind": "ci_completed", "message": "CI finished",
            "check": {"name": state.to_string(), "result": state}})
    });
    std::iter::once(full).chain(kinds).chain(checks).collect()
}

/// Watch records as cursors keep them, which take every part of their
/// shape.
fn watch_records() -> Vec<WatchRecord> {
    let mut full = full_snapshot();
    let watched = json!({
        "authored": ["discussion/2"], "own_change_at": 3,
        "held": {"head": COMMIT, "updates": update_values()},
    });
    full.as_object_mut()
        .unwrap()
        .extend(watched.as_object().unwrap().clone());
    let records = std::iter::once(full).chain(snapshot_values().into_iter().skip(1));
    records
        .map(|record| serde_json::from_value(record).unwrap())
        .collect()
}

/// The space whose records the samples are.
fn work() -> SpaceId {
    SpaceId::from("work")
}

/// The URL of the item of the `at`th sample.
fn pull(at: usize) -> String {
    format!("https://forge.example/team/repo/pulls/{at}")
}

/// The state of the item of the `at`th sample of a cursor or observation:
/// those of the first three samples, none for the next three, and each other
/// state for a bare record after them.
fn state(at: usize) -> Option<SnapshotState> {
    let states = [
        SnapshotState::Open,
        SnapshotState::Closed,
        SnapshotState::Failed,
    ];
    let bare = [
        SnapshotState::Merged,
        SnapshotState::Waiting,
        SnapshotState::Running,
        SnapshotState::Finished,
        SnapshotState::Cancelled,
    ];
    (states.get(at).copied()).or_else(|| bare.get(at.checked_sub(6)?).copied())
}

/// A bare record in each state [`state`] gives the samples after the first
/// six.
fn bare<T: serde::de::DeserializeOwned>() -> impl Iterator<Item = T> {
    let bare = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}});
    std::iter::repeat_with(move || serde_json::from_value(bare.clone()).unwrap()).take(5)
}

/// A Forgejo PR's snapshot that migration 7 rewrote, which reads its line
/// comments first as seen, the sample after the bare ones.
fn forgejo_review<T: serde::de::DeserializeOwned>() -> T {
    let fingerprint = json!({"body": "Fix it", "dismissed": false, "stale": false,
        "state": "REQUEST_CHANGES"});
    let snapshot = json!({
        "kind": "pr", "checks": {}, "conflict": null, "errors": {},
        "comments": {"reviews:3": {"fingerprint": fingerprint.to_string(), "author": "ann"}},
        "unread_sources": ["inline"],
    });
    serde_json::from_value(snapshot).unwrap()
}

/// Cursors' records, which take every part of their shape.
pub(super) fn cursors() -> Vec<StoredCursor> {
    let records = watch_records().into_iter().chain(bare());
    (records.chain([forgejo_review()]).enumerate())
        .map(|(at, record)| StoredCursor {
            space_id: work(),
            url: pull(at),
            state: state(at),
            record,
        })
        .collect()
}

/// The background poll's observations, which take every part of their
/// shape.
pub(super) fn observed() -> Vec<StoredObserved> {
    let snapshots = snapshots().into_iter().chain(bare());
    (snapshots.chain([forgejo_review()]).enumerate())
        .map(|(at, snapshot)| StoredObserved {
            space_id: work(),
            url: pull(at),
            state: state(at),
            snapshot,
        })
        .collect()
}

/// Updates as watches keep them, which take every part of their shape.
pub(super) fn pending() -> Vec<StoredPending> {
    vec![StoredPending {
        space_id: work(),
        url: pull(0),
        updates: serde_json::from_value(Value::Array(update_values())).unwrap(),
    }]
}
