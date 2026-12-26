use crate::model::Workspace;
use crate::scope::Caller;
use crate::stand_in;
use crate::{
    protocol::{CopySource, CreationOptions},
    workspace::NewWorkspace,
};
use anyhow::Result;
use shoal_core::test_support::{commit, git};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::space_names::SpaceSelector;
use std::{fs, path::Path};

const STATUS: &[&str] = &["status", "--porcelain", "--untracked-files=all"];

struct Fixture {
    manager: stand_in::Fixture,
    repo: crate::model::Repository,
}

impl Fixture {
    async fn copied() -> (Self, Workspace) {
        let manager = stand_in::Fixture::new().await;
        let repo = manager.repository("repo").await;
        fs::write(repo.path.join(".gitignore"), "build/\n").unwrap();
        fs::write(repo.path.join("tracked"), "tracked\n").unwrap();
        git(&repo.path, &["add", "."]);
        git(&repo.path, &["commit", "-q", "-m", "files"]);
        let source = (manager.create_workspace(&repo.id, "topic".into(), None, None, None))
            .await
            .unwrap();
        (Self { manager, repo }, source)
    }

    async fn copy(
        &self,
        source: &Workspace,
        branch: &str,
        checkpoint: Option<CheckpointNumber>,
        skip_setup: bool,
    ) -> Workspace {
        let copied = CopySource {
            workspace: SpaceSelector::id(&source.id),
            checkpoint,
        };
        let new = NewWorkspace {
            options: CreationOptions {
                skip_setup,
                ..Default::default()
            },
            ..Default::default()
        };
        let copy_branch = Some(branch.into());
        (self.manager)
            .spaces
            .create_copy(
                &*self.manager,
                (&self.repo.id).into(),
                &copied,
                copy_branch,
                new,
            )
            .await
            .unwrap()
    }

    async fn refresh(&self, workspace: &Workspace) -> Result<crate::model::Refreshed> {
        self.refresh_as(workspace, Caller::root()).await
    }

