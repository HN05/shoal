use crate::forge::numbers::PullNumber;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::{commit, git, repository};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

use crate::{
    model::{Head, Workspace},
    protocol::{CommitStart, NewBranch, PullHead},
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
            (shoal_ids::space_ids::SpaceId::root(), Caller::root()),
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
        .create_branch(
            &**manager,
            &selector,
            &NewBranch::Named(branch.into()),
            None,
            Caller::root(),
        )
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
            let intent = super::intent::BranchIntent {
                branch: "fix-9".into(),
                kind: super::intent::ChangeKind::Create,
            };
            intent.record(db, &id)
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

    let reopened = restored.space.into_workspace().unwrap();
    assert_eq!(reopened.head, branched.head);
    assert_eq!(reopened.builds_on, Some(PullNumber::new(9)));
    let reread = manager.spaces.workspace_by_id(&branched.id).await.unwrap();
    assert_eq!(reread.builds_on, Some(PullNumber::new(9)));
}

/// PR #9 as the forge reports it: from the fork `someone/repo`'s `main`,
/// letting maintainers push there as `maintainer_edits` says.
fn fork_pull(maintainer_edits: Option<bool>) -> crate::forge::PullRequest {
    crate::forge::PullRequest {
        number: PullNumber::new(9),
        title: "Fix".into(),
        url: "https://forge.example/team/repo/pulls/9".parse().unwrap(),
        labels: Vec::new(),
        head: "main".into(),
        base: "main".into(),
        head_commit: None,
        fork: true,
        head_ref: Some("refs/pull/9/head".into()),
        head_repository: Some("someone/repo".into()),
        maintainer_edits,
    }
}

/// A PR the forge reports, which its test may change.
type Reported = std::sync::Arc<std::sync::Mutex<crate::forge::PullRequest>>;

/// A fixture whose forge reports `pull`, which each workspace has
/// assigned until a branch change relates it.
async fn assigned_fork_pull(
    pull: crate::forge::PullRequest,
) -> (Fixture, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let (manager, related, _) = reporting_fork_pull(pull).await;
    (manager, related)
}

/// As [`assigned_fork_pull`], with the PR the forge reports.
async fn reporting_fork_pull(
    pull: crate::forge::PullRequest,
) -> (
    Fixture,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    Reported,
) {
    let related = std::sync::Arc::<std::sync::atomic::AtomicBool>::default();
    let flag = related.clone();
    let url = pull.url.clone();
    let reported = Reported::new(std::sync::Mutex::new(pull));
    let shared = reported.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        let recorded = daemon.recorded.clone();
        daemon.items = Box::new(crate::stand_in::items::OnePull(recorded, shared.clone()));
        daemon.link_records = Box::new(crate::stand_in::link_records::AssignedPull {
            pull: url.clone(),
            related: flag.clone(),
        });
    })
    .await;
    (manager, related, reported)
}

async fn create_at_head(manager: &Fixture, workspace: &Workspace) -> anyhow::Result<Workspace> {
    let selector = SpaceSelector::id(&workspace.id);
    manager
        .spaces
        .create_branch(
            &**manager,
            &selector,
            &NewBranch::PullHead,
            None,
            Caller::root(),
        )
        .await
}

#[tokio::test]
async fn a_fork_prs_workspace_takes_a_branch_that_pushes_to_the_prs_head() {
    let (manager, related) = assigned_fork_pull(fork_pull(Some(true))).await;
    let at_pr = pr_workspace(&manager).await.unwrap();

    let branched = create_at_head(&manager, &at_pr).await.unwrap();

    assert_eq!(branched.head, Head::Branch(BranchName::from("pr-9")));
    let pushed_to = crate::git::fork_head::pull_pushed_to(&branched)
        .await
        .unwrap();
    assert_eq!(pushed_to, Some(PullNumber::new(9)));
    assert!(!related.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(checked_out(&branched), "pr-9");
    let target = crate::git::push_target(&branched.path, &"pr-9".into())
        .await
        .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("pr-9", "main")
    );
    let url = git(&branched.path, &["remote", "get-url", "pr-9"]);
    assert_eq!(url.trim(), "https://forge.example/someone/repo.git");
    let upstream = git(
        &branched.path,
        &["rev-parse", "--abbrev-ref", "pr-9@{upstream}"],
    );
    assert_eq!(upstream.trim(), "pr-9/main");
    // Asking again, as a retry does, leaves it as it is.
    let again = create_at_head(&manager, &branched).await.unwrap();
    assert_eq!(again.head, branched.head);
}

#[tokio::test]
async fn a_pr_that_lets_no_maintainer_push_refuses_its_head() {
    for edits in [Some(false), None] {
        let (manager, _) = assigned_fork_pull(fork_pull(edits)).await;
        let at_pr = pr_workspace(&manager).await.unwrap();
        let refused = create_at_head(&manager, &at_pr).await.unwrap_err();
        assert!(
            format!("{refused:#}").contains("shoal branch create <name>"),
            "{refused:#}"
        );
        let unchanged = manager.spaces.workspace_by_id(&at_pr.id).await.unwrap();
        assert_eq!(unchanged.head, at_pr.head);
        let remotes = git(&at_pr.path, &["remote"]);
        assert!(!remotes.contains("pr-9"), "{remotes}");
    }
}

#[tokio::test]
async fn a_branch_that_pushes_to_a_prs_head_gives_way_to_one_of_its_own() {
    let (manager, related) = assigned_fork_pull(fork_pull(Some(true))).await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let at_head = create_at_head(&manager, &at_pr).await.unwrap();

    let own = create(&manager, &at_head, "fix-9").await.unwrap();

    assert_eq!(own.head, Head::Branch(BranchName::from("fix-9")));
    assert_eq!(own.builds_on, Some(PullNumber::new(9)));
    let pushed_to = crate::git::fork_head::pull_pushed_to(&own).await.unwrap();
    assert_eq!(pushed_to, None);
    assert!(related.load(std::sync::atomic::Ordering::SeqCst));
    let target = crate::git::push_target(&own.path, &"fix-9".into())
        .await
        .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "fix-9")
    );
}

