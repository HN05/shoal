use crate::config::modes::BuildOutputs;
use crate::model::CheckpointCause;
use crate::model::{Repository, Workspace};
use crate::protocol::CopySource;
use crate::stand_in;
use crate::workspace::NewWorkspace;
use anyhow::Result;
use shoal_core::test_support::stalls::{HANG_LIMIT, guard_within};
use shoal_core::test_support::{git, global_config, repository};
use shoal_daemon_base::callers::Access;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_refs::BranchName;
use std::fs;

use crate::{
    removal::{InspectionPolicy, UnsavedWork},
    scope::Caller,
    state::WorkspaceState,
};
use shoal_protocol::space_names::SpaceSelector;

struct Fixture {
    manager: stand_in::Fixture,
    repository: Repository,
    source: Workspace,
}

impl Fixture {
    async fn new() -> Self {
        Self::on(stand_in::Fixture::new().await).await
    }

    async fn on(manager: stand_in::Fixture) -> Self {
        let root = &manager.root;
        let checkout = repository(root.path(), "repo");
        fs::write(checkout.join(".gitignore"), "build/\n").unwrap();
        fs::write(checkout.join("deleted"), "deleted\n").unwrap();
        git(&checkout, &["add", "."]);
        git(&checkout, &["commit", "-m", "files"]);
        let repo = manager
            .register_repository(checkout.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        let source = manager
            .create_workspace(&repo.id, "topic".into(), None, None, None)
            .await
            .unwrap();
        let path = &source.path;
        fs::write(path.join("tracked"), "staged\n").unwrap();
        git(path, &["add", "tracked"]);
        fs::write(path.join("tracked"), "staged then changed\n").unwrap();
        fs::remove_file(path.join("deleted")).unwrap();
        fs::write(path.join("untracked"), "untracked\n").unwrap();
        fs::create_dir_all(path.join("build")).unwrap();
        fs::write(path.join("build/output"), "ignored\n").unwrap();
        Self {
            manager,
            repository: repo,
            source,
        }
    }

    async fn copy(
        &self,
        checkpoint: Option<CheckpointNumber>,
        branch: Option<String>,
    ) -> Result<Workspace> {
        self.copy_as(checkpoint, branch, NewWorkspace::default())
            .await
    }

    async fn copy_as(
        &self,
        checkpoint: Option<CheckpointNumber>,
        branch: Option<String>,
        new: NewWorkspace<'_>,
    ) -> Result<Workspace> {
        let source = CopySource {
            workspace: SpaceSelector::id(&self.source.id),
            checkpoint,
        };
        let repository = (self.source.repository_id()).into();
        (self.manager)
            .spaces
            .create_copy(&*self.manager, repository, &source, branch, new)
            .await
    }

    /// Git creates the worktree before the profile is looked up, so its
    /// creation fails after that.
    async fn failed_pending_copy(&self, checkpoint: Option<CheckpointNumber>) -> Workspace {
        let source = CopySource {
            workspace: SpaceSelector::id(&self.source.id),
            checkpoint,
        };
        let new = NewWorkspace {
            git_profile: Some("work"),
            pending: true,
            ..Default::default()
        };
        let repository = (self.source.repository_id()).into();
        let copy_branch = None;
        let copy = (self.manager.spaces.create_copy(
            &*self.manager,
            repository,
            &source,
            copy_branch,
            new,
        ))
        .await
        .unwrap();
        assert!(copy.checkout.is_pending());
        assert!(!copy.path.exists());
        let selector = SpaceSelector::id(&copy.id);
        let failed = self
            .manager
            .spaces
            .create_pending_worktree(&*self.manager, &selector, None)
            .await;
        assert!(failed.is_err(), "{failed:?}");
        let copy = self.manager.spaces.workspace_by_id(&copy.id).await.unwrap();
        assert_eq!(copy.state, WorkspaceState::Failed);
        assert!(copy.checkout.is_pending() && copy.path.exists());
        fs::write(copy.path.join("mine"), "mine\n").unwrap();
        self.manager.config.publish(global_config(
            "[machine.git_profiles.work]\nuser.email = 'work@example.invalid'\n",
        ));
        copy
    }

    async fn kept_before_retry(&self, copy: &Workspace) -> String {
        let checkpoints = (self
            .manager
            .spaces
            .checkpoints(&SpaceSelector::id(&copy.id), None))
        .await
        .unwrap()
        .unwrap();
        let kept = (checkpoints.iter())
            .find(|checkpoint| checkpoint.cause == CheckpointCause::Refresh)
            .expect("a checkpoint keeps what the retry replaced");
        git(&copy.path, &["show", &format!("{}:mine", kept.commit)])
    }

    async fn unsaved_work(&self, workspace: &Workspace) -> Vec<String> {
        let check = (self.manager)
            .spaces
            .check_removal(
                &*self.manager,
                &SpaceSelector::id(&workspace.id),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap();
        let mut work = check.unsaved_work();
        if !check.commits_kept() {
            work.push(format!("{} commits", check.unpushed_commits));
        }
        work
    }
}

const STATUS: &[&str] = &["status", "--porcelain", "--untracked-files=all"];

#[tokio::test]
async fn a_copy_takes_the_files_and_diff_base_of_its_source() {
    let f = Fixture::new().await;
    let copy = f.copy(None, None).await.unwrap();
    assert_eq!(copy.branch().map(BranchName::as_str), Some("topic-copy"));
    assert_eq!(copy.state, WorkspaceState::Ready);
    assert_eq!(git(&copy.path, STATUS), git(&f.source.path, STATUS));
    assert_eq!(
        git(&copy.path, &["diff", "--cached"]),
        git(&f.source.path, &["diff", "--cached"])
    );
    assert_eq!(
        fs::read_to_string(copy.path.join("build/output")).unwrap(),
        "ignored\n"
    );
    assert_eq!(copy.checkout.base(), f.source.checkout.base());
    let copied = copy.repository.worktree.copied_from.unwrap();
    assert_eq!(copied.workspace.unwrap().id, f.source.id);
    assert_eq!(
        (copied.checkpoint, copied.starting_checkpoint),
        (None, 1.into())
    );
    assert_eq!(
        copied.head,
        git(&f.source.path, &["rev-parse", "HEAD"]).trim()
    );
}

#[tokio::test]
async fn a_copy_of_a_live_workspace_takes_its_cache_copies() {
    let f = Fixture::new().await;
    let caches = shoal_core::caches::Layout::of(&f.repository);
    let source = caches
        .private(&f.source.repository.worktree.id)
        .join("frontend");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("output"), "built\n").unwrap();
    let copy = f.copy(None, None).await.unwrap();
    let copied = caches
        .private(&copy.repository.worktree.id)
        .join("frontend");
    assert_eq!(
        fs::read_to_string(copied.join("output")).unwrap(),
        "built\n"
    );
    fs::write(copied.join("output"), "changed in the copy\n").unwrap();
    assert_eq!(
        fs::read_to_string(source.join("output")).unwrap(),
        "built\n"
    );
}

#[tokio::test]
async fn a_retried_copy_takes_its_sources_files_as_they_are_then() {
    let f = Fixture::new().await;
    let copy = f.failed_pending_copy(None).await;
    let path = &f.source.path;
    git(path, &["add", "--all"]);
    git(path, &["commit", "-q", "-m", "later"]);
    fs::write(path.join("untracked"), "changed later\n").unwrap();
    let selector = SpaceSelector::id(&copy.id);
    let copy = f
        .manager
        .spaces
        .create_pending_worktree(&*f.manager, &selector, None)
        .await
        .unwrap();
    assert!(!copy.checkout.is_pending());
    let head = git(path, &["rev-parse", "HEAD"]);
    assert_eq!(git(&copy.path, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&copy.path, STATUS), git(path, STATUS));
    assert_eq!(
        fs::read_to_string(copy.path.join("untracked")).unwrap(),
        "changed later\n"
    );
    let email = git(&copy.path, &["config", "user.email"]);
    assert_eq!(email.trim(), "work@example.invalid");
    assert!(!copy.path.join("mine").exists());
    assert_eq!(f.kept_before_retry(&copy).await, "mine\n");
    assert_eq!(
        copy.repository.worktree.copied_from.unwrap().head,
        head.trim()
    );
}

#[tokio::test]
async fn a_retried_copy_takes_its_sources_cache_copies_as_they_are_then() {
    let f = Fixture::new().await;
    let frontend = shoal_core::config::repo::Cache {
        access: shoal_core::config::repo::CacheAccess::Copy,
        ..Default::default()
    };
    let caches = std::collections::BTreeMap::from([("frontend".to_owned(), frontend)]);
    let worktree = &f.source.repository.worktree.id;
    let located = shoal_core::caches::directories(&f.repository, &caches, Some(worktree));
    let from = located.unwrap().get("frontend").unwrap().clone();
    fs::write(from.join("output"), "first\n").unwrap();
    let copy = f.failed_pending_copy(None).await;
    fs::write(from.join("output"), "later\n").unwrap();
    let selector = SpaceSelector::id(&copy.id);
    let copy = f
        .manager
        .spaces
        .create_pending_worktree(&*f.manager, &selector, None)
        .await
        .unwrap();
    let copied = shoal_core::caches::Layout::of(&f.repository)
        .private(&copy.repository.worktree.id)
        .join("frontend");
    assert_eq!(
        fs::read_to_string(copied.join("output")).unwrap(),
        "later\n"
    );
}

#[tokio::test]
async fn a_retry_that_could_not_keep_the_failed_copys_files_is_refused() {
    let f = Fixture::new().await;
    let copy = f.failed_pending_copy(None).await;
    let nested = copy.path.join("nested");
    fs::create_dir(&nested).unwrap();
    git(&nested, &["init", "-q"]);
    fs::write(nested.join("file"), "nested\n").unwrap();
    let selector = SpaceSelector::id(&copy.id);
    let refused = f
        .manager
        .spaces
        .create_pending_worktree(&*f.manager, &selector, None)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(nested.join("file").exists());
    assert!(copy.path.join("mine").exists());
    let copy = f.manager.spaces.workspace_by_id(&copy.id).await.unwrap();
    assert!(copy.checkout.is_pending());
}

#[tokio::test]
async fn a_retry_of_a_failed_copy_switched_to_another_branch_is_refused() {
    let f = Fixture::new().await;
    let copy = f.failed_pending_copy(None).await;
    let recorded = git(&copy.path, &["rev-parse", "HEAD"]);
    git(&copy.path, &["switch", "-q", "-c", "other"]);
    git(&f.source.path, &["add", "--all"]);
    git(&f.source.path, &["commit", "-q", "-m", "later"]);
    let selector = SpaceSelector::id(&copy.id);
    let refused = f
        .manager
        .spaces
        .create_pending_worktree(&*f.manager, &selector, None)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    let branch = copy.branch().unwrap().as_str();
    assert_eq!(git(&copy.path, &["rev-parse", branch]), recorded);
    assert_eq!(git(&copy.path, &["rev-parse", "other"]), recorded);
    assert!(copy.path.join("mine").exists());
}

#[tokio::test]
async fn a_retry_of_a_failed_copy_in_a_git_operation_is_refused() {
    let f = Fixture::new().await;
    let checkpoint = f
        .manager
        .spaces
        .take_checkpoint(&*f.manager, &f.manager.named("topic").await, None)
        .await
        .unwrap();
    let copy = f.failed_pending_copy(Some(checkpoint.number)).await;
    let git_dir = git(&copy.path, &["rev-parse", "--absolute-git-dir"]);
    let merge_head = std::path::Path::new(git_dir.trim()).join("MERGE_HEAD");
    fs::write(&merge_head, git(&copy.path, &["rev-parse", "HEAD"])).unwrap();
    let selector = SpaceSelector::id(&copy.id);
    let refused = f
        .manager
        .spaces
        .create_pending_worktree(&*f.manager, &selector, None)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(merge_head.exists());
    assert!(copy.path.join("mine").exists());
}

#[tokio::test]
async fn a_retried_copy_of_a_checkpoint_writes_its_files_again() {
    let f = Fixture::new().await;
    let checkpoint = f
        .manager
        .spaces
        .take_checkpoint(&*f.manager, &f.manager.named("topic").await, None)
        .await
        .unwrap();
    let kept = git(&f.source.path, &["diff", "HEAD"]);
    let copy = f.failed_pending_copy(Some(checkpoint.number)).await;
    let selector = SpaceSelector::id(&copy.id);
    let copy = f
        .manager
        .spaces
        .create_pending_worktree(&*f.manager, &selector, None)
        .await
        .unwrap();
    assert!(!copy.checkout.is_pending());
    assert_eq!(git(&copy.path, &["diff", "HEAD"]), kept);
    assert!(!copy.path.join("mine").exists());
    let email = git(&copy.path, &["config", "user.email"]);
    assert_eq!(email.trim(), "work@example.invalid");
    assert_eq!(f.kept_before_retry(&copy).await, "mine\n");
    let copied = copy.repository.worktree.copied_from.unwrap();
    assert_eq!(copied.checkpoint, Some(checkpoint.number));
}

#[tokio::test]
async fn a_copy_s_name_stays_its_requested_one() {
    let f = Fixture::new().await;
    let path = &f.source.path;
    git(path, &["branch", "topic-copy"]);
    git(path, &["branch", "named"]);
    let copy = f.copy(None, None).await.unwrap();
    assert_eq!(
        (copy.name.as_str(), copy.branch().map(BranchName::as_str)),
        ("topic-copy", Some("topic-copy-2"))
    );
    assert_eq!(copy.path.file_name().unwrap(), "topic-copy");
    let named = f.copy(None, Some("named".into())).await.unwrap();
    assert_eq!(
        (named.name.as_str(), named.branch().map(BranchName::as_str)),
        ("named", Some("named-2"))
    );
}

#[tokio::test]
async fn a_copy_on_a_typed_branch_is_refused_rather_than_suffixed() {
    let f = Fixture::new().await;
    git(&f.source.path, &["branch", "taken"]);
    let source = CopySource {
        workspace: SpaceSelector::id(&f.source.id),
        checkpoint: None,
    };
    let typed = |branch: &str| {
        let new = NewWorkspace {
            exact_branch: true,
            ..NewWorkspace::default()
        };
        let copy_branch = Some(branch.into());
        let repository = (f.source.repository_id()).into();
        f.manager
            .spaces
            .create_copy(&*f.manager, repository, &source, copy_branch, new)
    };
    typed("taken").await.unwrap_err();
    let copy = typed("fresh").await.unwrap();
    assert_eq!(copy.branch().map(BranchName::as_str), Some("fresh"));
}

#[tokio::test]
async fn a_copy_takes_the_suffix_its_branch_takes_on_a_parent_component() {
    let f = Fixture::new().await;
    let repository = f.source.repository_id().clone();
    let source = (f.manager)
        .create_workspace(&repository, "fix/thing".into(), None, None, None)
        .await
        .unwrap();
    let head = git(&source.path, &["rev-parse", "HEAD"]);
    git(
        &source.path,
        &["update-ref", "refs/remotes/origin/fix", head.trim()],
    );
    let request = CopySource {
        workspace: SpaceSelector::id(&source.id),
        checkpoint: None,
    };
    let copy = f.manager.spaces.create_copy(
        &*f.manager,
        (&repository).into(),
        &request,
        None,
        NewWorkspace::default(),
    );
    // A hang guard: allocation once never ended here.
    let copy = guard_within(2 * HANG_LIMIT, "the copy", copy)
        .await
        .unwrap();
    assert_eq!(
        copy.branch().map(BranchName::as_str),
        Some("fix-2/thing-copy")
    );
}

#[tokio::test]
async fn a_source_in_a_git_operation_is_refused() {
    let f = Fixture::new().await;
    let git_dir = git(&f.source.path, &["rev-parse", "--absolute-git-dir"]);
    fs::write(std::path::Path::new(git_dir.trim()).join("MERGE_HEAD"), "").unwrap();
    let error = f.copy(None, None).await.unwrap_err();
    assert!(format!("{error:#}").contains("Git operation"), "{error:#}");
}

#[tokio::test]
async fn a_pending_copy_refuses_a_source_in_a_git_operation_when_it_copies_it() {
    let f = Fixture::new().await;
    let git_dir = git(&f.source.path, &["rev-parse", "--absolute-git-dir"]);
    fs::write(std::path::Path::new(git_dir.trim()).join("MERGE_HEAD"), "").unwrap();
    let source = CopySource {
        workspace: SpaceSelector::id(&f.source.id),
        checkpoint: None,
    };
    let new = NewWorkspace {
        pending: true,
        ..Default::default()
    };
    let repository = (f.source.repository_id()).into();
    let copy_branch = None;
    let copy = (f
        .manager
        .spaces
        .create_copy(&*f.manager, repository, &source, copy_branch, new))
    .await
    .unwrap();
    let selector = SpaceSelector::id(&copy.id);
    let error = f
        .manager
        .spaces
        .create_pending_worktree(&*f.manager, &selector, None)
        .await;
    let error = error.expect_err("a source in a Git operation must not be copied");
    assert!(format!("{error:#}").contains("Git operation"), "{error:#}");
    let copy = f.manager.spaces.workspace_by_id(&copy.id).await.unwrap();
    assert!(copy.checkout.is_pending() && !copy.path.exists());
}

#[tokio::test]
async fn a_copy_starts_from_a_checkpoint_of_a_live_or_removed_workspace() {
    let f = Fixture::new().await;
    let checkpoint = f
        .manager
        .spaces
        .take_checkpoint(&*f.manager, &f.manager.named("topic").await, None)
        .await
        .unwrap();
    let kept = git(&f.source.path, &["diff", "HEAD"]);
    fs::write(f.source.path.join("untracked"), "changed later\n").unwrap();
    let live = f
        .copy(Some(checkpoint.number), Some("from-live".into()))
        .await
        .unwrap();
    assert_eq!(git(&live.path, &["diff", "HEAD"]), kept);
    assert_eq!(
        fs::read_to_string(live.path.join("untracked")).unwrap(),
        "untracked\n"
    );
    assert_eq!(
        live.repository.worktree.copied_from.unwrap().checkpoint,
        Some(checkpoint.number)
    );

    f.manager
        .spaces
        .remove_selected(
            &*f.manager,
            &SpaceSelector::id(&f.source.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let removed = f
        .copy(Some(checkpoint.number), Some("from-removed".into()))
        .await
        .unwrap();
    assert_eq!(git(&removed.path, &["diff", "HEAD"]), kept);
    let copied = removed.copied_from.clone().unwrap();
    assert_eq!(copied.workspace, None, "the source is removed");
    assert_eq!(copied.checkpoint, Some(checkpoint.number));
    assert_eq!(removed.checkout.base_ref(), f.source.checkout.base_ref());
    assert!(f.copy(None, None).await.is_err());
}

#[tokio::test]
async fn a_checkpoint_that_kept_head_only_is_refused() {
    let f = Fixture::new().await;
    let checkpoint = f
        .manager
        .spaces
        .take_checkpoint(&*f.manager, &f.manager.named("topic").await, None)
        .await
        .unwrap();
    let omitted = crate::model::Checkpoint {
        files_omitted: true,
        ..checkpoint.clone()
    };
    f.manager
        .store
        .write(move |tx| {
            crate::workspace::checkpoints::rows::put(tx, &omitted);
            Ok(())
        })
        .await
        .unwrap();
    let error = f.copy(Some(checkpoint.number), None).await.unwrap_err();
    assert!(format!("{error:#}").contains("could not keep"), "{error:#}");
}

#[tokio::test]
async fn only_a_copy_s_own_commits_and_changes_are_its_work() {
    let f = Fixture::new().await;
    let copy = f.copy(None, None).await.unwrap();
    assert!(
        f.unsaved_work(&f.source).await.len() == 1,
        "the source's files"
    );
    assert_eq!(f.unsaved_work(&copy).await, Vec::<String>::new());

    fs::write(copy.path.join("untracked"), "the copy's own\n").unwrap();
    assert_eq!(f.unsaved_work(&copy).await.len(), 1);
    fs::write(copy.path.join("untracked"), "untracked\n").unwrap();
    assert_eq!(f.unsaved_work(&copy).await, Vec::<String>::new());

    fs::write(copy.path.join("untracked"), "staged only\n").unwrap();
    git(&copy.path, &["add", "untracked"]);
    fs::write(copy.path.join("untracked"), "untracked\n").unwrap();
    assert_eq!(f.unsaved_work(&copy).await.len(), 1);
    git(
        &copy.path,
        &["rm", "--cached", "--force", "--quiet", "untracked"],
    );
    assert_eq!(f.unsaved_work(&copy).await, Vec::<String>::new());

    git(&copy.path, &["add", "--all"]);
    git(&copy.path, &["commit", "-m", "the copy's own"]);
    assert_eq!(f.unsaved_work(&copy).await, vec!["1 commits".to_owned()]);
}

#[tokio::test]
async fn an_untouched_copy_goes_without_consent_and_a_changed_one_does_not() {
    let f = Fixture::new().await;
    let untouched = f.copy(None, None).await.unwrap();
    let changed = f.copy(None, None).await.unwrap();
    fs::write(changed.path.join("untracked"), "the copy's own\n").unwrap();
    let remove = |workspace: &Workspace| {
        let id = workspace.id.clone();
        let manager = f.manager.daemon.clone();
        async move {
            manager
                .spaces
                .remove_selected(
                    &*manager,
                    &SpaceSelector::id(&id),
                    UnsavedWork::default(),
                    InspectionPolicy::GitOnly,
                )
                .await
        }
    };
    remove(&untouched).await.unwrap();
    assert!(!untouched.path.exists());
    assert!(remove(&changed).await.is_err());
    assert!(changed.path.join("untracked").exists());
}

#[tokio::test]
async fn agents_copy_only_live_workspaces_of_their_own_tree() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    let other = manager
        .create_workspace(f.source.repository_id(), "other".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &**manager,
            &SpaceSelector::id(&f.source.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let caller = Caller {
        space_id: f.source.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    for (workspace, allowed) in [(&f.source, true), (&child, true), (&other, false)] {
        let mut source = CopySource {
            workspace: SpaceSelector::id(&workspace.id),
            checkpoint: None,
        };
        let result = manager
            .coordination
            .copy_within(&**manager, &caller, &mut source)
            .await;
        assert_eq!(result.is_ok(), allowed, "{}", workspace.name);
        if allowed {
            assert_eq!(source.workspace, SpaceSelector::id(&workspace.id));
        }
    }
    let checkpoint = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("other").await, None)
        .await
        .unwrap();
    manager
        .spaces
        .remove_selected(
            &**manager,
            &SpaceSelector::id(&other.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let mut removed = CopySource {
        workspace: SpaceSelector::id(&other.id),
        checkpoint: Some(checkpoint.number),
    };
    assert!(
        manager
            .coordination
            .copy_within(&**manager, &caller, &mut removed)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn removing_an_untouched_copy_keeps_its_branch_when_only_it_has_the_commits() {
    let f = Fixture::new().await;
    git(&f.source.path, &["commit", "-m", "the source's own"]);
    let copy = f.copy(None, None).await.unwrap();
    let check = (f.manager)
        .spaces
        .check_removal(
            &*f.manager,
            &SpaceSelector::id(&copy.id),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(check.unpushed_commits, 1);
    assert!(check.commits_kept() && !check.branch_preserved());
    f.manager
        .spaces
        .remove_selected(
            &*f.manager,
            &SpaceSelector::id(&copy.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let branches = git(&f.source.path, &["branch", "--list", "topic-copy"]);
    assert!(branches.contains("topic-copy"), "{branches}");
}

#[tokio::test]
async fn a_copy_with_a_conflict_is_inspected_as_changed() {
    let f = Fixture::new().await;
    let copy = f.copy(None, None).await.unwrap();
    let blob = git(&copy.path, &["hash-object", "-w", "untracked"]);
    let stages: String = (1..=3)
        .map(|stage| format!("100644 {} {stage}\tconflicted\n", blob.trim()))
        .collect();
    let mut command = std::process::Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|name| name.starts_with("GIT_")) {
            command.env_remove(name);
        }
    }
    let mut index = command
        .args(["update-index", "--index-info"])
        .current_dir(&copy.path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write as _;
    index
        .stdin
        .take()
        .unwrap()
        .write_all(stages.as_bytes())
        .unwrap();
    assert!(index.wait().unwrap().success());
    assert_eq!(f.unsaved_work(&copy).await.len(), 1);
}

#[tokio::test]
async fn an_agents_checkpoint_keeps_starting_files_above_the_archive_limit() {
    let f = Fixture::new().await;
    let copy = f.copy(None, None).await.unwrap();
    crate::stand_in::configure(&f.manager, "[cleanup.restore]\narchive_max_mb = 0\n").await;
    f.manager
        .spaces
        .checkpoint_after_agent(&*f.manager, &copy.id)
        .await;
    let checkpoints = (f.manager)
        .spaces
        .checkpoints(&SpaceSelector::id(&copy.id), None)
        .await
        .unwrap()
        .unwrap();
    assert!(!checkpoints.is_empty());
    assert!(
        checkpoints
            .iter()
            .all(|checkpoint| !checkpoint.files_omitted)
    );
}

#[tokio::test]
async fn a_copy_of_a_renamed_workspace_at_a_commit_branches_from_its_commit() {
    let f = Fixture::new().await;
    let detached = f
        .manager
        .spaces
        .create_commit_workspace(
            &*f.manager,
            (f.source.repository_id()).into(),
            (shoal_ids::space_ids::SpaceId::root(), Caller::root()),
            crate::protocol::CommitStart::Revision(None),
            Default::default(),
        )
        .await
        .unwrap();
    let selector = SpaceSelector::id(&detached.id);
    (f.manager
        .spaces
        .rename_space(&selector, &"Try the cache".parse().unwrap()))
    .await
    .unwrap();
    let source = CopySource {
        workspace: selector,
        checkpoint: None,
    };

    let copy = (f.manager.spaces.create_copy(
        &*f.manager,
        (f.source.repository_id()).into(),
        &source,
        None,
        NewWorkspace::default(),
    ))
    .await
    .unwrap();

    let head = git(&detached.path, &["rev-parse", "--short=7", "HEAD"]);
    assert_eq!(
        copy.branch().cloned(),
        (Some(format!("{}-copy", head.trim()))).map(BranchName::from)
    );
}

#[tokio::test]
async fn a_copy_of_a_workspace_still_preparing_stacks_where_its_source_does() {
    let manager = stand_in::Fixture::new().await;
    let repo = manager.repository("repo").await;
    let api = (manager.create_workspace(&repo.id, "api".into(), None, None, None))
        .await
        .unwrap();
    let pending = || NewWorkspace {
        pending: true,
        ..Default::default()
    };
    let base = Some(shoal_selectors::Selector::from(api.number).to_string());
    let ui = (manager.spaces)
        .create_workspace_with(&*manager, &repo.id, "ui".into(), base, pending())
        .await
        .unwrap();
    let source = CopySource {
        workspace: SpaceSelector::id(&ui.id),
        checkpoint: None,
    };
    let copy_branch = None;
    let copy = (manager.spaces)
        .create_copy(
            &*manager,
            (&repo.id).into(),
            &source,
            copy_branch,
            pending(),
        )
        .await
        .unwrap();
    for space in [&ui, &copy] {
        let selector = SpaceSelector::id(&space.id);
        (manager.spaces)
            .create_pending_worktree(&*manager, &selector, None)
            .await
            .unwrap();
    }
    let copy = manager.spaces.workspace_by_id(&copy.id).await.unwrap();
    let base = (copy.worktree()).and_then(|tree| tree.base_worktree.as_ref());
    let base = base.map(|base| base.worktree.id.clone());
    assert_eq!(base, api.worktree().map(|tree| tree.id.clone()));
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_pending_copy_of_a_stopping_workspace_waits_until_it_is_ready() {
    let f = Fixture::new().await;
    let spaces = &f.manager.spaces;
    (spaces.set_state(&f.source.id, WorkspaceState::Stopping, None))
        .await
        .unwrap();
    let source = CopySource {
        workspace: SpaceSelector::id(&f.source.id),
        checkpoint: None,
    };
    let pending = NewWorkspace {
        pending: true,
        ..Default::default()
    };
    let repository = (f.source.repository_id()).into();
    let copy = (spaces.create_copy(&*f.manager, repository, &source, None, pending))
        .await
        .unwrap();
    let waits = spaces.unready_copy_source(&copy.id).await.unwrap();
    assert_eq!(waits, Some(f.source.name.clone()));

    (spaces.set_state(&f.source.id, WorkspaceState::Ready, None))
        .await
        .unwrap();

    assert_eq!(spaces.unready_copy_source(&copy.id).await.unwrap(), None);
}

#[tokio::test]
async fn a_copy_made_now_of_a_stopping_workspace_is_refused() {
    let f = Fixture::new().await;
    (f.manager.spaces)
        .set_state(&f.source.id, WorkspaceState::Stopping, None)
        .await
        .unwrap();

    let refused = f.copy(None, None).await.unwrap_err();

    assert!(
        format!("{refused:#}").contains("copy it once it is ready"),
        "{refused:#}"
    );
}

#[tokio::test]
async fn a_copy_whose_mode_takes_no_build_outputs_takes_no_seed() {
    let recorded = stand_in::seeds::Recorded::default();
    let seeds = recorded.clone();
    let manager = stand_in::Fixture::supplying(stand_in::CONFIG, move |supplied| {
        stand_in::Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let fixture = Fixture::on(manager).await;
    let checkpoint = (fixture.manager.spaces)
        .take_checkpoint(
            &*fixture.manager,
            &SpaceSelector::id(&fixture.source.id),
            None,
        )
        .await
        .unwrap()
        .number;
    let reading = NewWorkspace {
        outputs: BuildOutputs::Unused,
        ..Default::default()
    };

    let read = (fixture.copy_as(Some(checkpoint), None, reading))
        .await
        .unwrap();
    let built = (fixture.copy_as(Some(checkpoint), None, NewWorkspace::default()))
        .await
        .unwrap();

    let seeded: Vec<_> = (recorded.starts.lock().unwrap().iter())
        .map(|(worktree, _)| worktree.clone())
        .collect();
    assert!(seeded.contains(&built.repository.worktree.id), "{seeded:?}");
    assert!(!seeded.contains(&read.repository.worktree.id), "{seeded:?}");
}

#[tokio::test]
async fn a_retried_copy_replaces_nothing_until_its_checkpoint_is_on_the_disk() {
    let f = Fixture::new().await;
    let copy = f.failed_pending_copy(None).await;
    f.manager.store.fail_syncs();
    let selector = SpaceSelector::id(&copy.id);

    let refused = (f.manager.spaces)
        .create_pending_worktree(&*f.manager, &selector, None)
        .await;

    let error = refused.expect_err("the retry is refused");
    assert!(format!("{error:#}").contains("fails syncs"), "{error:#}");
    let kept = fs::read_to_string(copy.path.join("mine")).unwrap();
    assert_eq!(kept, "mine\n");
}
