use std::path::Path;

use super::*;
use shoal_protocol::test_support::workspace;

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
        checkout: "/repo".into(),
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
    assert_eq!(
        reviewer_parent(&subject(false), Caller::root()),
        SpaceId::root()
    );
}

#[tokio::test]
async fn a_second_request_names_the_request_it_waited_for() {
    let fixture = crate::stand_in::Fixture::new(tempfile::tempdir().unwrap(), "").await;
    let wanted = Wanted::exclusive(ClaimKind::ReviewRequest, [&fixture.workspace.id]);
    let _first = fixture.reviews.claims.take(wanted).await.unwrap();
    let request = ReviewRequest {
        target: RequestTarget::Space {
            space: fixture.selector(),
        },
        agent: Some("claude".into()),
        model: Default::default(),
        agent_settings: Default::default(),
        fresh: false,
        publish: false,
    };
    let second = fixture
        .reviews
        .request(&*fixture.daemon, Caller::root(), request);
    tokio::pin!(second);
    tokio::select! {
        _ = &mut second => panic!("the first request holds the claim"),
        _ = crate::test_support::stalls::guard("the second request at the claim", fixture.reviews.claims.refused.notified()) => {}
    }
    tokio::time::pause();
    tokio::time::advance(REVIEW_WAIT).await;
    let error = second.await.err().expect("a bounded wait").to_string();
    assert!(error.contains("another review request"), "{error}");
}