#[tokio::test]
async fn opening_the_pr_again_records_its_head_where_the_branch_pushes() {
    let (manager, _) = assigned_fork_pull(fork_pull(Some(true))).await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let branched = create_at_head(&manager, &at_pr).await.unwrap();
    let local = git(&branched.path, &["rev-parse", "HEAD"]);
    // The contributor pushes again.
    let origin = manager.root.path().join("origin");
    git(&origin, &["switch", "-q", "--detach", "refs/pull/9/head"]);
    std::fs::write(origin.join("more"), "more\n").unwrap();
    commit(&origin, "more");
    let moved = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&origin, &["update-ref", "refs/pull/9/head", &moved]);

    let opened = manager
        .spaces
        .open_pull_head(
            &*manager,
            branched.repository_id().into(),
            "https://forge.example/team/repo/pulls/9".parse().unwrap(),
            PullHead {
                number: PullNumber::new(9),
                reference: "refs/pull/9/head".into(),
                commit: moved.clone().into(),
                base: None,
            },
            Default::default(),
            Caller::root(),
        )
        .await
        .unwrap();

    assert_eq!(opened.workspace.id, branched.id);
    assert_eq!(opened.workspace.head, branched.head);
    assert_eq!(git(&branched.path, &["rev-parse", "HEAD"]), local);
    let recorded = git(&branched.path, &["rev-parse", "refs/remotes/pr-9/main"]);
    assert_eq!(recorded.trim(), moved);
}

#[tokio::test]
async fn a_refresh_fast_forwards_to_the_prs_head_through_origin() {
    let (manager, _, reported) = reporting_fork_pull(fork_pull(Some(true))).await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let branched = create_at_head(&manager, &at_pr).await.unwrap();
    // The contributor pushes again; origin serves it under its PR ref.
    let origin = manager.root.path().join("origin");
    git(&origin, &["switch", "-q", "--detach", "refs/pull/9/head"]);
    std::fs::write(origin.join("more"), "more\n").unwrap();
    commit(&origin, "more");
    let moved = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&origin, &["update-ref", "refs/pull/9/head", &moved]);
    reported.lock().unwrap().head_commit = Some(moved.clone().into());

    let selector = SpaceSelector::id(&branched.id);
    manager
        .spaces
        .refresh_workspace(&*manager, &selector, Caller::root())
        .await
        .unwrap();

    assert_eq!(git(&branched.path, &["rev-parse", "HEAD"]).trim(), moved);
    let recorded = git(&branched.path, &["rev-parse", "refs/remotes/pr-9/main"]);
    assert_eq!(recorded.trim(), moved);
}

#[tokio::test]
async fn a_head_branch_cut_off_after_git_finishes_on_retry_without_the_forge() {
    // The forge answers no PR read here.
    let related = std::sync::Arc::<std::sync::atomic::AtomicBool>::default();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        daemon.link_records = Box::new(crate::stand_in::link_records::AssignedPull {
            pull: "https://forge.example/team/repo/pulls/9".parse().unwrap(),
            related: related.clone(),
        });
    })
    .await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let at = at_pr.at().unwrap().commit.clone();
    let fork = crate::git::fork_head::ForkHead {
        remote: "pr-9".into(),
        url: "https://forge.example/someone/repo.git".into(),
        branch: "main".into(),
        commit: at,
    };
    let branch = BranchName::from("pr-9");
    crate::git::fork_head::track_fork_head(&at_pr.path, &branch, &fork)
        .await
        .unwrap();
    let id = at_pr.id.clone();
    manager
        .store
        .write(move |db| {
            let intent = super::intent::BranchIntent {
                branch: "pr-9".into(),
                kind: super::intent::ChangeKind::PullHead,
            };
            intent.record(db, &id)
        })
        .await
        .unwrap();
    git(&at_pr.path, &["switch", "-q", "-c", "pr-9"]);

    let finished = create_at_head(&manager, &at_pr).await.unwrap();

    assert_eq!(finished.head, Head::Branch(branch));
    let pushed_to = crate::git::fork_head::pull_pushed_to(&finished)
        .await
        .unwrap();
    assert_eq!(pushed_to, Some(PullNumber::new(9)));
}

#[tokio::test]
async fn a_head_branch_cut_off_before_git_leaves_the_name_to_a_branch_of_its_own() {
    let manager = Fixture::new().await;
    let at_pr = pr_workspace(&manager).await.unwrap();
    let fork = crate::git::fork_head::ForkHead {
        remote: "pr-9".into(),
        url: "https://forge.example/someone/repo.git".into(),
        branch: "main".into(),
        commit: at_pr.at().unwrap().commit.clone(),
    };
    let branch = BranchName::from("pr-9");
    crate::git::fork_head::track_fork_head(&at_pr.path, &branch, &fork)
        .await
        .unwrap();
    let id = at_pr.id.clone();
    manager
        .store
        .write(move |db| {
            let intent = super::intent::BranchIntent {
                branch: "pr-9".into(),
                kind: super::intent::ChangeKind::PullHead,
            };
            intent.record(db, &id)
        })
        .await
        .unwrap();

    let own = create(&manager, &at_pr, "pr-9").await.unwrap();

    assert_eq!(own.head, Head::Branch(branch.clone()));
    let target = crate::git::push_target(&own.path, &branch).await.unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "pr-9")
    );
}
