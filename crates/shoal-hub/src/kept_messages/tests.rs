use super::Kept;

/// Kept messages as their rows hold them, which take every part of their
/// shape.
pub(super) fn kept() -> Vec<Kept> {
    let kept = serde_json::json!([
        {"release": "0.22.1", "message": {"tell": {"told": {}}}},
        {"message": {"name": "repo", "lifetime": "lasting", "seq": 1}},
    ]);
    serde_json::from_value(kept).unwrap()
}
