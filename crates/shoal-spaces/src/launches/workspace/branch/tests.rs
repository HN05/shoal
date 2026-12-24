use crate::forge::items::link::LinkKind;
use crate::launches::repository::fixtures::{repository, says_removed};
use crate::launches::workspace::branch::*;

#[tokio::test]
async fn reading_the_branches_of_a_repository_removed_meanwhile_says_so() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path().join("removed"));
    says_removed(&branches(&repo, "racing").await.unwrap_err());
}

#[tokio::test]
async fn an_issue_s_branch_in_a_repository_removed_meanwhile_says_so() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path().join("removed"));
    let url = ItemRef::parse_kind(LinkKind::Issue, "https://example.com/team/repo/issues/34");
    let issue = (&url.unwrap(), "Racing");
    let settled = issue_settled(&[], &repo, Default::default(), Some(issue)).await;
    let Err(error) = settled else {
        panic!("settled an issue's branch in a removed repository");
    };
    says_removed(&error);
}

#[tokio::test]
async fn a_failed_read_of_a_repository_s_branches_names_it_by_its_id() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path().to_owned());
    let error = branches(&repo, "racing").await.unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("repository repo (repo-id)"), "{error}");
}
