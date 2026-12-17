use shoal_protocol::protocol::operations::Failure;
use shoal_selectors::Selector;

use super::*;
use crate::pull_opening::tests::opened;

fn succeeded(outcome: OpenOutcome) -> Ended {
    Ended::Succeeded(Box::new(Outcome::Opened(outcome)))
}

#[test]
fn a_resumed_opening_tells_its_caller_what_it_opened_or_why_it_failed() {
    let number = Some(Selector::from(shoal_ids::space_ids::SpaceNumber::from(12)));
    let opened = resumed_end(number, &succeeded(opened()));
    assert!(opened.contains("workspace s12"), "{opened}");
    assert!(
        opened.contains("opened https://forge.example/team/repo/pulls/9"),
        "{opened}"
    );
    let failure = Failure::PushFailed {
        message: "git push failed".to_owned(),
    };
    let failed = resumed_end(None, &Ended::Failed(failure));
    assert!(failed.contains("failed: git push failed"), "{failed}");
}

#[test]
fn a_resumed_opening_s_alert_carries_the_warnings_of_its_pr() {
    let OpenOutcome::Opened(mut opened) = opened() else {
        panic!("the sample opens a PR");
    };
    opened.warnings = vec!["label type/bug not added: 404".to_owned()];
    let told = resumed_end(None, &succeeded(OpenOutcome::Opened(opened)));
    assert!(
        told.contains("Warning: label type/bug not added: 404"),
        "{told}"
    );
}
