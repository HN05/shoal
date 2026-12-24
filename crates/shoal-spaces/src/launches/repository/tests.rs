use crate::forge::items::link::LinkKind;
use crate::forge::items::reference::ItemRef;
use crate::launches::repository::fixtures::{repository, says_removed};
use crate::launches::repository::*;

#[tokio::test]
async fn a_start_on_a_branch_of_a_repository_removed_meanwhile_says_so() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path().join("removed"));
    let launch = Launch {
        branch: Some("racing".into()),
        ..Default::default()
    };
    let target = repository_target(&launch, Some(repo), &[]).await;
    says_removed(&target.unwrap_err());
}

#[tokio::test]
async fn checking_a_link_against_a_repository_removed_meanwhile_says_so() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path().join("removed"));
    let run = ItemRef::parse_kind(LinkKind::Ci, "https://github.com/team/repo/actions/runs/7");
    let checked = ensure_link_in(&repo, Some(run.unwrap().repository())).await;
    says_removed(&checked.unwrap_err());
}
