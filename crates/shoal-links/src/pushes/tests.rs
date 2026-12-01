use super::*;
use shoal_core::test_support::{commit, git, repository};
use shoal_protocol::{model::Head, state::WorkspaceState};

/// A workspace on `pr-9`, whose remote maps it to `main`, and a request to
/// push its HEAD there.
fn mapped_push(root: &std::path::Path) -> (Workspace, ApprovalRequest) {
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
        remote: "pr-9".into(),
        url: None,
        destination: "refs/heads/main".into(),
        commit: Some(git(&repo, &["rev-parse", "HEAD"]).trim().into()),
        replaces: None,
        agent: None,
    };
    let request = proposal(
        &workspace.id,
        Target::Push,
        "refs/heads/main",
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
