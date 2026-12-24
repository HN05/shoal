use serde_json::{Map, Value, json};
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::ci::check_state::CheckState;
use shoal_forge_types::updates::SnapshotState;
use shoal_ids::space_ids::SpaceId;

use super::{StoredCursor, StoredObserved, StoredPending};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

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

fn work() -> SpaceId {
    SpaceId::from("work")
}

fn pull(at: usize) -> String {
    format!("https://forge.example/team/repo/pulls/{at}")
}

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

const REVIEW_DESCRIPTION: &str = "1/1 commit reviewed, 1 finding open: s3/t9";

fn described_update() -> Value {
    json!({"url": pull(12), "kind": "ci_completed", "message": "shoal/review: failure",
        "check": {"name": "shoal/review", "result": "failure", "description": REVIEW_DESCRIPTION}})
}

/// A snapshot whose check carries its forge's description, the sample after
/// the Forgejo review's; a watch record also holds an update of that check.
fn described<T: serde::de::DeserializeOwned>(held: bool) -> T {
    let check = json!({"name": "shoal/review", "state": "failure", "revision": COMMIT,
        "description": REVIEW_DESCRIPTION});
    let mut snapshot = json!({
        "kind": "pr", "comments": {}, "conflict": null, "errors": {},
        "checks": {"shoal/review": check},
    });
    if held {
        snapshot["held"] = json!({"head": COMMIT, "updates": [described_update()]});
    }
    serde_json::from_value(snapshot).unwrap()
}

/// A snapshot with a comment that the merge queue wrote, which carries the
/// notice the PR's space hears, the sample after the described one.
fn noticed<T: serde::de::DeserializeOwned>() -> T {
    let comment = json!({"fingerprint": "Removed", "author": "kim",
        "notice": "The merge queue removed the `merge` label"});
    let snapshot = json!({
        "kind": "pr", "checks": {}, "conflict": null, "errors": {},
        "comments": {"discussion:3": comment},
    });
    serde_json::from_value(snapshot).unwrap()
}

pub(super) fn cursors() -> Vec<StoredCursor> {
    let later = [forgejo_review(), described(true), noticed()];
    let records = watch_records().into_iter().chain(bare()).chain(later);
    (records.enumerate())
        .map(|(at, record)| StoredCursor {
            space_id: work(),
            url: pull(at),
            state: state(at),
            record,
        })
        .collect()
}

pub(super) fn observed() -> Vec<StoredObserved> {
    let later = [forgejo_review(), described(false), noticed()];
    let snapshots = snapshots().into_iter().chain(bare()).chain(later);
    (snapshots.enumerate())
        .map(|(at, snapshot)| StoredObserved {
            space_id: work(),
            url: pull(at),
            state: state(at),
            snapshot,
        })
        .collect()
}

pub(super) fn pending() -> Vec<StoredPending> {
    let pending = |at: usize, updates: Vec<Value>| StoredPending {
        space_id: work(),
        url: pull(at),
        updates: serde_json::from_value(Value::Array(updates)).unwrap(),
    };
    vec![
        pending(0, update_values()),
        pending(1, vec![described_update()]),
    ]
}
