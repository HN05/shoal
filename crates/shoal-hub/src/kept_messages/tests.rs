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

#[test]
fn only_this_release_reads_what_it_kept() {
    let message = serde_json::json!({"name": "repo"});
    let read = |release| super::read::<serde_json::Value>(super::of_release(release, &message));
    assert_eq!(read(Some(super::RELEASE)).unwrap(), message);
    assert!(read(Some("0.0.1")).is_err());
    assert!(read(None).is_err());
}
