use super::StoredReview;

pub(super) fn reviews() -> Vec<StoredReview> {
    let workspace = serde_json::json!({"kind": "workspace"});
    let pr = serde_json::json!({
        "kind": "pr", "url": "https://forge.example/team/repo/pulls/12",
        "head": "topic", "base": "main", "publish": true,
    });
    let reviews = serde_json::json!([
        {
            "id": 1, "workspace_id": "work", "number": 1, "target": workspace, "opener": "reviewer",
            "opener_id": "reviewer", "agent": "claude", "state": "pending", "created_at": 1,
        },
        {
            "id": 2, "workspace_id": "work", "number": 2, "target": workspace, "opener": "reviewer",
            "opener_id": "reviewer", "agent": "claude", "state": "finished",
            "verdict": "comment", "created_at": 1, "head": "a1b2c3d", "base": "f0e1d2c",
            "ended_at": 3, "summary": "Two findings",
        },
        {
            "id": 3, "workspace_id": "work", "number": 3, "target": workspace, "opener": "space",
            "opener_id": "parent", "state": "cancelled", "created_at": 1,
            "cancelled_by": "work", "ended_at": 3,
        },
        {
            "id": 4, "workspace_id": "work", "number": 4, "target": workspace, "opener": "reviewer",
            "opener_id": "waking", "agent": "claude", "state": "pending", "created_at": 1,
            "untold": true,
        },
        {
            "id": 5, "workspace_id": "work", "number": 5, "target": pr, "opener": "reviewer",
            "opener_id": "reviewer", "agent": "claude", "state": "finished",
            "verdict": "approve",
            "published": {"publication": "published", "url": "https://forge.example/team/repo/pulls/12#review-3"},
            "created_at": 1, "head": "a1b2c3d", "base": "f0e1d2c", "ended_at": 3, "vouched": 2,
        },
        {
            "id": 6, "workspace_id": "work", "number": 6, "target": workspace, "opener": "reviewer",
            "opener_id": "series", "agent": "claude", "state": "pending", "created_at": 1,
            "head": "a1b2c3d", "base": "f0e1d2c",
            "part": {
                "series": "c3d4e5f", "base": "b0b1b2b", "lead": 4, "position": 2, "count": 3,
                "subject": "Read the series", "patch_id": "9f8e7d",
            },
        },
        {
            "id": 7, "workspace_id": "work", "number": 7, "target": pr, "opener": "user",
            "opener_id": "00000000-0000-0000-0000-000000000000", "state": "finished",
            "verdict": "request_changes",
            "published": {"publication": "failed", "error": "the forge refused the review"},
            "created_at": 1, "ended_at": 3,
        },
        {
            "id": 8, "workspace_id": "work", "number": 8, "target": pr, "opener": "user",
            "opener_id": "00000000-0000-0000-0000-000000000000", "state": "finished",
            "verdict": "comment",
            "published": {"publication": "sending", "url": "https://forge.example/team/repo/pulls/12"},
            "created_at": 1, "head": "a1b2c3d", "base": "f0e1d2c", "ended_at": 3,
        },
        {
            "id": 9, "workspace_id": "work", "number": 9, "target": workspace, "opener": "forge",
            "opener_id": "00000000-0000-0000-0000-000000000000", "state": "finished",
            "verdict": "approve", "created_at": 1, "head": "a1b2c3d", "base": "f0e1d2c",
            "ended_at": 3,
            "forge": {"login": "ann", "user": true, "key": "ann 2026-12-16T10:00:00Z"},
        },
        {
            "id": 10, "workspace_id": "work", "number": 10, "target": workspace, "opener": "forge",
            "opener_id": "00000000-0000-0000-0000-000000000000", "state": "finished",
            "verdict": "request_changes", "created_at": 1, "head": "a1b2c3d",
            "base": "f0e1d2c", "ended_at": 3, "summary": "Two points.",
            "forge": {"login": "bob", "key": "bob 2026-12-16T11:00:00Z"},
        },
        {
            "id": 11, "workspace_id": "work", "number": 11, "target": workspace,
            "opener": "reviewer", "opener_id": "stalled", "agent": "claude",
            "state": "pending", "created_at": 1, "stalled_turn": 4,
        },
    ]);
    serde_json::from_value(reviews).unwrap()
}
