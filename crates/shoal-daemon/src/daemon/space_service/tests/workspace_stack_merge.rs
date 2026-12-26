//! A workspace stacked on another, whose base squash-merges into a branch
//! that moves on before the workspace rebases onto it.

use std::fs;
use std::path::{Path, PathBuf};

use shoal_core::test_support::{commit_as, git, git_with_identity};
use shoal_ids::repository_ids::RepositoryId;
use shoal_links::stack::{Onto, Restack};
use shoal_refs::{BranchName, CommitId};
use shoal_store::test_support::seeds;

use crate::{
    daemon::{
        Manager,
        test_support::{manager, repository},
    },
    model::{EventCause, Workspace},
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_protocol::space_names::SpaceSelector;

struct Merged {
    lower: Workspace,
    upper: Workspace,
    /// The lower workspace's HEAD, which the merge took.
    merged: CommitId,
    /// The subjects and patch IDs of the upper workspace's own commits,
    /// which an earlier review of the same patch matches after a rebase.
    own: Vec<(String, String)>,
}

fn head(path: &Path) -> CommitId {
    git(path, &["rev-parse", "HEAD"]).trim().into()
}

fn commit_file(path: &Path, name: &str) {
    fs::write(path.join(name), format!("{name}\n")).unwrap();
    commit_as(path, name, name);
}

async fn registered(manager: &Manager, checkout: &Path) -> RepositoryId {
    let path = checkout.to_str().unwrap().into();
    let repo = manager.repositories.register(path, None, None).await;
    repo.unwrap().id
}

async fn create(manager: &Manager, repo: &RepositoryId, name: &str, base: &str) -> Workspace {
    let base = Some(base.to_owned());
    (manager.create_workspace(repo, name.into(), base, None, None))
        .await
        .unwrap()
}

/// A worktree with `branch` checked out, for a merge into it.
fn checked_out(checkout: &Path, branch: &str) -> PathBuf {
    let path = checkout.with_file_name(format!("merging-{branch}"));
    git(
        checkout,
        &["worktree", "add", path.to_str().unwrap(), branch],
    );
    path
}

async fn workspace(manager: &Manager, workspace: &Workspace) -> Workspace {
    (manager.spaces.workspace_by_id(&workspace.id))
        .await
        .unwrap()
}

async fn diff_base(manager: &Manager, workspace: &Workspace) -> CommitId {
    let selector = SpaceSelector::id(&workspace.id);
    let base = manager.spaces.diff_base(manager, &selector).await.unwrap();
    base.commit
}

/// The commits a review request of the workspace's HEAD would cover.
async fn series(manager: &Manager, workspace: &Workspace) -> Vec<(String, String)> {
    let base = diff_base(manager, workspace).await;
    let head = head(&workspace.path);
    let commits = shoal_git::series::commits(&workspace.path, &base, &head);
    let commits = commits.await.unwrap().unwrap();
    (commits.into_iter())
        .map(|commit| (commit.subject, commit.patch_id))
        .collect()
}

/// `upper` stacks on `lower`, which builds on `target`, with `own` commits
/// of its own. `lower` then squash-merges into `target`, checked out at
/// `merging`, which takes two unrelated commits after it.
async fn merged(
    manager: &Manager,
    repo: &RepositoryId,
    (target, merging): (&str, &Path),
    own: &[&str],
) -> Merged {
    let lower = create(manager, repo, "lower", target).await;
    commit_file(&lower.path, "lower-work");
    let upper = create(manager, repo, "upper", "lower").await;
    assert_eq!(upper.base_writer().map(|base| &base.id), Some(&lower.id));
    for name in own {
        commit_file(&upper.path, name);
    }
    let merged = head(&lower.path);
    // While the stack holds, the series leaves out its base's work.
    assert_eq!(diff_base(manager, &upper).await, merged);
    let own_series = series(manager, &upper).await;
    let subjects: Vec<&str> = (own_series.iter())
        .map(|(subject, _)| subject.as_str())
        .collect();
    assert_eq!(subjects, own);

    git_with_identity(merging, &["merge", "--squash", "lower"]);
    git_with_identity(merging, &["commit", "-m", "Merge lower"]);
    for unrelated in ["unrelated-one", "unrelated-two"] {
        commit_file(merging, unrelated);
    }
    Merged {
        lower,
        upper,
        merged,
        own: own_series,
    }
}

fn rebase(merged: &Merged, onto: &str) {
    let rebase = ["rebase", "--onto", onto, merged.merged.as_str()];
    git_with_identity(&merged.upper.path, &rebase);
}

async fn restack(
    manager: &Manager,
    merged: &Merged,
    (target, onto): (&str, Onto),
    new_base: Option<&Workspace>,
) {
    let lower = workspace(manager, &merged.lower).await;
    let target = BranchName::from(target);
    let restack = Restack {
        base: &lower,
        head: &merged.merged,
        merged_heads: &[BranchName::from("lower")],
        target: &target,
        onto,
        new_base: new_base.map(|base| base.id.clone()),
        cause: EventCause::Pr,
        account: &manager.forges.user_account(),
    };
    (manager.links)
        .restack(manager, &merged.upper.id, &restack)
        .await
        .unwrap();
}

struct Case {
    target: &'static str,
    own: &'static [&'static str],
    onto: Onto,
    /// Whether Git has the remote branch the rebase command names.
    fetched: bool,
    compared: &'static str,
}

