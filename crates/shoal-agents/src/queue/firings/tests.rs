use super::*;

#[test]
fn a_firing_s_launch_is_kept_until_its_time_has_passed() {
    let queued_at = UnixTime::from_seconds(1_000);
    let launch = StoredFiring {
        firing: "nightly-firing".into(),
        space: "work".into(),
        queued_at,
    };
    assert!(launch.kept(queued_at + RETENTION - Duration::from_secs(1)));
    assert!(!launch.kept(queued_at + RETENTION));
}
