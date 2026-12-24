use serde_json::json;
use shoal_protocol::forge::items::item::Opened;

use super::*;

fn revert_pr() -> Opened {
    serde_json::from_value(json!({
        "kind": "pr",
        "number": 12,
        "url": "https://example.com/o/r/pulls/12",
        "title": "Revert \"Add caching\"",
        "state": "open",
        "labels": [],
        "created": true,
        "linked": true,
        "warnings": ["the PR's reviewers were not requested"],
    }))
    .unwrap()
}

#[test]
fn a_reverts_warning_joins_its_prs() {
    let outcome = RevertOutcome {
        outcome: Some(OpenOutcome::Opened(Box::new(revert_pr()))),
        workspace: None,
        warning: Some("the revert's workspace kept its changes".to_owned()),
    };

    let reverted = reverted(outcome).unwrap();

    assert_eq!(
        reverted.opened.warnings,
        [
            "the PR's reviewers were not requested",
            "the revert's workspace kept its changes"
        ]
    );
}

#[test]
fn a_revert_that_ended_without_its_pr_fails() {
    let outcome = RevertOutcome {
        outcome: None,
        workspace: None,
        warning: None,
    };

    let error = reverted(outcome).err().unwrap();

    assert!(error.to_string().contains("without its PR"), "{error}");
}
