use super::Baseline;

/// Baselines' records, which take every part of their shape.
pub(super) fn baselines() -> Vec<Baseline> {
    let baselines = serde_json::json!([{
        "workspace_id": "work",
        "pull": "https://forge.example/team/repo/pulls/12",
        "keys": ["bot 2026-12-16T10:00:00Z"],
    }]);
    serde_json::from_value(baselines).unwrap()
}
