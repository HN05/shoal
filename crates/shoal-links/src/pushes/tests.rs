use super::*;
use shoal_core::test_support::{commit, git, repository};
use shoal_protocol::{model::Head, state::WorkspaceState};

/// A workspace on `pr-9`, whose remote maps it to `main`, and a request to
/// push its HEAD there.
fn mapped_push(root: &std::path::Path) -> (Workspace, ApprovalRequest) {
    push_to(root, "pr-9", "refs/heads/main")
}

/// A workspace on `pr-9`, whose remote `pr-9` maps it to `main`, and a
/// request to push its HEAD to `destination` on `remote`.
fn push_to(
    root: &std::path::Path,
    remote: &str,
    destination: &str,
) -> (Workspace, ApprovalRequest) {
    let repo = repository(root, "repo");
    git(&repo, &["switch", "-q", "-c", "pr-9"]);
    git(&repo, &["config", "branch.pr-9.pushRemote", "pr-9"]);
    git(
        &repo,
        &[
            "config",
            "remote.pr-9.url",
            "https://forge.example/someone/repo.git",
        ],
    );
    git(
        &repo,
        &[
            "config",
            "remote.pr-9.push",
            "refs/heads/pr-9:refs/heads/main",
        ],
    );
    let workspace = Workspace::new_record(
        "repo".into(),
        "work".into(),
        repo.clone(),
        Head::Branch("pr-9".into()),
        WorkspaceState::Ready,
    );
    let push = PushSpecification {
        remote: remote.into(),
        url: None,
        destination: destination.into(),
        commit: Some(git(&repo, &["rev-parse", "HEAD"]).trim().into()),
        replaces: None,
        source: None,
        agent: None,
    };
    let request = proposal(
        &workspace.id,
        Target::Push,
        destination,
        Specification::Push(push),
    );
    (workspace, request)
}

#[tokio::test]
async fn a_push_where_the_branch_maps_holds_while_the_branch_stays() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (workspace, request) = mapped_push(root.path());
    assert!(push_current(&workspace, &request).await?);
    Ok(())
}

#[tokio::test]
async fn a_push_where_the_branch_maps_is_outdated_by_a_new_commit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (workspace, request) = mapped_push(root.path());
    std::fs::write(workspace.path.join("more"), "more\n")?;
    commit(&workspace.path, "more");
    assert!(!push_current(&workspace, &request).await?);
    Ok(())
}

#[tokio::test]
async fn a_push_under_the_branchs_own_name_is_outdated_by_a_new_commit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (workspace, request) = push_to(root.path(), "origin", "refs/heads/pr-9");
    assert!(push_current(&workspace, &request).await?);
    std::fs::write(workspace.path.join("more"), "more\n")?;
    commit(&workspace.path, "more");
    assert!(!push_current(&workspace, &request).await?);
    Ok(())
}

/// The reason a push to `destination` on `pr-9` gets from a workspace whose
/// `pr-9` pushes to pr9's head, `main`.
async fn reason_for(destination: &str) -> Result<String> {
    let root = tempfile::tempdir()?;
    let (mut workspace, request) = push_to(root.path(), "pr-9", destination);
    workspace.builds_on = Some(shoal_forge_types::numbers::PullNumber::new(9));
    workspace.links.prs.push(shoal_protocol::model::LinkedItem {
        url: "https://forge.example/team/repo/pulls/9".parse()?,
        title: None,
    });
    let push = request.pending_push().context("a push request")?;
    Ok(fork_head_reason(&workspace, push).await)
}

#[tokio::test]
async fn only_a_push_to_the_prs_head_names_the_pr_and_the_forks_url() -> Result<()> {
    let reason = reason_for("refs/heads/main").await?;
    assert!(
        reason.contains("pr9") && reason.contains("https://forge.example/someone/repo.git"),
        "{reason}"
    );
    assert_eq!(reason_for("refs/heads/other").await?, "");
    Ok(())
}

#[tokio::test]
async fn a_push_of_the_branch_is_outdated_once_the_workspace_takes_another() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (mut workspace, mut request) = mapped_push(root.path());
    if let Specification::Push(push) = &mut request.specification {
        push.source = Some("pr-9".into());
    }
    assert!(push_current(&workspace, &request).await?);
    // shoal branch create fix, then a commit there.
    git(&workspace.path, &["switch", "-q", "-c", "fix"]);
    workspace.repository.worktree.head = Head::Branch("fix".into());
    std::fs::write(workspace.path.join("more"), "more\n")?;
    commit(&workspace.path, "more");
    assert!(!push_current(&workspace, &request).await?);
    Ok(())
}

#[test]
fn only_a_push_of_the_workspaces_branch_publishes_its_head() {
    let push = PushSpecification {
        remote: "origin".into(),
        url: None,
        destination: "refs/heads/fix".into(),
        commit: Some("a".repeat(40).into()),
        replaces: None,
        source: Some("fix".into()),
        agent: None,
    };
    assert_eq!(published_head(&push), push.commit.as_ref());
    let elsewhere = PushSpecification {
        source: None,
        ..push.clone()
    };
    assert_eq!(published_head(&elsewhere), None);
    let deletion = PushSpecification {
        commit: None,
        ..push
    };
    assert_eq!(published_head(&deletion), None);
}
