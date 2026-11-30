use crate::forge::numbers::PullNumber;
use crate::stand_in::Fixture;
use shoal_core::test_support::{commit, git, repository};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

use crate::{
    model::{Head, Workspace},
    protocol::{CommitStart, PullHead},
    state::WorkspaceState,
};

/// A workspace at the head of PR #9, which `origin` serves under
/// `refs/pull/9/head`, in a clone of `origin` with a branch `taken` there.
async fn pr_workspace(manager: &Fixture) -> anyhow::Result<Workspace> {
    let temp = &manager.root;
    let origin = repository(temp.path(), "origin");
    git(&origin, &["branch", "taken"]);
    std::fs::write(origin.join("fork"), "fork\n")?;
    commit(&origin, "fork");
    let head = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&origin, &["update-ref", "refs/pull/9/head", &head]);
    git(&origin, &["reset", "-q", "--hard", "HEAD~1"]);
    let clone = temp.path().join("clone");
    let source = anyhow::Context::context(origin.to_str(), "a UTF-8 path")?;
    git(temp.path(), &["clone", "-q", source, "clone"]);
    let clone = anyhow::Context::context(clone.to_str(), "a UTF-8 path")?;
    let repo = manager
        .register_repository(clone.into(), None, None)
        .await?;
    let start = CommitStart::PullHead(PullHead {
        number: PullNumber::new(9),
        reference: "refs/pull/9/head".into(),
        commit: head.into(),
        base: Some("refs/remotes/origin/main".into()),
    });
    manager
        .spaces
        .create_commit_workspace(
            &**manager,
            (&repo.id).into(),
            (None, None),
            start,
            Default::default(),
        )
        .await
}

async fn create(
    manager: &Fixture,
    workspace: &Workspace,
    branch: &str,
) -> anyhow::Result<Workspace> {
    let selector = SpaceSelector::id(&workspace.id);
    manager
        .spaces
        .create_branch(&**manager, &selector, branch, None)
        .await
}

fn checked_out(workspace: &Workspace) -> String {
    git(&workspace.path, &["branch", "--show-current"])
        .trim()
        .to_owned()
}

#[tokio::test]
async fn a_prs_workspace_takes_a_branch_at_its_head_that_builds_on_the_pr() {
    let manager = Fixture::new().await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    std::fs::write(at_pr.path.join("own"), "own\n").unwrap();
    commit(&at_pr.path, "own");
    std::fs::write(at_pr.path.join("draft"), "draft\n").unwrap();
    let head = git(&at_pr.path, &["rev-parse", "HEAD"]);

    let branched = create(&manager, &at_pr, "fix-9").await.unwrap();

    assert_eq!(branched.head, Head::Branch(BranchName::from("fix-9")));
    assert_eq!(branched.builds_on, Some(PullNumber::new(9)));
    assert_eq!(
        (&branched.id, &branched.name, &branched.path),
        (&at_pr.id, &at_pr.name, &at_pr.path)
    );
    assert_eq!(branched.state, WorkspaceState::Ready);
    assert_eq!(checked_out(&branched), "fix-9");
    assert_eq!(git(&branched.path, &["rev-parse", "fix-9"]), head);
    assert!(branched.path.join("draft").exists());
    // Its diff still starts where the PR's base does.
    assert_eq!(branched.checkout.base_ref(), at_pr.checkout.base_ref());
    // Creating it again, as a retry does, leaves it as it is.
    let again = create(&manager, &branched, "fix-9").await.unwrap();
    assert_eq!(again.head, branched.head);
}

#[tokio::test]
async fn a_name_a_local_or_remote_branch_has_is_refused() {
    let manager = Fixture::new().await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    for taken in ["main", "taken"] {
        let refused = create(&manager, &at_pr, taken).await.unwrap_err();
        assert!(
            format!("{refused:#}").contains("already named"),
            "{refused:#}"
        );
    }
    let unchanged = manager.spaces.workspace_by_id(&at_pr.id).await.unwrap();
    assert_eq!(unchanged.head, at_pr.head);
    assert_eq!(unchanged.state, WorkspaceState::Ready);
    assert_eq!(checked_out(&unchanged), "");
}

#[tokio::test]
async fn a_workspace_with_a_branch_takes_no_other() {
    let manager = Fixture::new().await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let branched = create(&manager, &at_pr, "fix-9").await.unwrap();
    let refused = create(&manager, &branched, "other").await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("has the branch fix-9"),
        "{refused:#}"
    );
    assert_eq!(checked_out(&branched), "fix-9");
}

#[tokio::test]
async fn a_creation_cut_off_after_git_finishes_on_retry() {
    let manager = Fixture::new().await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let id = at_pr.id.clone();
    manager
        .store
        .write(move |db| {
            db.execute(
                "INSERT INTO workspace_renames(workspace_id,branch,kind) VALUES (?1,'fix-9','create')",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    git(&at_pr.path, &["switch", "-q", "-c", "fix-9"]);

    let finished = create(&manager, &at_pr, "fix-9").await.unwrap();

    assert_eq!(finished.head, Head::Branch(BranchName::from("fix-9")));
    assert_eq!(finished.builds_on, Some(PullNumber::new(9)));
    manager
        .spaces
        .ensure_no_pending_rename(&at_pr.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_restored_branch_still_builds_on_the_pr() {
    let manager = Fixture::new().await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let branched = create(&manager, &at_pr, "fix-9").await.unwrap();
    let selector = SpaceSelector::id(&branched.id);
    manager
        .spaces
        .remove_selected(
            &*manager,
            &selector,
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    let restored = manager.restore_workspace(&selector).await.unwrap();

    let reopened = restored.opened.workspace;
    assert_eq!(reopened.head, branched.head);
    assert_eq!(reopened.builds_on, Some(PullNumber::new(9)));
    let reread = manager.spaces.workspace_by_id(&branched.id).await.unwrap();
    assert_eq!(reread.builds_on, Some(PullNumber::new(9)));
}
