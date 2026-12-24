use shoal_protocol::launches::{ItemChoice, Launch, StartTarget};

use crate::launches::repository::fixtures::{
    configured_start_says_removed, repository, says_removed, start_says_removed,
};
use crate::launches::workspace::pulls::*;

fn pull(fork: bool) -> PullRequest {
    PullRequest {
        number: crate::forge::numbers::PullNumber::new(9),
        title: "Fix".into(),
        url: "https://github.com/team/repo/pull/9".parse().unwrap(),
        labels: Vec::new(),
        head: "fix".into(),
        base: "main".into(),
        head_commit: Some("b".repeat(40).into()),
        fork,
        head_ref: Some("refs/pull/9/head".into()),
        head_repository: None,
        maintainer_edits: None,
    }
}

fn pull_start(repo: &Repository) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        pr: Some(ItemChoice::Named("7".parse().unwrap())),
        ..Launch::default()
    }
}

#[tokio::test]
async fn a_pr_s_base_in_a_repository_removed_meanwhile_says_so() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path().join("removed"));
    for fork in [false, true] {
        let mut creation = Creation::default();
        let settled = pull_creation(&[], &repo, pull(fork), &mut creation).await;
        says_removed(&settled.unwrap_err());
    }
}

#[tokio::test]
async fn a_start_on_a_pr_of_a_repository_removed_meanwhile_says_so() {
    start_says_removed(pull_start).await;
}

#[tokio::test]
async fn a_labelled_start_on_a_pr_of_a_repository_removed_meanwhile_says_so() {
    let labelled = "[modes.worker]\nlabel = \"ready-work\"\n";
    configured_start_says_removed(labelled, pull_start).await;
}
