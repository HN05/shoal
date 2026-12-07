use super::SharedValue;

/// Shared values of each kind's shape.
pub(in crate::sharing) fn values() -> Vec<SharedValue> {
    let values = serde_json::json!([
        "[pr]\nwatch_merge_runs = true\n",
        {"url": "https://forge.example/team/repo.git", "name": "repo"},
    ]);
    serde_json::from_value(values).unwrap()
}
