use std::path::Path;

use super::*;
use shoal_protocol::test_support::workspace;

/// What a request of PR 12 reviews, owned by the workspace `work`, or by
/// none.
fn subject(owned: bool) -> Subject {
    let pull: PullRequest = serde_json::from_value(serde_json::json!({
        "url": "https://forge.example/team/repo/pulls/12", "number": 12,
        "title": "Fix login", "labels": [], "head": "fix-login", "base": "main",
        "head_commit": null, "fork": false, "head_ref": null, "head_repository": null,
        "maintainer_edits": null,
    }))
    .unwrap();
    Subject {
        repository: "repo".into(),
        reviewed: owned.then(|| workspace("work", "repo", "fix-login", Path::new("/work"))),
        pull: Some(pull),
        head: "a1b2c3d".into(),
        base: "f0e1d2c".into(),
    }
}

#[test]
fn a_reviewer_goes_below_the_work_it_reviews() {
    let scoped = Caller::of_space("chat".into());
    assert_eq!(
        reviewer_parent(&subject(true), &scoped),
        SpaceId::from("work")
    );
}

#[test]
fn an_unowned_pr_s_reviewer_stays_in_a_scoped_caller_s_scope() {
    let scoped = Caller::of_space("chat".into());
    assert_eq!(
        reviewer_parent(&subject(false), &scoped),
        SpaceId::from("chat")
    );
    // The user's goes to the top.
    assert_eq!(
        reviewer_parent(&subject(false), Caller::root()),
        SpaceId::root()
    );
}
