use super::*;
use shoal_forge_types::backends::{ForgeKind, forgejo::Forgejo, github::GitHub};

#[test]
fn statuses_report_failed_running_and_waiting_checks() {
    let states = |checks: Vec<CiCheck>| checks.into_iter().map(|c| c.1).collect::<Vec<_>>();
    let forgejo = json!({"total_count": 3, "statuses": [
        {"context": "ci / rust", "status": "error", "target_url": "/t/r/actions/runs/1/jobs/0"},
        {"context": "ci / docs", "status": "pending"},
        {"context": "ci / lint", "status": "pending", "description": "Blocked by required conditions"}
    ]});
    let listed = commit_statuses(&forgejo, &Forgejo).unwrap();
    assert_eq!(listed[0].2, "/t/r/actions/runs/1/jobs/0");
    assert_eq!(
        states(listed),
        [JobState::Failed, JobState::Running, JobState::Waiting]
    );
    let cancelled = json!({"total_count": 1, "statuses": [
        {"context": "ci / rust", "status": "failure", "description": "Has been cancelled"}
    ]});
    assert_eq!(
        states(commit_statuses(&cancelled, &Forgejo).unwrap()),
        [JobState::Cancelled]
    );
    let none = json!({"total_count": 0, "statuses": null});
    assert!(commit_statuses(&none, &Forgejo).unwrap().is_empty());
    // Only Forgejo Actions tells a waiting job by its description.
    let github = json!({"total_count": 2, "statuses": [
        {"context": "deploy", "state": "failure", "target_url": "https://ci.example/1"},
        {"context": "docs", "state": "pending", "description": "Waiting to run"}
    ]});
    assert_eq!(
        states(commit_statuses(&github, &GitHub).unwrap()),
        [JobState::Failed, JobState::Running]
    );
    assert!(commit_statuses(&github, &Forgejo).is_err());
}

#[test]
fn forgejo_keeps_inline_comments_and_their_reactions_with_issue_comments() {
    let github = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    let endpoint = |repo, subject, forge: &GitHub| {
        forge
            .reactions_endpoint(repo, ItemKind::Pr, 4, subject)
            .unwrap()
    };
    assert_eq!(
        endpoint(&github, Subject::Item, &GitHub),
        "repos/team/repo/issues/4/reactions"
    );
    assert_eq!(
        endpoint(&github, Subject::Comment(CommentId::new(9)), &GitHub),
        "repos/team/repo/issues/comments/9/reactions"
    );
    assert_eq!(
        endpoint(&github, Subject::ReviewComment(CommentId::new(9)), &GitHub),
        "repos/team/repo/pulls/comments/9/reactions"
    );
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    assert!(
        Forgejo
            .reactions_endpoint(
                &forgejo,
                ItemKind::Pr,
                4,
                Subject::ReviewComment(CommentId::new(9))
            )
            .unwrap()
            .ends_with("issues/comments/9/reactions")
    );
    let review_comment = Subject::ReviewComment(CommentId::new(9));
    let edit = |subject| GitHub.edit_comment(&github, ItemKind::Pr, 4, subject, "Why?");
    assert_eq!(
        edit(review_comment).unwrap(),
        Request::new(
            HttpMethod::Patch,
            "repos/team/repo/pulls/comments/9".into(),
            Some(json!({"body": "Why?"})),
        )
    );
    assert_eq!(
        Forgejo
            .edit_comment(&github, ItemKind::Pr, 4, review_comment, "Why?")
            .unwrap()
            .endpoint,
        "repos/team/repo/issues/comments/9"
    );
    assert!(edit(Subject::Item).is_err());
    let reaction = json!({"id": 2, "content": "eyes", "user": {"login": "ann"}});
    let listed = GitHub.listed_reaction(&reaction).unwrap();
    assert_eq!(
        (listed.content.as_str(), listed.login.as_str()),
        ("eyes", "ann")
    );
    assert!(GitHub.listed_reaction(&json!({"user": null})).is_err());
}

#[test]
fn a_pr_read_names_the_users_and_teams_it_requests_a_review_from() {
    let mut repo = ForgeRepo::host("git.example", "https", ForgeKind::Forgejo);
    repo.path = "team/repo".into();
    let pull = json!({"number": 7, "title": "Fix", "state": "open",
            "head": {"ref": "topic", "sha": "abc"}, "base": {"ref": "main"}, "draft": false,
            "requested_reviewers": [{"login": "kim"}],
            "requested_reviewers_teams": [{"name": "core"}]});
    let current = Forgejo.current(&repo, ItemKind::Pr, 7, &pull).unwrap();
    assert_eq!(current.reviewers, ["kim", "team/core"]);
}