#[tokio::test]
async fn a_merged_base_moves_the_comparison_to_the_target_so_reviews_cover_only_own_work() {
    let cases = [
        Case {
            target: "main",
            own: &["upper-one"],
            onto: Onto::Local,
            fetched: false,
            compared: "refs/heads/main",
        },
        Case {
            target: "release",
            own: &["upper-one", "upper-two"],
            onto: Onto::Remote,
            fetched: true,
            compared: "refs/remotes/origin/release",
        },
        // A repository without the remote compares with the local branch.
        Case {
            target: "main",
            own: &["upper-one"],
            onto: Onto::Remote,
            fetched: false,
            compared: "refs/heads/main",
        },
    ];
    for Case {
        target,
        own,
        onto,
        fetched,
        compared,
    } in cases
    {
        let (temp, manager) = manager().await;
        let checkout = repository(temp.path(), "repo");
        let repo = registered(&manager, &checkout).await;
        // The checkout has the default branch checked out.
        let merging = match target {
            "main" => checkout.clone(),
            _ => {
                git(&checkout, &["branch", target]);
                checked_out(&checkout, target)
            }
        };
        let merged = merged(&manager, &repo, (target, &merging), own).await;
        if fetched {
            let remote = format!("refs/remotes/origin/{target}");
            git(&checkout, &["update-ref", &remote, target]);
        }
        let unrebased = head(&merged.upper.path);

        // The restack comes before the agent rebases.
        restack(&manager, &merged, (target, onto), None).await;

        let upper = workspace(&manager, &merged.upper).await;
        assert_eq!(upper.base_worktree, None);
        assert_eq!(upper.checkout.base_ref(), Some(compared), "onto {target}");
        assert_eq!(head(&upper.path), unrebased, "the restack moves no HEAD");
        // Until it rebases, its branch holds the merged work the target
        // took as one squashed commit, which the series leaves out.
        assert_eq!(diff_base(&manager, &upper).await, merged.merged);
        assert_eq!(series(&manager, &upper).await, merged.own);

        rebase(&merged, target);

        let target_tip = git(&checkout, &["rev-parse", target]);
        assert_eq!(
            diff_base(&manager, &upper).await.as_str(),
            target_tip.trim()
        );
        assert_eq!(series(&manager, &upper).await, merged.own, "onto {target}");

        // The merged branch's workspace and branch go without moving it.
        (manager.spaces)
            .remove_selected(
                &*manager,
                &SpaceSelector::id(&merged.lower.id),
                UnsavedWork::default(),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap();
        if !git(&checkout, &["branch", "--list", "lower"])
            .trim()
            .is_empty()
        {
            git(&checkout, &["branch", "-D", "lower"]);
        }
        let upper = workspace(&manager, &merged.upper).await;
        assert_eq!(upper.checkout.base_ref(), Some(compared));
        assert_eq!(series(&manager, &upper).await, merged.own);
    }
}

#[tokio::test]
async fn a_merge_into_a_remaining_base_stacks_on_it_and_compares_with_its_branch() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = registered(&manager, &checkout).await;
    let below = create(&manager, &repo, "below", "main").await;
    let merged = merged(&manager, &repo, ("below", &below.path), &["upper-one"]).await;

    // As the PR sweep restacks: onto the remote branch the PR merged into.
    restack(&manager, &merged, ("below", Onto::Remote), Some(&below)).await;

    let upper = workspace(&manager, &merged.upper).await;
    assert_eq!(upper.base_writer().map(|base| &base.id), Some(&below.id));
    assert_eq!(upper.checkout.base_ref(), Some("refs/heads/below"));
    assert_eq!(series(&manager, &upper).await, merged.own);
    rebase(&merged, "below");
    assert_eq!(series(&manager, &upper).await, merged.own);
}

#[tokio::test]
async fn naming_the_target_repairs_a_stale_comparison_without_moving_head() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = registered(&manager, &checkout).await;
    let merged = merged(&manager, &repo, ("main", &checkout), &["upper-one"]).await;
    rebase(&merged, "main");
    // As a release before restacks moved the comparison left it: the stack
    // link gone, the merged branch still compared with.
    let upper = merged.upper.id.clone();
    (manager.store)
        .write(move |db| seeds::unstack(db, &upper))
        .await
        .unwrap();
    let stale = series(&manager, &merged.upper).await;
    assert!(stale.len() > merged.own.len(), "{stale:?}");
    let rebased = head(&merged.upper.path);

    let selector = SpaceSelector::id(&merged.upper.id);
    let repaired = manager
        .spaces
        .set_base_workspace(&*manager, &selector, Some("main".into()))
        .await
        .unwrap();

    assert_eq!(repaired.checkout.base_ref(), Some("refs/heads/main"));
    assert_eq!(repaired.base_worktree, None);
    assert_eq!(head(&repaired.path), rebased);
    assert_eq!(series(&manager, &repaired).await, merged.own);
    let again = (manager.spaces).set_base_workspace(&*manager, &selector, Some("main".into()));
    assert!(again.await.is_err(), "nothing left to change");
}
