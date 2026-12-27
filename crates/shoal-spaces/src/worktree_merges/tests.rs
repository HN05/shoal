use std::fs;
use std::path::Path;

use anyhow::Result;
use shoal_core::test_support::{commit, git, repository};
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::space_names::SpaceSelector;

use crate::forge::items::action::MergeMethod;
use crate::model::{Access, MergedWorktree, Workspace, WorktreeHold, WorktreeMerge};
use crate::notifications::AlertKind;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::state::WorkspaceState;

struct Worktrees {
    manager: Fixture,
    fix: Workspace,
    main_line: Workspace,
}

impl Worktrees {
    /// Two worktrees of one repository, `fix` with a commit of its own.
    async fn new() -> Self {
        let manager = Fixture::new().await;
        let [fix, main_line] = workspaces(&manager, "repo", ["fix", "main-line"]).await;
        fs::write(fix.path.join("feature"), "feature\n").unwrap();
        commit(&fix.path, "feature");
        Self {
            manager,
            fix,
            main_line,
        }
    }

    async fn merge(&self, change: impl FnOnce(&mut WorktreeMerge)) -> Result<MergedWorktree> {
        let mut merge = merge_of(&self.fix, &self.main_line);
        change(&mut merge);
        (self.manager.spaces)
            .merge_worktrees(&*self.manager, &merge, Caller::root())
            .await
    }
}

async fn workspaces<const N: usize>(
    manager: &Fixture,
    repo: &str,
    names: [&str; N],
) -> [Workspace; N] {
    let checkout = repository(manager.root.path(), repo);
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut created = Vec::new();
    for name in names {
        let workspace = manager.create_workspace(&repo.id, name.into(), None, None, None);
        created.push(workspace.await.unwrap());
    }
    created.try_into().unwrap()
}

fn selector(workspace: &Workspace) -> WorktreeSelector {
    WorktreeSelector::Id(workspace.repository.worktree.id.clone())
}

fn merge_of(source: &Workspace, into: &Workspace) -> WorktreeMerge {
    WorktreeMerge {
        worktree: selector(source),
        into: selector(into),
        method: None,
        message: None,
    }
}

