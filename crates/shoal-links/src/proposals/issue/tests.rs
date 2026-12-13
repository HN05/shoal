use super::*;
use shoal_forge_types::items::dependency::{BlockerChange, IssueBlocker};

#[test]
fn a_failed_lookup_warns_the_approver_and_the_proposer() {
    let mut warnings = Vec::new();
    let lines = blocker_report(Err(anyhow::anyhow!("unknown issue")), &mut warnings);
    assert_eq!(lines, warnings);
    assert!(lines[0].contains("unknown issue"), "{lines:?}");
}

#[test]
fn a_later_failure_keeps_the_earlier_blocker_outcomes() {
    let changed = ChangedBlockers {
        blockers: vec![IssueBlocker {
            blocker: "https://forge.example/team/repo/issues/10".parse().unwrap(),
            change: BlockerChange::Dependency,
        }],
        failure: Some(anyhow::anyhow!("cannot add #11")),
    };
    let mut warnings = Vec::new();
    let lines = blocker_report(Ok(changed), &mut warnings);
    assert!(lines[0].contains("/issues/10: recorded"), "{lines:?}");
    assert!(lines[1].contains("cannot add #11"), "{lines:?}");
    assert_eq!(warnings, lines[1..]);
}
