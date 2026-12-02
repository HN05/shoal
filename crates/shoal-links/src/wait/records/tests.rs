use serde_json::{Map, Value, json};
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::ci::check_state::CheckState;
use shoal_forge_types::updates::Update;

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
        "reported": {
            "checks": {"at": 5, "error": "the forge timed out"},
            "reviews": {"at": 4},
        },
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
        bare("run"),
        bare("branch"),
        json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}}),
    ]
}

pub(super) fn snapshots() -> Vec<Snapshot> {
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
pub(super) fn watch_records() -> Vec<WatchRecord> {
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

/// Updates as watches keep them, which take every part of their shape.
pub(super) fn pending_updates() -> Vec<Vec<Update>> {
    vec![serde_json::from_value(Value::Array(update_values())).unwrap()]
}
