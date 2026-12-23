use crate::launches::repository::*;
use crate::refusal::Reason;

#[tokio::test]
async fn a_start_on_a_branch_of_a_repository_removed_meanwhile_says_so() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("removed");
    let repo = Repository {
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
    };
    let launch = Launch {
        branch: Some("racing".into()),
        ..Default::default()
    };
    let error = repository_target(&launch, Some(repo), &[])
        .await
        .unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::NotFound), "{error:#}");
    assert!(
        format!("{error:#}").contains("repository repo (repo-id) was removed"),
        "{error:#}"
    );
}