    async fn refresh_as(
        &self,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<crate::model::Refreshed> {
        let selector = SpaceSelector::id(&workspace.id);
        (self.manager)
            .spaces
            .refresh_workspace(&*self.manager, &selector, caller)
            .await
    }
}

fn agent_caller(space: &shoal_ids::space_ids::SpaceId) -> Caller {
    Caller {
        execution: Some(crate::scope::ScopedExecution {
            id: "agent".into(),
            kind: shoal_protocol::executions::ExecutionKind::Command,
            agent_execution: None,
        }),
        ..Caller::of_space(space.clone())
    }
}

fn add_commit(path: &Path, name: &str) -> String {
    fs::write(path.join(name), format!("{name}\n")).unwrap();
    commit(path, name);
    git(path, &["rev-parse", "HEAD"]).trim().to_owned()
}

#[tokio::test]
async fn a_copy_takes_its_sources_files_again_and_keeps_what_it_had() {
    let (f, source) = Fixture::copied().await;
    let copy = f.copy(&source, "copy", None, false).await;
    let unset = f.copy(&source, "unset", None, true).await;
    let started = copy.copied_from.clone().unwrap();
    assert!(f.refresh(&copy).await.unwrap().up_to_date);

    let path = &source.path;
    let committed = add_commit(path, "committed");
    fs::write(path.join("staged"), "staged\n").unwrap();
    git(path, &["add", "staged"]);
    fs::write(path.join("tracked"), "unstaged\n").unwrap();
    fs::write(path.join("untracked"), "untracked\n").unwrap();
    fs::create_dir_all(path.join("build")).unwrap();
    fs::write(path.join("build/output"), "ignored\n").unwrap();

    let refreshed = f.refresh(&copy).await.unwrap();
    assert_eq!(
        (
            refreshed.target.as_str(),
            refreshed.up_to_date,
            refreshed.setup
        ),
        ("workspace topic", false, true)
    );
    assert_eq!(refreshed.to, committed);
    assert_eq!(git(&copy.path, STATUS), git(path, STATUS));
    assert_eq!(
        git(&copy.path, &["diff", "--cached"]),
        git(path, &["diff", "--cached"])
    );
    let output = fs::read_to_string(copy.path.join("build/output")).unwrap();
    assert_eq!(output, "ignored\n");
    assert_eq!(git(&copy.path, &["rev-parse", "copy"]).trim(), committed);
    let now = refreshed.workspace.repository.worktree.copied_from.unwrap();
    assert_ne!(now.starting_checkpoint, started.starting_checkpoint);
    assert_eq!(now.head, committed);
    let checkpoints = (f
        .manager
        .spaces
        .checkpoints(&SpaceSelector::id(&copy.id), None))
    .await
    .unwrap()
    .unwrap();
    assert!(checkpoints.iter().any(|kept| kept.head == started.head));
    assert!(f.refresh(&copy).await.unwrap().up_to_date);

    let without_setup = f.refresh(&unset).await.unwrap();
    assert_eq!(
        (without_setup.up_to_date, without_setup.setup),
        (false, false)
    );
}

#[tokio::test]
async fn a_copy_of_a_checkpoint_is_up_to_date() {
    let (f, source) = Fixture::copied().await;
    let checkpoint =
        (f.manager
            .spaces
            .take_checkpoint(&*f.manager, &SpaceSelector::id(&source.id), None))
        .await
        .unwrap();
    let copy = f
        .copy(&source, "copy", Some(checkpoint.number), false)
        .await;
    add_commit(&source.path, "later");

    let refreshed = f.refresh(&copy).await.unwrap();
    assert!(refreshed.up_to_date);
    assert_eq!(
        refreshed.target,
        format!("checkpoint {} of topic", checkpoint.number)
    );
}

/// The copy caches of `workspace`'s worktree, prepared as for a
/// `frontend` cache with `access = "copy"`.
fn frontend_copy(repo: &crate::model::Repository, workspace: &Workspace) -> std::path::PathBuf {
    use shoal_core::config::repo::{Cache, CacheAccess};
    let frontend = Cache {
        access: CacheAccess::Copy,
        ..Cache::default()
    };
    let caches = std::collections::BTreeMap::from([("frontend".to_owned(), frontend)]);
    let worktree = &workspace.repository.worktree.id;
    let located = shoal_core::caches::directories(repo, &caches, Some(worktree)).unwrap();
    located.get("frontend").unwrap().clone()
}

#[tokio::test]
async fn a_refreshed_copy_takes_its_sources_cache_copies_again() {
    let (f, source) = Fixture::copied().await;
    let from = frontend_copy(&f.repo, &source);
    fs::write(from.join("output"), "first\n").unwrap();
    let copy = f.copy(&source, "copy", None, false).await;
    let copied = frontend_copy(&f.repo, &copy);
    assert_eq!(
        fs::read_to_string(copied.join("output")).unwrap(),
        "first\n"
    );
    fs::write(copied.join("left"), "left\n").unwrap();
    add_commit(&source.path, "later");
    fs::write(from.join("output"), "second\n").unwrap();

    assert!(!f.refresh(&copy).await.unwrap().up_to_date);
    assert_eq!(
        fs::read_to_string(copied.join("output")).unwrap(),
        "second\n"
    );
    assert!(!copied.join("left").exists());
}

#[tokio::test]
async fn a_copys_own_changes_and_commits_are_refused() {
    let (f, source) = Fixture::copied().await;
    let copy = f.copy(&source, "copy", None, false).await;
    add_commit(&source.path, "later");
    fs::write(copy.path.join("own"), "own\n").unwrap();

    let refused = f.refresh(&copy).await.unwrap_err().to_string();
    assert!(refused.contains("uncommitted changes to own"), "{refused}");
    assert!(refused.contains("shoal start --copy"), "{refused}");
    assert!(copy.path.join("own").exists());

    commit(&copy.path, "own");
    let refused = f.refresh(&copy).await.unwrap_err().to_string();
    assert!(
        refused.contains("1 commit(s) since it was copied"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_copy_of_a_removed_workspace_has_nothing_to_refresh_from() {
    let (f, source) = Fixture::copied().await;
    let copy = f.copy(&source, "copy", None, false).await;
    (f.manager)
        .spaces
        .remove_selected(
            &*f.manager,
            &SpaceSelector::id(&source.id),
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let refused = f.refresh(&copy).await.unwrap_err().to_string();
    assert!(refused.contains("source topic was removed"), "{refused}");
}

#[tokio::test]
async fn a_workspace_process_refreshes_a_copy_only_from_a_source_it_reaches() {
    let (f, source) = Fixture::copied().await;
    let copy = f.copy(&source, "copy", None, false).await;
    add_commit(&source.path, "later");
    let own = agent_caller(&copy.id);

    let refused = (f.refresh_as(&copy, &own).await).unwrap_err().to_string();
    assert!(refused.contains("outside this one's scope"), "{refused}");
    assert!(!f.refresh(&copy).await.unwrap().up_to_date);
}

#[tokio::test]
async fn a_copy_keeps_its_own_worktree_config() {
    let (f, source) = Fixture::copied().await;
    git(
        &f.repo.path,
        &["config", "extensions.worktreeConfig", "true"],
    );
    let copy = f.copy(&source, "copy", None, false).await;
    git(&copy.path, &["config", "--worktree", "user.name", "Copy"]);
    add_commit(&source.path, "later");

    assert!(!f.refresh(&copy).await.unwrap().up_to_date);
    let name = git(&copy.path, &["config", "--worktree", "user.name"]);
    assert_eq!(name.trim(), "Copy");
}

mod workspaces;
