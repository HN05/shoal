use super::*;

/// A started launch stays kept for [`KEPT`] after it started, and no
/// longer.
#[test]
fn a_started_launch_is_kept_until_its_time_has_passed() {
    let started_at = UnixTime::from_seconds(1_000);
    let start = StoredStart {
        entry_id: "entry".into(),
        workspace: "work".into(),
        started_at,
        firing: None,
    };
    assert!(start.kept(started_at + KEPT - std::time::Duration::from_secs(1)));
    assert!(!start.kept(started_at + KEPT));
}
