use std::collections::BTreeMap;

/// Narrowings as rows keep them.
pub(super) fn narrowings() -> Vec<BTreeMap<String, String>> {
    let narrowings = serde_json::json!([{"push": "propose", "merge": "deny"}]);
    serde_json::from_value(narrowings).unwrap()
}
