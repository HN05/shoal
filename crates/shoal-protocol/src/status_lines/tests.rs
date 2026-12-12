use super::*;
use crate::forge::activity::status::CheckResult;
use crate::forge::ci::approval::WaitingRun;
use crate::forge::items::reference::ItemRef;

fn pr() -> ItemRef {
    "https://github.com/owner/repo/pull/7".parse().unwrap()
}

fn status(checks: &[(&str, CheckState)]) -> PrStatus {
    PrStatus {
        checks: (checks.iter())
            .map(|(name, result)| CheckResult {
                name: (*name).into(),
                result: *result,
            })
            .collect(),
        ..PrStatus::new(pr(), Some(ItemState::Open))
    }
}

#[test]
fn failed_and_cancelled_checks_outweigh_pending_ones() {
    let checks = Checks::of(&status(&[
        ("test", CheckState::Failure),
        ("lint", CheckState::InProgress),
        ("docs", CheckState::Cancelled),
        ("build", CheckState::Success),
    ]));
    let names = vec!["test".to_owned(), "docs".to_owned()];
    assert_eq!(checks, Some(Checks::Failed { names }));
}

#[test]
fn a_check_that_asks_for_action_fails_and_a_stale_one_waits() {
    let action = Checks::of(&status(&[("deploy", CheckState::ActionRequired)]));
    let names = vec!["deploy".to_owned()];
    assert_eq!(action, Some(Checks::Failed { names }));
    let stale = Checks::of(&status(&[("build", CheckState::Stale)]));
    assert_eq!(stale, Some(Checks::Pending));
}

#[test]
fn a_run_awaiting_approval_keeps_passed_checks_pending() {
    let mut waiting = status(&[("build", CheckState::Success)]);
    waiting.waiting_runs.push(WaitingRun {
        url: "https://github.com/owner/repo/actions/runs/9"
            .parse()
            .unwrap(),
        workflow: None,
    });
    assert_eq!(Checks::of(&waiting), Some(Checks::Pending));
}

#[test]
fn a_pr_without_checks_has_no_check_state() {
    assert_eq!(Checks::of(&status(&[])), None);
}

#[test]
fn pr_state_joins_lookup_errors() {
    let mut read = status(&[("build", CheckState::Success)]);
    read.merge_conflicts = Some(true);
    read.errors = vec!["checks: timed out".into(), "review: refused".into()];
    let state = PrState::of(&read, true);
    assert!(state.conflicts && state.draft, "{state:?}");
    assert_eq!(
        state.error.as_deref(),
        Some("checks: timed out; review: refused")
    );
}
