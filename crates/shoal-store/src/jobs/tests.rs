use serde_json::json;
use shoal_protocol::model::QueuedJob;

use super::StoredJob;

/// Jobs as rows keep them, which take every part of their shape.
pub(crate) fn samples() -> Vec<StoredJob> {
    let samples = json!([
        {
            "job": {"id": 7, "run": 3, "name": "rust", "labels": ["shoal"]},
            "run": {"url": "https://forge.example/team/repo/actions/runs/3", "workflow": "ci.yml",
                "commit": "abc", "trigger": {"pull": {"number": 12}},
                "reference": "refs/pull/12/head"},
            "space_ids": ["work"],
            "default_branch": true,
            "lower_bound": 12_884_901_888u64,
        },
        {
            "job": {"id": 8, "run": 4, "name": "docs", "labels": []},
            "run": {"url": "https://forge.example/team/repo/actions/runs/4", "commit": "def",
                "trigger": {"branch": "main"}},
        },
        {
            "job": {"id": 9, "run": 5, "name": "release", "labels": ["shoal", "large"]},
            "run": {"url": "https://forge.example/team/repo/actions/runs/5", "commit": "fed",
                "trigger": "other"},
        },
    ]);
    serde_json::from_value(samples).unwrap()
}

/// A job of a PR's run on the default branch, linked to one space.
fn job() -> QueuedJob {
    serde_json::from_value(json!({
        "job": {"handle": "attempt-2", "id": 7, "run": 3, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/3", "workflow": "ci.yml",
            "commit": "abc", "trigger": {"pull": {"number": 12}}},
        "space_ids": ["work"],
        "default_branch": true,
    }))
    .unwrap()
}

#[test]
fn a_kept_job_gives_back_the_job_with_its_handle_kept_apart() -> anyhow::Result<()> {
    let stored = StoredJob::of(&job());

    let kept = serde_json::to_value(&stored)?;
    assert_eq!(kept["job"].get("handle"), None, "{kept}");
    assert_eq!(stored.into_job("attempt-2".into()), job());
    Ok(())
}
