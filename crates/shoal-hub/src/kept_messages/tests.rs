#[test]
fn only_this_release_reads_what_it_kept() {
    let message = serde_json::json!({"name": "repo"});
    let read = |release| super::take::<serde_json::Value>(&super::kept_by(release, &message));
    assert_eq!(read(Some(super::RELEASE)).unwrap(), message);
    assert!(read(Some("0.0.1")).is_err());
    assert!(read(None).is_err());
}
