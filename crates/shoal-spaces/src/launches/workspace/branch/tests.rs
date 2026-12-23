use crate::forge::items::link::LinkKind;
use crate::launches::workspace::branch::*;
use crate::model::Repository;
use crate::refusal::Reason;

fn repository(path: std::path::PathBuf) -> Repository {
    Repository {
        id: "repo-id".into(),
        number: 1.into(),
        workspaces_dir: path.join("workspaces"),
        path,
        source: "https://example.com/team/repo".into(),
        last_used: 0,
        name: Some("repo".into()),
        contribution: false,
        shared_url: None,
        origin: None,
    }
}

fn says_removed(error: &anyhow::Error) {
    assert_eq!(Reason::of(error), Some(Reason::NotFound), "{error:#}");
    assert!(
        format!("{error:#}").contains("repository repo (repo-id) was removed"),
        "{error:#}"
    );
}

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
