use super::*;
use shoal_protocol::progress::{RecordedBlocker, Step};

#[test]
fn release_matches_only_direct_space_and_launch_waits_by_permanent_id() {
    let removed = SpaceId::generate();
    let dependent = SpaceId::generate();
    let blocker = |kind, target: &str| RecordedBlocker {
        kind,
        target: target.to_owned(),
        name: "s1".into(),
        reason: "needs API".into(),
        lookup_failed: None,
    };
    let progress = Progress {
        status: None,
        steps: vec![Step {
            name: "build".into(),
            done: false,
            blockers: vec![blocker(BlockerKind::Launch, removed.as_str())],
        }],
        current: None,
        blockers: vec![
            blocker(BlockerKind::Space, removed.as_str()),
            blocker(BlockerKind::Space, "s1"),
            blocker(BlockerKind::Setup, removed.as_str()),
        ],
        updated_at: crate::time::UnixTime::EPOCH,
    };
    let mut plan = Releases::default();
    plan.collect(
        &dependent,
        "s2 (ui)",
        &progress,
        &HashMap::from([(&removed, "api")]),
    );
    let labels: Vec<_> = plan.0.iter().map(|wait| wait.label.as_str()).collect();
    assert_eq!(
        labels,
        ["s2 (ui) waits for api", "s2 (ui) step 1 waits for api"]
    );
}
