use shoal_core::test_support::{git, repository};
use shoal_forge_types::ForgeRepo;

use super::{PullHead, pull_head};

#[tokio::test]
async fn a_branch_pushed_to_a_fork_on_the_same_forge_names_the_fork_as_its_head() {
    let root = tempfile::tempdir().unwrap();
    let path = repository(root.path(), "repo");
    let forge = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    let topic = "topic".into();
    let head = || async {
        pull_head(&path, &topic, &forge)
            .await
            .map(|head| head.repository)
    };
    let origin = "git@github.com:team/repo.git";
    git(&path, &["remote", "add", "origin", origin]);
    assert_eq!(head().await.unwrap(), None);
    let fork = "git@github.com:someone/repo.git";
    git(&path, &["remote", "add", "fork", fork]);
    git(&path, &["config", "remote.pushDefault", "fork"]);
    assert_eq!(head().await.unwrap().as_deref(), Some("someone/repo"));
    let elsewhere = "/elsewhere/repo.git";
    git(&path, &["remote", "set-url", "--push", "fork", elsewhere]);
    // A push URL elsewhere does not change which repository the remote is.
    assert_eq!(head().await.unwrap().as_deref(), Some("someone/repo"));
    let other_forge = "https://gitlab.com/someone/repo";
    git(&path, &["remote", "set-url", "fork", other_forge]);
    assert!(head().await.is_err());
}

#[tokio::test]
async fn a_branch_whose_remote_maps_it_to_another_name_has_that_name_as_its_head() {
    let root = tempfile::tempdir().unwrap();
    let path = repository(root.path(), "repo");
    let forge = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    let fork = "https://github.com/someone/repo.git";
    git(&path, &["remote", "add", "pr-7", fork]);
    git(&path, &["config", "branch.pr-7.pushRemote", "pr-7"]);
    let mapping = "refs/heads/pr-7:refs/heads/main";
    git(&path, &["config", "remote.pr-7.push", mapping]);
    let head = pull_head(&path, &"pr-7".into(), &forge).await.unwrap();
    let expected = PullHead {
        branch: "main".into(),
        repository: Some("someone/repo".into()),
    };
    assert_eq!(head, expected);
}