fn head(path: &Path) -> String {
    git(path, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn status(path: &Path) -> String {
    git(path, &["status", "--porcelain"])
}

#[tokio::test]
async fn a_branch_and_its_uncommitted_files_merge_into_another_worktree() {
    let worktrees = Worktrees::new().await;
    let (fix, main_line) = (&worktrees.fix, &worktrees.main_line);
    fs::write(fix.path.join("notes"), "unsaved\n").unwrap();
    fs::write(main_line.path.join("draft"), "its own\n").unwrap();
    let fix_head = head(&fix.path);

    let merged = worktrees.merge(|_| {}).await.unwrap();

    assert_eq!(head(&main_line.path), fix_head);
    assert_eq!(merged.commit.as_str(), fix_head);
    assert!(merged.updated && merged.fast_forward);
    assert_eq!(merged.commits.len(), 1, "{:?}", merged.commits);
    assert_eq!(merged.carried, ["notes"]);
    assert_eq!(status(&main_line.path), "?? draft\n?? notes\n");
    // The source keeps its branch and its files.
    assert_eq!(head(&fix.path), fix_head);
    assert_eq!(status(&fix.path), "?? notes\n");
    let into = SpaceSelector::id(&main_line.id);
    let into = worktrees.manager.spaces.workspace(&into).await.unwrap();
    assert_eq!(into.state, WorkspaceState::Ready);
}

#[tokio::test]
async fn a_squash_takes_its_message() {
    let worktrees = Worktrees::new().await;
    let before = head(&worktrees.main_line.path);

    let merged = worktrees
        .merge(|merge| {
            merge.method = Some(MergeMethod::Squash);
            merge.message = Some("Take the fix".into());
        })
        .await
        .unwrap();

    assert_eq!(merged.method, MergeMethod::Squash);
    let made = git(
        &worktrees.main_line.path,
        &["show", "-s", "--format=%P %s", "HEAD"],
    );
    assert_eq!(made.trim(), format!("{before} Take the fix"));
}

#[tokio::test]
async fn a_message_needs_a_squash_and_leaves_the_worktree_ready() {
    let worktrees = Worktrees::new().await;
    let refused = worktrees.merge(|merge| merge.message = Some("Take it".into()));
    let refused = refused.await.unwrap_err();
    assert!(format!("{refused:#}").contains("squash"), "{refused:#}");
    worktrees.merge(|_| {}).await.unwrap();
}

#[tokio::test]
async fn a_conflict_or_a_touched_uncommitted_file_changes_nothing() {
    let worktrees = Worktrees::new().await;
    let into = &worktrees.main_line.path;
    fs::write(into.join("feature"), "its own\n").unwrap();
    let before = head(into);

    let touched = worktrees.merge(|_| {}).await.unwrap_err();
    assert!(format!("{touched:#}").contains("feature"), "{touched:#}");
    assert_eq!(head(into), before);
    assert_eq!(status(into), "?? feature\n");

    commit(into, "feature");
    let before = head(into);
    let conflict = worktrees.merge(|_| {}).await.unwrap_err();
    assert!(
        format!("{conflict:#}").contains("does not apply cleanly"),
        "{conflict:#}"
    );
    assert_eq!(head(into), before);
    assert_eq!(status(into), "");
}

#[tokio::test]
async fn only_two_worktrees_of_one_repository_merge() {
    let worktrees = Worktrees::new().await;
    let itself = worktrees.merge(|merge| merge.into = merge.worktree.clone());
    let itself = itself.await.unwrap_err();
    assert!(format!("{itself:#}").contains("into itself"), "{itself:#}");

    let [other] = workspaces(&worktrees.manager, "other", ["other"]).await;
    let other = worktrees.merge(|merge| merge.into = selector(&other));
    let other = other.await.unwrap_err();
    assert!(
        format!("{other:#}").contains("different repositories"),
        "{other:#}"
    );
}

#[tokio::test]
async fn a_worktree_in_another_operation_takes_no_merge() {
    let worktrees = Worktrees::new().await;
    let spaces = &worktrees.manager.spaces;
    let before = head(&worktrees.main_line.path);
    let reserved = spaces.reserve_lifecycle(&worktrees.main_line.id, WorkspaceState::Stopping);
    let reserved = reserved.await.unwrap();

    assert!(worktrees.merge(|_| {}).await.is_err());

    spaces.release_lifecycle(reserved, None).await.unwrap();
    assert_eq!(head(&worktrees.main_line.path), before);
}

/// A space may hold a worktree nobody works in, as once its worker went.
#[tokio::test]
async fn a_worktree_only_held_takes_a_merge() {
    let worktrees = Worktrees::new().await;
    let (manager, into) = (&worktrees.manager, &worktrees.main_line);
    let held = manager.spaces.set_worktree_access(
        &**manager,
        &worktrees.fix.id,
        &into.repository.worktree.id,
        Access::Write,
        Some(WorktreeHold::default()),
    );
    held.await.unwrap();
    let selector = SpaceSelector::id(&into.id);
    let removed = manager.spaces.remove_selected(
        &**manager,
        &selector,
        crate::removal::UnsavedWork::default(),
        crate::removal::InspectionPolicy::GitOnly,
    );
    removed.await.unwrap();

    worktrees.merge(|_| {}).await.unwrap();

    assert_eq!(head(&into.path), head(&worktrees.fix.path));
}

#[tokio::test]
async fn the_agent_that_works_where_the_merge_lands_is_told_unless_it_merged() {
    let worktrees = Worktrees::new().await;
    let (manager, into) = (&worktrees.manager, &worktrees.main_line);
    fs::write(worktrees.fix.path.join("notes"), "unsaved\n").unwrap();
    let told = || -> Vec<String> {
        let state = manager.store.state();
        (shoal_daemon_base::alerts::unread_of(&state, Some(&into.id)).into_iter())
            .filter(|alert| alert.kind() == AlertKind::WorktreeMerged)
            .map(|alert| alert.message().to_string())
            .collect()
    };

    let merged = worktrees.merge(|_| {}).await.unwrap();

    let [message] = &told()[..] else {
        panic!("{:?}", told())
    };
    for part in ["fix merged into main-line", merged.commit.as_str(), "notes"] {
        assert!(message.contains(part), "{message}");
    }

    // Nothing arrives a second time.
    worktrees.merge(|_| {}).await.unwrap();
    assert_eq!(told().len(), 1);

    fs::write(worktrees.fix.path.join("later"), "later\n").unwrap();
    let own = Caller {
        space_id: into.id.clone(),
        ..Caller::root().clone()
    };
    let merge = merge_of(&worktrees.fix, into);
    (manager.spaces.merge_worktrees(&**manager, &merge, &own))
        .await
        .unwrap();
    assert_eq!(told().len(), 1);
}
